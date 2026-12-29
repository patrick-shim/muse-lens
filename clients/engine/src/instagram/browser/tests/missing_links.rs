//! A link that is not there: skipped only with proof.
use super::*;

#[tokio::test]
async fn missing_link_skip_requires_healthy_direct_and_reloaded_profile_proof() {
    for (eligible, owner, metadata, health, should_skip) in [
        (false, "owner_missing", None, "ready", true),
        (false, "owner_unverified", None, "ready", true),
        (false, "possible_collaborator", None, "ready", false),
        (true, "possible_collaborator", None, "ready", false),
        (
            false,
            "unavailable",
            Some("membership_unverified"),
            "ready",
            true,
        ),
        (
            true,
            "unavailable",
            Some("membership_unverified"),
            "ready",
            false,
        ),
        (
            true,
            "unavailable",
            Some("membership_refusal_missing_exact_marker"),
            "ready",
            false,
        ),
        (
            false,
            "unavailable",
            Some("membership_unavailable"),
            "ready",
            true,
        ),
        (
            true,
            "unavailable",
            Some("membership_unavailable"),
            "ready",
            true,
        ),
        (
            true,
            "unavailable",
            Some("membership_unavailable"),
            "unavailable",
            false,
        ),
        (false, "owner_missing", None, "unavailable", false),
    ] {
        let mut path = "/fixture_profile/".to_owned();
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
                let mut reply = status(&path);
                reply["hasMain"] = json!(true);
                Some(Reply::json(reply))
            } else if script == scripts::worklist_media(PROFILE, "Absent").unwrap() {
                Some(Reply::json(
                    json!({"kind":"loading","reason":"missing_post_owner"}),
                ))
            } else if script == scripts::ownership_skip_check(PROFILE, "Absent", false).unwrap() {
                assert_eq!(path, "/p/Absent/");
                Some(Reply::text(owner))
            } else if script == scripts::membership_check(PROFILE, "Absent").unwrap() {
                assert_eq!(path, "/p/Absent/");
                assert_eq!(
                    request["args"]["ownership_document"]["entry"],
                    "membership_check"
                );
                Some(Reply::text(
                    metadata.expect("Only unavailable ownership uses metadata"),
                ))
            } else if script == scripts::grid(PROFILE).unwrap() {
                assert_eq!(path, "/fixture_profile/");
                Some(Reply::json(sized_grid(0.0, 800.0)))
            } else if script == scripts::anchor(PROFILE, "Absent", false).unwrap() {
                Some(Reply::text("not_found"))
            } else if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                Some(Reply::text(health))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.03;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let member = if eligible {
            workflow::WorklistPost::ownership_skip_fixture("Absent", PROFILE)
        } else {
            workflow::WorklistPost::fixture("Absent", PROFILE)
        };
        let error = browser.open_worklist_post(member).await.unwrap_err();
        assert_eq!(error.kind, Kind::Navigation);
        assert_eq!(error.is_settled_missing_profile_link(), health == "ready");
        assert_eq!(
            workflow::permanent_skip(&error),
            should_skip.then_some(("navigation", "navigation_failed"))
        );
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(
            driver.count_script(&scripts::membership_check(PROFILE, "Absent").unwrap()),
            usize::from(metadata.is_some())
        );
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "Absent", true).unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn a_list_that_stopped_at_a_failed_request_proves_nothing() {
    // When a request of the page fails: in the first list, in the one that is opened anew, and
    // there before more posts came, so that it did not stop the list.
    for (reloads, grows, proven) in [(0, false, true), (1, false, false), (1, true, true)] {
        let fixture = crate::pace::permits::tests::Fixture::new();
        let host = fixture.host.clone();
        host.facts.lock().unwrap().failed = Some(0);
        let (mut reloaded, mut looks) = (0, 0);
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                (reloaded, looks) = (reloaded + 1, 0);
                return None;
            }
            if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == scripts::grid(PROFILE).unwrap() {
                // More posts come after each look, three times.
                let more = if grows && reloaded == 1 {
                    looks.min(3)
                } else {
                    0
                };
                Some(Reply::json(sized_grid(0.0, 800.0 + 3.0 * f64::from(more))))
            } else if script == scripts::anchor(PROFILE, "Absent", false).unwrap() {
                looks += 1;
                if looks == 1 && reloaded == reloads {
                    *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
                }
                Some(Reply::text("not_found"))
            } else if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                Some(Reply::text("ready"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.03;
        configured.action_pacing = crate::pace::pacing::ActionPacing::asking(
            crate::pace::permits::tests::generous_in(&fixture),
        );
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let error = browser.open_worklist_profile_link("Absent", true).await;
        let error = error.unwrap_err();
        assert_eq!(error.kind, Kind::Navigation, "{reloads} {grows}");
        assert_eq!(
            workflow::permanent_skip(&error).is_some(),
            proven,
            "{reloads} {grows}"
        );
        // It is left for a later run in any case.
        assert!(workflow::recoverable(&error).is_some());
        assert_eq!(driver.count_op("reload"), 1);
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_grid_refusal_reacquires_only_after_an_explicit_refusal() {
    for (repeat, unknown_at_read, recovered) in [
        (false, None, false),
        (true, None, false),
        (false, Some(2), false),
        (false, Some(4), false),
        (false, None, true),
    ] {
        let mut reopened = false;
        let mut entered = false;
        let mut reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "navigate" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                reopened = true;
                return Some(Reply::text("started"));
            }
            if script == *scripts::STATUS {
                Some(Reply::json(status(if entered {
                    "/p/Absent/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == scripts::grid(PROFILE).unwrap() {
                reads += 1;
                Some(Reply::json(
                    if unknown_at_read == Some(reads) || (repeat && reads > 1) {
                        json!({"kind":"wrong_page"})
                    } else {
                        grid(if unknown_at_read == Some(4) && reads > 1 {
                            80.0
                        } else {
                            0.0
                        })
                    },
                ))
            } else if script == scripts::anchor(PROFILE, "Absent", false).unwrap() {
                Some(Reply::text(if recovered && reopened {
                    "found"
                } else {
                    "not_found"
                }))
            } else if script == scripts::anchor(PROFILE, "Absent", true).unwrap() {
                assert!(recovered && reopened);
                entered = true;
                Some(Reply::text("clicked"))
            } else if script == scripts::search(PROFILE, "down").unwrap() {
                Some(if unknown_at_read.is_some() {
                    Reply::timeout()
                } else {
                    Reply::text("wrong_page")
                })
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), unpaced(), Cancellation::default())
            .await
            .unwrap();
        let error = browser.open_worklist_profile_link("Absent", true).await;
        if recovered {
            error.unwrap();
            assert_eq!(browser.profile_link_shortcode(), Some("Absent"));
            assert_eq!(driver.count_op("navigate"), 1);
            browser.close().await.unwrap();
            continue;
        }
        let error = error.unwrap_err();
        if unknown_at_read.is_some() {
            assert_eq!(error.kind, Kind::PipeTimeout);
            assert_eq!(driver.count_op("navigate"), 0);
        } else {
            assert!(error.is_grid_route_refusal());
            assert!(error.diagnostic().contains(if repeat {
                "reading the grid"
            } else {
                "scrolling the grid"
            }));
            assert_eq!(driver.count_op("navigate"), 1);
        }
        assert_eq!(workflow::permanent_skip(&error), None);
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn absent_anchor_at_bottom_remains_finite_and_cancellable() {
    for cancel in [false, true] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let mut reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                reads += 1;
                if cancel && reads >= 3 {
                    trigger.cancel();
                }
                Some(Reply::json(sized_grid(0.0, 800.0)))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.03;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
            .await
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(2), browser.open_post("Absent"))
            .await
            .expect("Rendered bottom waiting must remain bounded");
        assert_eq!(
            result.unwrap_err().kind,
            if cancel {
                Kind::Stopped
            } else {
                Kind::Navigation
            }
        );
        browser.close().await.unwrap();
        assert_eq!(driver.count_script(&click), 0);
        assert_eq!(
            driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
            0
        );
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), usize::from(!cancel));
        if !cancel {
            assert!(driver.messages().iter().any(|message| {
                message.contains("anchor_search; last=not_found; budget=bottom; scrolls=0;")
            }));
        }
    }
}

#[tokio::test]
async fn grid_seek_preserves_owner_refusal_and_ambiguous_acknowledgment_rules() {
    for mode in [
        "wrong_page",
        "unknown_stationary",
        "unknown_growth",
        "unknown_moved",
    ] {
        let seek = scripts::seek(PROFILE, 700.0).unwrap();
        let expected_seek = seek.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut dispatched = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == expected_seek {
                dispatched = true;
                Some(if mode == "wrong_page" {
                    Reply::text("wrong_page")
                } else {
                    Reply::timeout()
                })
            } else if script == grid_script {
                Some(Reply::json(if mode == "unknown_growth" && dispatched {
                    sized_grid(0.0, 2200.0)
                } else {
                    grid(if dispatched && mode == "unknown_moved" {
                        700.0
                    } else {
                        0.0
                    })
                }))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        let result = browser
            .seek_grid_position(&before, 700.0, GridMotion::RestorePosition)
            .await;
        match mode {
            "wrong_page" => assert_eq!(result.err().unwrap().kind, Kind::Validation),
            "unknown_stationary" | "unknown_growth" => {
                assert_eq!(result.err().unwrap().kind, Kind::PipeTimeout)
            }
            _ => assert_eq!(result.unwrap().scroll, 700.0),
        }
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        browser.close().await.unwrap();
    }
}
