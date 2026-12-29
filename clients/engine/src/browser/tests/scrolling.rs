//! Moving on the page, never twice for one answer.
use super::*;

#[tokio::test]
async fn scroll_reconciles_movement_before_waiting_for_remaining_dwell() {
    for (unknown, late_geometry) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut moved_at = None;
        let initial_scroll = if late_geometry { 700.0 } else { 0.0 };
        let moved_scroll = if late_geometry { 0.0 } else { 700.0 };
        let samples = Arc::new(Mutex::new(Vec::new()));
        let captured_samples = samples.clone();
        let scroll_script = scripts::scroll(PROFILE).unwrap();
        let expected_scroll = scroll_script.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            if script == expected_scroll {
                moved_at = Some(Instant::now());
                return Some(if unknown {
                    Reply::timeout()
                } else {
                    Reply::text("scrolled")
                });
            }
            if script == grid_script {
                let late = late_geometry
                    && moved_at.is_some_and(|started: Instant| {
                        started.elapsed() >= Duration::from_millis(50)
                    });
                let scroll = if late {
                    400.0
                } else if moved_at.is_some() {
                    moved_scroll
                } else {
                    initial_scroll
                };
                captured_samples.lock().unwrap().push(scroll);
                return Some(Reply::json(if late {
                    sized_grid(scroll, 1600.0)
                } else {
                    grid(scroll)
                }));
            }
            None
        });
        let mut configured = unpaced();
        configured.scroll_delay = 0.09;
        configured.media = 0.025;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(initial_scroll), PROFILE).unwrap();
        let started = Instant::now();
        let actual = browser.scroll(&before, None).await.unwrap();
        assert_eq!(actual.scroll, if late_geometry { 400.0 } else { 700.0 });
        assert_eq!(actual.height, if late_geometry { 1600.0 } else { 2000.0 });
        assert!(started.elapsed() >= Duration::from_millis(80));
        assert_eq!(driver.count_script(&scroll_script), 1);
        {
            let samples = samples.lock().unwrap();
            assert!(samples.len() >= 3);
            assert_eq!(&samples[..2], &[moved_scroll, moved_scroll]);
            assert_eq!(samples.last(), Some(&actual.scroll));
        }
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn ambiguous_scroll_without_movement_is_never_replayed() {
    let scroll_script = scripts::scroll(PROFILE).unwrap();
    let expected_scroll = scroll_script.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status("/fixture_profile/")));
        }
        if script == expected_scroll {
            return Some(Reply::timeout());
        }
        if script == grid_script {
            return Some(Reply::json(grid(0.0)));
        }
        None
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    let before = validate_grid(&grid(0.0), PROFILE).unwrap();
    assert_eq!(
        browser.scroll(&before, None).await.err().unwrap().kind,
        Kind::PipeTimeout
    );
    assert_eq!(driver.count_script(&scroll_script), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn grid_motion_dispatch_refusals_are_closed_and_preserve_errors() {
    for reset in [true, false] {
        for (reply, rejected, kind, reason) in [
            ("loading", false, Kind::Grid, Some("loading")),
            ("wrong_page", false, Kind::Validation, Some("wrong_page")),
            (
                "PRIVATE_RAW_REPLY https://private.invalid/?token=private",
                false,
                Kind::Grid,
                Some("unclassified_reply"),
            ),
            ("navigation_failed", true, Kind::Navigation, None),
        ] {
            let mutation = if reset {
                scripts::reset(PROFILE).unwrap()
            } else {
                scripts::scroll(PROFILE).unwrap()
            };
            let expected_mutation = mutation.clone();
            let driver = Driver::new(move |request| {
                if request["args"]["script"] == expected_mutation {
                    Some(if rejected {
                        Reply {
                            value: Err(reply),
                            delay: Duration::ZERO,
                        }
                    } else {
                        Reply::text(reply)
                    })
                } else {
                    // What stands there instead is looked at.
                    (request["args"]["script"] == *scripts::STATUS)
                        .then(|| Reply::json(status("/another_profile/")))
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), unpaced(), Cancellation::default())
                    .await
                    .unwrap();
            let error = if reset {
                browser.reset().await.err().unwrap()
            } else {
                let before = validate_grid(&grid(0.0), PROFILE).unwrap();
                browser.scroll(&before, None).await.err().unwrap()
            };
            assert_eq!(error.kind, kind);
            assert!(
                error
                    .diagnostic()
                    .starts_with("Local operation profile_grid failed.")
            );
            browser.close().await.unwrap();
            let expected = reason
                .map(|reason| {
                    format!(
                        "Browser refusal: profile_{}; reason={reason}.",
                        if reset { "reset" } else { "scroll" },
                    )
                })
                .into_iter()
                .collect::<Vec<_>>();
            assert_eq!(driver.messages(), expected);
            assert!(
                driver
                    .messages()
                    .iter()
                    .all(|message| !message.contains("PRIVATE_RAW_REPLY")
                        && !message.contains("https://"))
            );
            assert_eq!(driver.count_script(&mutation), 1);
            assert_eq!(
                driver.count_op("evaluate"),
                1 + usize::from(reply == "wrong_page")
            );
            for op in ["navigate", "reload", "replace"] {
                assert_eq!(driver.count_op(op), 0);
            }
        }
    }
}

#[tokio::test]
async fn reset_progress_deadline_diagnostic_preserves_error_and_single_mutation() {
    for unknown in [false, true] {
        let mutation = scripts::reset(PROFILE).unwrap();
        let expected_mutation = mutation.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut grids = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == expected_mutation {
                Some(if unknown {
                    Reply::timeout()
                } else {
                    Reply::text("reset")
                })
            } else if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                grids += 1;
                Some(Reply::json(grid(if grids == 1 { 240.0 } else { 120.0 })))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let error = browser.reset().await.err().unwrap();
        assert_eq!(error.kind, Kind::Grid);
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation profile_grid failed.")
        );
        browser.close().await.unwrap();
        assert_eq!(
            driver.messages(),
            vec![format!(
                "Browser failure: profile_reset; reason=top_not_observed; unknown_acknowledgement={unknown}; first_y=240; first_height=2000; first_viewport=800; last_y=120; last_height=2000; last_viewport=800."
            )]
        );
        assert_eq!(driver.count_script(&mutation), 1);
        assert!(driver.count_script(&scripts::grid(PROFILE).unwrap()) >= 2);
        for op in ["navigate", "reload", "replace"] {
            assert_eq!(driver.count_op(op), 0);
        }
    }
}

#[tokio::test]
async fn scroll_progress_deadline_diagnostic_preserves_error_and_single_mutation() {
    for (unknown, seek) in [(false, false), (true, true)] {
        let mutation = if seek {
            scripts::seek(PROFILE, 600.0).unwrap()
        } else {
            scripts::scroll(PROFILE).unwrap()
        };
        let expected_mutation = mutation.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == expected_mutation {
                Some(if unknown {
                    Reply::timeout()
                } else {
                    Reply::text("scrolled")
                })
            } else if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(grid(0.0)))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        let error = if seek {
            browser
                .seek_grid_position(&before, 600.0, GridMotion::RestorePosition)
                .await
                .err()
                .unwrap()
        } else {
            browser.scroll(&before, None).await.err().unwrap()
        };
        assert_eq!(
            error.kind,
            if unknown {
                Kind::PipeTimeout
            } else {
                Kind::Grid
            }
        );
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation profile_grid failed.")
        );
        browser.close().await.unwrap();
        assert_eq!(
            driver.messages(),
            vec![format!(
                "Browser failure: profile_scroll; reason=movement_not_confirmed; unknown_acknowledgement={unknown}; offset_required={seek}; before_y=0; before_height=2000; before_viewport=800; after_y=0; after_height=2000; after_viewport=800."
            )]
        );
        assert_eq!(driver.count_script(&mutation), 1);
        for op in ["navigate", "reload", "replace"] {
            assert_eq!(driver.count_op(op), 0);
        }
    }
}
