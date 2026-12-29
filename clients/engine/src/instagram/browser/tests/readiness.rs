//! Waiting for the profile, and one fresh start when it cannot be read.
use super::*;

#[tokio::test]
async fn unreadable_profile_readiness_recovers_with_one_guarded_replacement() {
    let mut failures = Vec::new();
    for code in ["command_timeout", "navigation_failed"] {
        let mut replaced = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                Some(Reply::text("started"))
            } else if request["op"] == "replace" {
                assert!(
                    request["generation"].as_u64().unwrap()
                        > request["args"]["previous_generation"].as_u64().unwrap()
                );
                replaced = true;
                Some(Reply::text("replaced"))
            } else if request["args"]["script"] == *scripts::STATUS {
                Some(if replaced {
                    Reply::json(status("/fixture_profile/"))
                } else {
                    Reply {
                        value: Err(code),
                        delay: Duration::ZERO,
                    }
                })
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        if let Err(error) = browser.navigate(PROFILE_URL).await {
            failures.push((code, error.kind));
        } else {
            assert_eq!(driver.count_op("navigate"), 2);
            assert_eq!(driver.count_op("replace"), 1);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_script(&scripts::STATUS), 3);
        }
        browser.close().await.unwrap();
    }
    assert!(
        failures.is_empty(),
        "Unrecovered readiness reads: {failures:?}"
    );
}

