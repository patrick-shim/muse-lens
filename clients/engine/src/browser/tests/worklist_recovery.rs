//! A post of the list that cannot be read is opened again, once and guarded.
use super::*;

#[tokio::test]
async fn worklist_unreadable_reads_reopen_the_same_member_with_one_guarded_replacement() {
    for (phase, label) in [(0, "pre_entry_status"), (1, "navigation_readiness")] {
        for code in ["command_timeout", "navigation_failed"] {
            let mut stage = 0;
            let mut replaced = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "replace" {
                    assert_eq!(
                        request["generation"].as_u64().unwrap(),
                        request["args"]["previous_generation"].as_u64().unwrap() + 1
                    );
                    replaced = true;
                    stage = 0;
                    return Some(Reply::text("replaced"));
                }
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    stage = 1;
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == *scripts::STATUS {
                    return Some(if !replaced && stage == phase {
                        Reply {
                            value: Err(code),
                            delay: Duration::ZERO,
                        }
                    } else {
                        Reply::json(status(if stage == 0 {
                            "/fixture_profile/"
                        } else {
                            "/p/Target/"
                        }))
                    });
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    assert!(replaced);
                    assert_eq!(
                        stage, 1,
                        "Replacement must cross a fresh navigation barrier"
                    );
                    return Some(Reply::json(owned_worklist_media(PROFILE)));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            browser.remember_post_grid_position("OldHint", 1100.0);
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap(),
                PostEntry::WorklistCanonical
            );
            assert_eq!(driver.count_op("replace"), 1, "{label}/{code}");
            assert_eq!(
                driver.count_op("navigate"),
                if phase == 0 { 1 } else { 2 },
                "{label}/{code}"
            );
            assert_eq!(driver.count_op("reload"), 0, "{label}/{code}");
            assert_eq!(browser.proven_shortcode(), Some("Target"));
            assert_eq!(browser.profile_link_shortcode(), None);
            assert!(browser.post_association("Target").is_none());
            assert!(browser.post_grid_positions.is_empty());
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            assert_eq!(
                driver.count_script(&scripts::association(PROFILE, "Target").unwrap()),
                0
            );
            let requests = driver.requests.lock().unwrap().clone();
            let replace = requests
                .iter()
                .position(|request| request["op"] == "replace")
                .unwrap();
            let generation = requests[replace]["generation"].as_u64().unwrap();
            assert!(
                requests[replace..]
                    .iter()
                    .all(|request| request["generation"].as_u64() == Some(generation))
            );
            assert!(
                driver
                    .messages()
                    .iter()
                    .any(|message| message.contains(&format!("phase={label};"))
                        && message.contains("replacement_requested=true"))
            );
            browser.close().await.unwrap();
        }
    }
}

