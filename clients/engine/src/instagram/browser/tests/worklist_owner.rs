//! A post of the list whose owner is shared, missing or unclear.
use super::*;

#[tokio::test]
async fn worklist_entry_bypasses_the_list() {
    let mut path = "/p/First/".to_owned();
    let driver = Driver::new(move |request| {
        match request["op"].as_str() {
            Some("navigate") => {
                let url = request["args"]["url"].as_str().unwrap();
                assert!(url.ends_with("/p/First/") || url.ends_with("/p/Second/"));
                path = url
                    .trim_start_matches("https://www.instagram.com")
                    .to_owned();
                return Some(Reply::text("started"));
            }
            Some("reload") => {
                assert_eq!(
                    request["args"]["url"],
                    format!("https://www.instagram.com{path}")
                );
                return Some(Reply::text("reload_scheduled"));
            }
            _ => {}
        }
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status(&path)));
        }
        for code in ["First", "Second"] {
            if script == scripts::worklist_media(PROFILE, code).unwrap()
                || script == scripts::media(PROFILE, code).unwrap()
            {
                return Some(Reply::json(owned_worklist_media(PROFILE)));
            }
            if script == scripts::publication(PROFILE, code, false).unwrap() {
                return Some(Reply::json(json!({"kind":"publication","owners":[PROFILE],
                    "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})));
            }
        }
        None
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser
            .navigate("https://www.instagram.com/p/First/")
            .await
            .unwrap_err()
            .kind,
        Kind::Validation
    );
    for code in ["First", "Second"] {
        assert_eq!(
            browser
                .open_worklist_post(workflow::WorklistPost::fixture(code, PROFILE))
                .await
                .unwrap(),
            PostEntry::WorklistCanonical
        );
        assert_eq!(browser.proven_shortcode(), Some(code));
        assert_eq!(browser.profile_link_shortcode(), None);
        browser.publication(code).await.unwrap();
        browser.media(code, None).await.unwrap();
    }
    let reloads = driver.count_op("reload");
    browser.generation += 1;
    assert_eq!(
        browser
            .restart_post_from_first("Second")
            .await
            .unwrap_err()
            .kind,
        Kind::Validation
    );
    assert_eq!(driver.count_op("reload"), reloads);
    browser.generation -= 1;
    browser.restart_post_from_first("Second").await.unwrap();
    assert_eq!(browser.profile_link_shortcode(), None);
    browser.publication("Second").await.unwrap();
    assert_eq!(driver.count_op("navigate"), 2);
    assert_eq!(driver.count_op("reload"), 1);
    let requests = driver.requests.lock().unwrap().clone();
    let first_media = requests
        .iter()
        .position(|r| r["args"]["script"] == scripts::worklist_media(PROFILE, "First").unwrap())
        .unwrap();
    let first_reload = requests.iter().position(|r| r["op"] == "reload").unwrap();
    assert!(first_media < first_reload);
    for code in ["First", "Second"] {
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, code).unwrap()),
            2
        );
        assert_eq!(
            driver.count_script(&scripts::media(PROFILE, code).unwrap()),
            2
        );
        assert_eq!(
            driver.count_script(&scripts::history(PROFILE, code).unwrap()),
            0
        );
    }
    assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn worklist_missing_independent_owner_falls_back_without_history_back() {
    for refusal in ["missing_post_owner", "owner_conflict", "split_owner_row"] {
        let mut path = "/p/Previous/".to_owned();
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                path = request["args"]["url"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("https://www.instagram.com")
                    .to_owned();
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status(&path)));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                return Some(Reply::json(if refusal == "missing_post_owner" {
                    json!({"kind":"loading","reason":refusal})
                } else {
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"active_scope","reason":refusal}})
                }));
            }
            if script == scripts::ownership_check(PROFILE, "Target").unwrap() {
                return Some(Reply::text("unavailable"));
            }
            if script == scripts::membership_check(PROFILE, "Target").unwrap() {
                return Some(Reply::text("membership_unverified"));
            }
            if script == scripts::grid(PROFILE).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                return Some(Reply::json(grid(0.0)));
            }
            if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                return Some(Reply::text("found"));
            }
            if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                path = "/p/Target/".to_owned();
                return Some(Reply::text("clicked"));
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
                .unwrap(),
            PostEntry::ProfileLink
        );
        assert_eq!(browser.profile_link_shortcode(), Some("Target"));
        assert_eq!(driver.count_op("navigate"), 2);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            1
        );
        assert_eq!(
            driver.count_script(&scripts::media(PROFILE, "Target").unwrap()),
            0
        );
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
            1
        );
        let worklist_media = scripts::worklist_media(PROFILE, "Target").unwrap();
        let requests = driver.requests.lock().unwrap().clone();
        let direct_read = requests
            .iter()
            .position(|request| request["args"]["script"] == worklist_media)
            .unwrap();
        let profile_navigation = requests
            .iter()
            .position(|request| {
                request["args"]["url"] == "https://www.instagram.com/fixture_profile/"
            })
            .unwrap();
        assert!(direct_read < profile_navigation);
        assert_eq!(
            driver.count_script(&scripts::history(PROFILE, "Previous").unwrap()),
            0
        );
        assert_eq!(
            driver.count_script(&scripts::history(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_unknown_preparation_requires_read_only_owner_reconciliation() {
    for outcome in ["missing_post_owner", "owner_conflict", "owned"] {
        let mut on_post = false;
        let mut observations = 0;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                on_post = true;
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status(if on_post {
                    "/p/Target/"
                } else {
                    "/fixture_profile/"
                })));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                observations += 1;
                return Some(Reply::json(if observations == 1 {
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"media_cardinality","reason":"media_not_ready"}})
                } else if outcome == "owned" {
                    owned_worklist_media(PROFILE)
                } else if outcome == "missing_post_owner" {
                    json!({"kind":"loading","reason":"missing_post_owner"})
                } else {
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"active_scope","reason":"owner_conflict"}})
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
        let result = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        if outcome == "owned" {
            assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
            assert!(driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()) >= 3);
        } else {
            assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
            assert!(browser.provenance.is_none());
        }
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
            1
        );
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_malformed_owner_refusals_never_prepare_or_fall_back() {
    for malformed in [
        json!({"kind":"loading","reason":"missing_post_owner","next":true}),
        json!({"kind":"loading","reason":"native_media_unavailable",
            "diagnostic":{"stage":"active_scope","reason":"owner_conflict","mediaCount":"bad"}}),
        json!({"kind":"loading","reason":"native_media_unavailable",
            "diagnostic":{"stage":"active_scope","reason":"owner_conflict","scrollY":1_000_000_001}}),
        json!({"kind":"loading","reason":"native_media_unavailable",
            "diagnostic":{"stage":"active_scope","reason":"owner_conflict","unknown":1}}),
        json!({"kind":"loading","reason":"native_media_unavailable"}),
        json!({"kind":"loading","reason":"unknown"}),
        json!({"kind":"wrong_page","next":true}),
    ] {
        let mut on_post = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                on_post = true;
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status(if on_post {
                    "/p/Target/"
                } else {
                    "/fixture_profile/"
                })));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                return Some(Reply::json(malformed.clone()));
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
            Kind::Protocol
        );
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
            0
        );
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_entry_refuses_foreign_stopped_and_unknown_mutations_without_replay() {
    for case in [
        "foreign_profile",
        "invalid_shortcode",
        "stopped",
        "cancel_during_navigation",
        "unknown_navigate",
        "foreign_route",
        "foreign_owner",
        "wrong_page",
        "owner_conflict",
        "split_post_conflict",
        "media_timeout",
        "login",
        "rate_limited",
        "challenge",
    ] {
        let cancellation = Cancellation::default();
        if case == "stopped" {
            cancellation.cancel();
        }
        let native_cancel = cancellation.clone();
        let mut path = "/fixture_profile/";
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                path = if case == "foreign_route" {
                    "/p/Other/"
                } else {
                    "/p/Target/"
                };
                if case == "cancel_during_navigation" {
                    native_cancel.cancel();
                }
                return Some(if case == "unknown_navigate" {
                    Reply::timeout()
                } else {
                    Reply::text("started")
                });
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                let mut value = status(path);
                if matches!(case, "login" | "rate_limited" | "challenge") {
                    value["state"] = json!(case);
                }
                return Some(Reply::json(value));
            }
            if script == scripts::ownership_check(PROFILE, "Target").unwrap() {
                return Some(Reply::text("unavailable"));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                return Some(Reply::json(match case {
                    "foreign_owner" => owned_worklist_media("foreign_profile"),
                    "wrong_page" => json!({"kind":"wrong_page"}),
                    "owner_conflict" | "split_post_conflict" => {
                        json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"active_scope","reason":if case == "owner_conflict" { "scope_owner_conflict" } else { "split_post_conflict" }}})
                    }
                    "media_timeout" => {
                        json!({"kind":"loading","reason":"missing_media_identity"})
                    }
                    _ => panic!("No media observation is admitted in {case}"),
                }));
            }
            None
        });
        let configured = settings();
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.cancellation = cancellation;
        let member = workflow::WorklistPost::fixture(
            if case == "invalid_shortcode" {
                "invalid/shortcode"
            } else {
                "Target"
            },
            if case == "foreign_profile" {
                "foreign_profile"
            } else {
                PROFILE
            },
        );
        let error = browser.open_worklist_post(member).await.unwrap_err();
        let expected = match case {
            "stopped" | "cancel_during_navigation" => Kind::Stopped,
            "unknown_navigate" => Kind::PipeTimeout,
            "foreign_route" => Kind::Navigation,
            "media_timeout" => Kind::Media,
            "login" => Kind::Login,
            "rate_limited" => Kind::RateLimited,
            "challenge" => Kind::Restriction,
            "invalid_shortcode" => Kind::Protocol,
            _ => Kind::Validation,
        };
        assert_eq!(error.kind, expected, "{case}");
        let no_navigation = matches!(
            case,
            "foreign_profile"
                | "invalid_shortcode"
                | "stopped"
                | "login"
                | "rate_limited"
                | "challenge"
        );
        assert_eq!(
            driver.count_op("navigate"),
            usize::from(!no_navigation),
            "{case}"
        );
        assert_eq!(driver.count_op("reload"), 0, "{case}");
        assert_eq!(driver.count_op("replace"), 0, "{case}");
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
            0,
            "{case}"
        );
        assert_eq!(
            driver.count_script(&scripts::grid(PROFILE).unwrap()),
            0,
            "{case}"
        );
        if matches!(
            case,
            "foreign_owner" | "wrong_page" | "owner_conflict" | "split_post_conflict"
        ) {
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                1,
                "{case}"
            );
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                0,
                "{case}"
            );
        }
        assert!(browser.provenance.is_none(), "{case}");
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn a_post_that_shows_its_author_a_little_later_is_not_looked_for_in_the_list() {
    for (refusal, reads, arrives) in [
        ("scope_owner_missing", 3, true),
        ("scope_owner_header", 3, true),
        ("split_timed_owner_missing", 3, true),
        // It names several, which no waiting changes.
        ("owner_conflict", 1, false),
        // It never comes, so the list is asked after all.
        ("scope_owner_missing", usize::MAX, false),
    ] {
        let mut observations = 0;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                let on_post = request["args"]["url"].as_str().unwrap().contains("/p/");
                // The list is asked for only when the author never came.
                assert!(on_post || !arrives, "{refusal}");
                return Some(if on_post {
                    Reply::text("started")
                } else {
                    Reply::timeout()
                });
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status("/p/Target/")));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                observations += 1;
                return Some(Reply::json(if observations <= reads {
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"active_scope","reason":refusal}})
                } else {
                    owned_worklist_media(PROFILE)
                }));
            }
            // Whatever else is read of the post is of no interest here.
            (request["op"] == "evaluate").then(Reply::timeout)
        });
        let mut settings = settings();
        settings.media = if reads == usize::MAX { 0.2 } else { 2.0 };
        let mut browser = Browser::begin(driver.pipe.clone(), settings, Cancellation::default())
            .await
            .unwrap();
        let entered = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        let read = driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap());
        if arrives {
            assert_eq!(entered.unwrap(), PostEntry::WorklistCanonical, "{refusal}");
            assert!(read > reads, "{refusal}");
        } else {
            assert!(entered.is_err(), "{refusal}");
            assert_eq!(read == 1, reads == 1, "{refusal}");
            // The log tells why, and not only that the author is missing.
            assert!(driver.warned(refusal).await, "{refusal}");
        }
    }
}