#[tokio::test]
async fn unreadable_readiness_shares_the_existing_empty_document_replacement_budget() {
    for mode in [
        "read_then_empty",
        "empty_then_read",
        "replacement_unreadable",
    ] {
        let mut replaced = false;
        let mut reloaded = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
            } else if request["op"] == "replace" {
                replaced = true;
            } else if request["op"] == "reload" {
                reloaded = true;
            } else if request["args"]["script"] == *scripts::STATUS {
                if mode == "empty_then_read" && replaced {
                    return Some(Reply::json(status("/fixture_profile/")));
                }
                if (mode == "read_then_empty" && !replaced)
                    || (mode == "empty_then_read" && reloaded && !replaced)
                    || (mode == "replacement_unreadable" && replaced)
                {
                    return Some(Reply {
                        value: Err("navigation_failed"),
                        delay: Duration::ZERO,
                    });
                }
                let mut empty = status("/fixture_profile/");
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
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let result = browser.navigate(PROFILE_URL).await;
        match mode {
            "read_then_empty" => assert_eq!(result.unwrap_err().kind, Kind::EmptyDocument),
            "replacement_unreadable" => {
                assert_eq!(result.unwrap_err().kind, Kind::Navigation)
            }
            _ => result.unwrap(),
        }
        assert_eq!(driver.count_op("navigate"), 2);
        assert_eq!(driver.count_op("replace"), 1);
        assert_eq!(driver.count_op("reload"), 1);
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn unreadable_readiness_preserves_uncertain_mutations_and_owner_guards() {
    for (mode, target, expected, navigations, replacements, reloads) in [
        ("unknown_navigate", PROFILE_URL, Kind::PipeTimeout, 1, 0, 0),
        (
            "unknown_replacement_navigation",
            PROFILE_URL,
            Kind::PipeTimeout,
            2,
            1,
            0,
        ),
        ("unknown_reload", PROFILE_URL, Kind::PipeTimeout, 1, 0, 1),
        ("unknown_replace", PROFILE_URL, Kind::PipeTimeout, 1, 1, 0),
        ("quarantined_replace", PROFILE_URL, Kind::Pipe, 1, 1, 0),
        ("cancelled_read", PROFILE_URL, Kind::Stopped, 1, 0, 0),
        ("protocol_read", PROFILE_URL, Kind::Protocol, 1, 0, 0),
        (
            "foreign_profile",
            "https://www.instagram.com/other_profile/",
            Kind::Navigation,
            1,
            0,
            0,
        ),
        (
            "post_route",
            "https://www.instagram.com/p/Ab/",
            Kind::Validation,
            0,
            0,
            0,
        ),
    ] {
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let mut navigation_count = 0;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(request["args"]["url"], target);
                navigation_count += 1;
                return Some(
                    if mode == "unknown_navigate"
                        || (mode == "unknown_replacement_navigation" && navigation_count == 2)
                    {
                        Reply::timeout()
                    } else {
                        Reply::text("started")
                    },
                );
            }
            if request["op"] == "replace" {
                return Some(match mode {
                    "unknown_replace" => Reply::timeout(),
                    "quarantined_replace" => Reply {
                        value: Err("processing_failed"),
                        delay: Duration::ZERO,
                    },
                    _ => Reply::text("replaced"),
                });
            }
            if request["op"] == "reload" {
                return Some(Reply::timeout());
            }
            if request["args"]["script"] == *scripts::STATUS {
                if mode == "unknown_reload" {
                    let mut empty = status("/fixture_profile/");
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
                if mode == "protocol_read" {
                    let mut invalid = status("/fixture_profile/");
                    invalid.as_object_mut().unwrap().remove("hasMain");
                    return Some(Reply::json(invalid));
                }
                if mode == "cancelled_read" {
                    trigger.cancel();
                }
                return Some(Reply {
                    value: Err(if mode == "foreign_profile" {
                        "navigation_failed"
                    } else {
                        "command_timeout"
                    }),
                    delay: Duration::ZERO,
                });
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation)
            .await
            .unwrap();
        assert_eq!(
            browser.navigate(target).await.unwrap_err().kind,
            expected,
            "{mode}"
        );
        assert_eq!(driver.count_op("navigate"), navigations, "{mode}");
        assert_eq!(driver.count_op("replace"), replacements, "{mode}");
        assert_eq!(driver.count_op("reload"), reloads, "{mode}");
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn stable_empty_recovery_is_guarded_bounded_and_marks_session_unhealthy() {
    let driver = Driver::new(|request| {
        if request["args"]["script"] == *scripts::STATUS {
            let mut value = status("/fixture_profile/");
            value["hasMain"] = json!(false);
            for key in [
                "bodyChildCount",
                "bodyNodeCount",
                "scriptCount",
                "styleSheetCount",
                "resourceCount",
                "htmlLength",
            ] {
                value[key] = json!(0);
            }
            return Some(Reply::json(value));
        }
        None
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser.navigate(PROFILE_URL).await.err().unwrap().kind,
        Kind::EmptyDocument
    );
    assert_eq!(driver.count_op("navigate"), 2);
    assert_eq!(driver.count_op("reload"), 1);
    assert_eq!(driver.count_op("replace"), 1);
    let count = driver.requests.lock().unwrap().len();
    assert_eq!(
        browser.navigate(PROFILE_URL).await.err().unwrap().kind,
        Kind::EmptyDocument
    );
    assert_eq!(driver.requests.lock().unwrap().len(), count);
    browser.replace().await.unwrap();
    browser.close().await.unwrap();
}

#[tokio::test]
async fn configured_navigation_retry_reloads_the_verified_current_route() {
    let mut reloaded = false;
    let driver = Driver::new(move |request| {
        if request["op"] == "reload" {
            reloaded = true;
        }
        if request["args"]["script"] == *scripts::STATUS {
            let mut value = status("/fixture_profile/");
            if !reloaded {
                value["ready"] = json!("loading");
            }
            return Some(Reply::json(value));
        }
        None
    });
    let mut configured = settings();
    configured.navigation_retries = 1;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.navigate(PROFILE_URL).await.unwrap();
    assert_eq!(driver.count_op("navigate"), 1);
    assert_eq!(driver.count_op("reload"), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn restored_modal_grid_recovery_loads_only_the_exact_profile_once() {
    for (hidden_main, ambiguous_history) in [(false, false), (true, false), (true, true)] {
        let history = scripts::history(PROFILE, "Previous").unwrap();
        let expected_history = history.clone();
        let anchor = scripts::anchor(PROFILE, "Next", false).unwrap();
        let click = scripts::anchor(PROFILE, "Next", true).unwrap();
        let expected_click = click.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let mut path = "/p/Previous/";
        let mut fresh_profile = false;
        let mut moved = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "navigate" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                fresh_profile = true;
                path = "/fixture_profile/";
                return Some(Reply::text("started"));
            }
            if script == *scripts::STATUS {
                let mut value = status(path);
                if hidden_main && !fresh_profile {
                    value["hasMain"] = json!(false);
                }
                return Some(Reply::json(value));
            }
            if script == expected_history {
                path = "/fixture_profile/";
                return Some(if ambiguous_history {
                    Reply::timeout()
                } else {
                    Reply::text("back_started")
                });
            }
            if script == grid_script {
                return Some(Reply::json(if fresh_profile {
                    grid(if moved { 700.0 } else { 0.0 })
                } else {
                    json!({"kind":"loading","reason":"missing_profile_owner"})
                }));
            }
            if script == anchor {
                assert!(fresh_profile, "A stale modal cannot admit a grid click");
                return Some(Reply::text(if moved { "found" } else { "below" }));
            }
            if script == expected_search {
                moved = true;
                return Some(Reply::text("scrolled"));
            }
            if script == expected_click {
                path = "/p/Next/";
                return Some(Reply::text("clicked"));
            }
            None
        });
        let mut configured = settings();
        configured.navigation_retries = 1;
        configured.max_scrolls = 1;
        configured.scroll_delay = 0.07;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.provenance = Some(PostProvenance {
            shortcode: "Previous".to_owned(),
            profile: PROFILE.to_owned(),
            generation: browser.generation,
            entry: PostEntry::ProfileLink,
            profile_click_acknowledged: true,
            association_capture_pending: false,
            association: None,
        });
        let result = browser.open_post("Next").await;
        assert_eq!(driver.count_script(&history), 1);
        if ambiguous_history {
            assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_script(&search), 0);
            assert_eq!(driver.count_script(&click), 0);
        } else {
            result.unwrap();
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(driver.count_script(&search), 1);
            assert_eq!(driver.count_script(&click), 1);
        }
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn grid_recovery_is_bounded_and_preserves_cancellation_and_owner_failures() {
    for (kind, expected_navigations) in [
        (Kind::Grid, 1),
        (Kind::Validation, 0),
        (Kind::Login, 0),
        (Kind::Stopped, 0),
    ] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let cancellation = Cancellation::default();
        let driver = Driver::new(move |request| {
            if request["args"]["script"] == *scripts::STATUS {
                let mut observed = status("/fixture_profile/");
                if kind == Kind::Login {
                    observed["state"] = json!("login");
                }
                return Some(Reply::json(observed));
            }
            if request["args"]["script"] == grid_script {
                return Some(Reply::json(if kind == Kind::Validation {
                    json!({"kind":"wrong_page"})
                } else {
                    json!({"kind":"loading","reason":"missing_visible_main"})
                }));
            }
            None
        });
        let mut configured = settings();
        configured.navigation_retries = 1;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation.clone())
            .await
            .unwrap();
        if kind == Kind::Stopped {
            cancellation.cancel();
        }
        assert_eq!(
            browser
                .reacquire_profile_grid(None)
                .await
                .err()
                .unwrap()
                .kind,
            kind
        );
        assert_eq!(driver.count_op("navigate"), expected_navigations);
        browser.close().await.unwrap();
    }
    assert_eq!(
        grid_loading_reason(&json!({"reason":"private user-controlled data"})),
        "unclassified_readiness"
    );
}