/// A run that goes on after a rest gets a new page. Its first post needs no reading of that page.
#[tokio::test]
async fn the_first_post_in_a_new_page_is_opened_at_once() {
    let mut opened = false;
    let driver = Driver::new(move |request| match request["op"].as_str() {
        Some("begin") => Some(Reply::text("blank")),
        Some("navigate") => {
            opened = true;
            Some(Reply::text("started"))
        }
        Some("evaluate") => {
            assert!(opened, "Nothing can be read before the first address");
            let script = request["args"]["script"].as_str().unwrap();
            if script == *scripts::STATUS {
                Some(Reply::json(status("/p/Target/")))
            } else if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                Some(Reply::json(owned_worklist_media(PROFILE)))
            } else {
                None
            }
        }
        _ => None,
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    for _ in 0..2 {
        let entry = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await
            .unwrap();
        assert_eq!(entry, PostEntry::WorklistCanonical);
    }
    assert_eq!(driver.count_op("replace"), 0);
    assert_eq!(driver.count_op("navigate"), 2);
    // Only the second post finds a page that can be read before it is left.
    let requests = driver.requests.lock().unwrap().clone();
    let read_before = |navigation: usize| {
        let at = requests
            .iter()
            .enumerate()
            .filter(|(_, request)| request["op"] == "navigate")
            .nth(navigation)
            .unwrap()
            .0;
        requests[at - 1]["op"] == "evaluate"
    };
    assert!(!read_before(0));
    assert!(read_before(1));
    browser.close().await.unwrap();
}

#[tokio::test]
async fn worklist_read_recovery_bounds_replacement_and_preserves_readable_failures() {
    for case in [
        "replacement_navigation_refused",
        "repeat_navigation",
        "replace_refused",
        "replace_unknown",
        "cancel_before_replace",
        "cancel_after_replace",
        "empty_navigation",
        "timeout_navigation",
        "protocol_read",
    ] {
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let mut stage = 0;
        let mut replaced = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "replace" {
                replaced = true;
                stage = 0;
                if case == "cancel_after_replace" {
                    trigger.cancel();
                }
                return Some(match case {
                    "replace_refused" => Reply {
                        value: Err("unavailable"),
                        delay: Duration::ZERO,
                    },
                    "replace_unknown" => Reply::timeout(),
                    _ => Reply::text("replaced"),
                });
            }
            if request["op"] == "navigate" {
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                stage = 1;
                if case == "replacement_navigation_refused" {
                    return Some(Reply {
                        value: Err("navigation_failed"),
                        delay: Duration::ZERO,
                    });
                }
                return Some(Reply::text("started"));
            }
            if request["args"]["script"] == *scripts::STATUS {
                if case == "protocol_read" {
                    let mut value = status("/fixture_profile/");
                    value.as_object_mut().unwrap().remove("hasMain");
                    return Some(Reply::json(value));
                }
                let readable = case.starts_with("empty_") || case.starts_with("timeout_");
                if (!readable && !replaced) || (case == "repeat_navigation" && stage == 1) {
                    if case == "cancel_before_replace" {
                        trigger.cancel();
                    }
                    return Some(Reply {
                        value: Err("navigation_failed"),
                        delay: Duration::ZERO,
                    });
                }
                if readable && stage == 1 {
                    if case.starts_with("timeout_") {
                        return Some(Reply::json(status("/p/Other/")));
                    }
                    let mut empty = status("/p/Target/");
                    empty["hasMain"] = json!(false);
                    for key in [
                        "bodyChildCount",
                        "bodyNodeCount",
                        "scriptCount",
                        "styleSheetCount",
                        "resourceCount",
                        "htmlLength",
                    ] {
                        empty[key] = json!(0);
                    }
                    return Some(Reply::json(empty));
                }
                return Some(Reply::json(status(if stage == 0 {
                    "/fixture_profile/"
                } else {
                    "/p/Target/"
                })));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation)
            .await
            .unwrap();
        let error = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await
            .unwrap_err();
        let expected = match case {
            "replace_refused" => Kind::Pipe,
            "replace_unknown" => Kind::PipeTimeout,
            "cancel_before_replace" | "cancel_after_replace" => Kind::Stopped,
            "empty_navigation" => Kind::EmptyDocument,
            "protocol_read" => Kind::Protocol,
            _ => Kind::Navigation,
        };
        assert_eq!(error.kind, expected, "{case}");
        let no_replacement = case.starts_with("empty_")
            || case.starts_with("timeout_")
            || matches!(case, "cancel_before_replace" | "protocol_read");
        assert_eq!(
            driver.count_op("replace"),
            usize::from(!no_replacement),
            "{case}"
        );
        let navigated = case.ends_with("navigation") || case == "replacement_navigation_refused";
        assert_eq!(
            driver.count_op("navigate"),
            usize::from(navigated),
            "{case}"
        );
        assert_eq!(driver.count_op("reload"), 0, "{case}");
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            0,
            "{case}"
        );
        assert_eq!(
            driver.count_script(&scripts::grid(PROFILE).unwrap()),
            0,
            "{case}"
        );
        assert!(browser.provenance.is_none());
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_recovery_never_replays_later_unknown_mutations() {
    for unknown in ["navigate", "prepare"] {
        let mut replaced = false;
        let mut on_post = false;
        let mut media_reads = 0;
        let driver = Driver::new(move |request| {
            if request["op"] == "replace" {
                replaced = true;
                return Some(Reply::text("replaced"));
            }
            if request["op"] == "navigate" {
                assert!(replaced);
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                on_post = true;
                return Some(if unknown == "navigate" {
                    Reply::timeout()
                } else {
                    Reply::text("started")
                });
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(if replaced {
                    Reply::json(status(if on_post {
                        "/p/Target/"
                    } else {
                        "/fixture_profile/"
                    }))
                } else {
                    Reply::timeout()
                });
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                media_reads += 1;
                return Some(Reply::json(if media_reads == 1 {
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"media_cardinality","reason":"media_not_ready"}})
                } else {
                    json!({"kind":"loading","reason":"missing_post_owner"})
                }));
            }
            if script == scripts::prepare_media(PROFILE, "Target").unwrap() {
                return Some(Reply::timeout());
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err()
                .kind,
            Kind::PipeTimeout,
            "{unknown}"
        );
        assert_eq!(driver.count_op("replace"), 1, "{unknown}");
        assert_eq!(driver.count_op("navigate"), 1, "{unknown}");
        assert_eq!(driver.count_op("reload"), 0, "{unknown}");
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
            usize::from(unknown == "prepare"),
            "{unknown}"
        );
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
            0
        );
        assert!(browser.provenance.is_none());
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_settled_redirect_recovers_only_through_exact_profile_link() {
    for protected in ["ok", "login", "challenge", "rate_limited"] {
        let mut path = "/fixture_profile/";
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                return Some(match request["args"]["url"].as_str().unwrap() {
                    "https://www.instagram.com/p/Target/" => {
                        path = "/p/Wrong/";
                        Reply {
                            value: Err("post_route_refused"),
                            delay: Duration::ZERO,
                        }
                    }
                    PROFILE_URL => {
                        assert_eq!(protected, "ok");
                        path = "/fixture_profile/";
                        Reply::text("started")
                    }
                    _ => panic!("Unadmitted navigation"),
                });
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                let mut value = status(path);
                if path == "/p/Wrong/" {
                    value["state"] = json!(protected);
                }
                Some(Reply::json(value))
            } else if script == scripts::grid(PROFILE).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                Some(Reply::json(grid(0.0)))
            } else if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                Some(Reply::text("found"))
            } else if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                path = "/p/Target/";
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let configured = settings();
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        match protected {
            "ok" => {
                assert_eq!(result.unwrap(), PostEntry::ProfileLink);
                assert_eq!(driver.count_op("navigate"), 2);
                assert_eq!(browser.profile_link_shortcode(), Some("Target"));
            }
            _ => {
                assert_eq!(
                    result.unwrap_err().kind,
                    match protected {
                        "login" => Kind::Login,
                        "challenge" => Kind::Restriction,
                        _ => Kind::RateLimited,
                    }
                );
                assert_eq!(driver.count_op("navigate"), 1);
                assert!(browser.provenance.is_none());
            }
        }
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_fresh_navigation_refusals_only_reconcile_without_authority() {
    for code in ["navigation_failed", "command_timeout"] {
        for observed in [
            "ok",
            "foreign",
            "login",
            "challenge",
            "rate_limited",
            "invalid",
        ] {
            let mut navigated = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    navigated = true;
                    return Some(Reply {
                        value: Err(code),
                        delay: Duration::ZERO,
                    });
                }
                if request["args"]["script"] == *scripts::STATUS {
                    let mut value = status(if !navigated {
                        "/fixture_profile/"
                    } else {
                        match observed {
                            "foreign" => "/p/Other/",
                            "login" => "/accounts/login/",
                            "challenge" => "/challenge/fixture/",
                            _ => "/p/Target/",
                        }
                    });
                    if navigated {
                        if matches!(observed, "login" | "challenge" | "rate_limited") {
                            value["state"] = json!(observed);
                        } else if observed == "invalid" {
                            value.as_object_mut().unwrap().remove("hasMain");
                        }
                    }
                    return Some(Reply::json(value));
                }
                None
            });
            let configured = settings();
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err();
            let expected = match observed {
                "login" => Kind::Login,
                "challenge" => Kind::Restriction,
                "rate_limited" => Kind::RateLimited,
                "invalid" => Kind::Protocol,
                _ if code == "command_timeout" => Kind::PipeTimeout,
                _ => Kind::Navigation,
            };
            assert_eq!(error.kind, expected, "{code}/{observed}");
            assert_eq!(driver.count_op("navigate"), 1, "{code}/{observed}");
            assert_eq!(driver.count_op("reload"), 0, "{code}/{observed}");
            assert_eq!(driver.count_op("replace"), 0, "{code}/{observed}");
            assert!(browser.provenance.is_none(), "{code}/{observed}");
            let requests = driver.requests.lock().unwrap().clone();
            let navigation = requests
                .iter()
                .position(|request| request["op"] == "navigate")
                .unwrap();
            assert!(requests.len() > navigation + 1);
            assert!(
                requests[navigation + 1..]
                    .iter()
                    .all(|request| request["op"] == "evaluate"
                        && request["args"]["script"] == *scripts::STATUS),
                "{code}/{observed}: refused/unknown navigation permits status reads only"
            );
            browser.close().await.unwrap();
        }
    }
}