#[tokio::test]
async fn the_log_tells_what_the_row_of_an_unproven_author_looks_like() {
    for (shape, known) in [
        (
            json!(["permalink_of_another", "author_row_two_names"]),
            true,
        ),
        (json!(["PrivateName"]), false),
        (json!("author_row_tall"), false),
    ] {
        let words = shape.clone();
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                let on_post = request["args"]["url"].as_str().unwrap().contains("/p/");
                return Some(if on_post {
                    Reply::text("started")
                } else {
                    Reply::timeout()
                });
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status("/p/Target/")));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                return Some(Reply::json(
                    json!({"kind":"loading","reason":"native_media_unavailable",
                        "diagnostic":{"stage":"active_scope","reason":"split_owner_row","shape":words}}),
                ));
            }
            (request["op"] == "evaluate").then(Reply::timeout)
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let error = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await
            .unwrap_err();
        // Words that nobody fixed are refused before they can reach the log.
        assert_eq!(error.kind == Kind::Protocol, !known, "{shape}");
        if known {
            for word in shape.as_array().unwrap() {
                assert!(driver.warned(word.as_str().unwrap()).await, "{word}");
            }
        }
    }
    for word in AUTHOR_ROW_SHAPES {
        assert_eq!(crate::base::trace::reason(word), *word);
        assert!(
            crate::base::host_files::BROWSER_PROBE.contains(&format!("\"{word}\"")),
            "{word}"
        );
    }
}

#[tokio::test]
async fn a_first_photo_that_does_not_get_ready_is_opened_again_as_often_as_the_settings_say() {
    for recovers in [true, false] {
        let mut path = "/fixture_profile/";
        let mut reloaded = false;
        let driver = Driver::new(move |request| {
            match request["op"].as_str() {
                Some("navigate") => {
                    path = "/p/Target/";
                    return Some(Reply::text("started"));
                }
                Some("reload") => {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    reloaded = true;
                    return Some(Reply::text("reload_scheduled"));
                }
                _ => {}
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status(path)));
            }
            if script == scripts::ownership_check(PROFILE, "Target").unwrap() {
                return Some(Reply::text("unavailable"));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                return Some(Reply::json(if reloaded && recovers {
                    owned_worklist_media(PROFILE)
                } else {
                    json!({"kind":"loading","reason":"missing_media_identity"})
                }));
            }
            None
        });
        let mut configured = settings();
        configured.media_retries = 1;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        if recovers {
            assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
            assert_eq!(browser.proven_shortcode(), Some("Target"));
        } else {
            assert_eq!(result.unwrap_err().kind, Kind::Media);
        }
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(driver.count_op("reload"), 1);
        browser.close().await.unwrap();
    }
}
