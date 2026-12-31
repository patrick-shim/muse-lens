//! Looking for the link of one post in the profile.
use super::*;

#[tokio::test]
async fn profile_link_search_rechecks_one_verified_intermediate_offset() {
    for (mode, offset, expect_seek, expect_click) in [
        ("verified", 300.0, true, true),
        ("still_missing", 300.0, true, false),
        ("stationary_ack", 300.0, true, false),
        ("unresolved", 300.0, false, false),
        ("same_offset", 600.0, false, false),
    ] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
        let click = scripts::anchor(PROFILE, "Target", true).unwrap();
        let down = scripts::search(PROFILE, "down").unwrap();
        let seek = scripts::seek(PROFILE, 300.0).unwrap();
        let expected_click = click.clone();
        let expected_down = down.clone();
        let expected_seek = seek.clone();
        let stationary_media = 0.05;
        let mut moves = 0;
        let mut movement_reads = 0;
        let mut missing_after_dwell = false;
        let mut sought = false;
        let mut seek_ack_at = None;
        let mut checked_after_seek = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/Target/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                let value = if sought && moves == 1 {
                    grid(if mode == "stationary_ack" {
                        600.0
                    } else {
                        300.0
                    })
                } else if moves == 0 {
                    grid(0.0)
                } else if moves == 1 {
                    movement_reads += 1;
                    if movement_reads <= 2 {
                        let mut value = grid(offset);
                        if mode == "unresolved" {
                            value["unresolvedMembers"] = json!([{
                                "shortcode": "Target",
                                "position": 1,
                                "pin_state": "unpinned",
                                "reason": "grid_membership_unresolved"
                            }]);
                        } else {
                            value["links"] = json!(["https://www.instagram.com/p/Target/"]);
                            value["observations"] = json!([{
                                "url": "https://www.instagram.com/p/Target/",
                                "pin_state": "unpinned",
                                "owner": PROFILE,
                                "ownership": "exact_profile_grid",
                                "position": 1
                            }]);
                            value["postObservationCount"] = json!(1);
                        }
                        value
                    } else {
                        grid(600.0)
                    }
                } else {
                    grid(900.0)
                };
                Some(Reply::json(value))
            } else if script == anchor {
                if sought {
                    if mode == "stationary_ack" && moves == 1 {
                        assert!(seek_ack_at.is_some_and(|at: Instant| {
                            at.elapsed() >= Duration::from_secs_f64(stationary_media)
                        }));
                    }
                    checked_after_seek = true;
                    Some(Reply::text(if expect_click {
                        "found"
                    } else {
                        "not_found"
                    }))
                } else {
                    missing_after_dwell |= moves == 1 && movement_reads >= 3;
                    Some(Reply::text("not_found"))
                }
            } else if script == expected_seek {
                assert!(expect_seek && !sought && missing_after_dwell, "{mode}");
                sought = true;
                seek_ack_at = Some(Instant::now());
                Some(Reply::text("scrolled"))
            } else if script == expected_down {
                assert!(
                    !sought || (mode == "stationary_ack" && checked_after_seek),
                    "{mode}"
                );
                moves += 1;
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert!(expect_click && checked_after_seek && !clicked, "{mode}");
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.5;
        configured.media = if mode == "stationary_ack" {
            stationary_media
        } else {
            0.5
        };
        configured.max_scrolls = if mode == "stationary_ack" { 3 } else { 2 };
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = browser.open_post("Target").await;
        if expect_click {
            result.unwrap();
            assert_eq!(browser.profile_link_shortcode(), Some("Target"), "{mode}");
        } else {
            assert_eq!(result.unwrap_err().kind, Kind::Navigation, "{mode}");
            assert_eq!(browser.profile_link_shortcode(), None, "{mode}");
        }
        assert_eq!(
            driver.count_script(&seek),
            usize::from(expect_seek),
            "{mode}"
        );
        assert_eq!(
            driver.count_script(&click),
            usize::from(expect_click),
            "{mode}"
        );
        assert_eq!(
            driver.count_script(&down),
            if expect_seek && mode != "stationary_ack" {
                1
            } else {
                2
            },
            "{mode}"
        );
        assert_eq!(driver.count_op("reload"), 0, "{mode}");
        assert_eq!(driver.count_op("navigate"), 0, "{mode}");
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn one_fresh_profile_load_recovers_target_missing_at_confirmed_bottom() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
    let click = scripts::anchor(PROFILE, "Target", true).unwrap();
    let expected_click = click.clone();
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let mut fresh = false;
    let mut moved = false;
    let mut clicked = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if request["op"] == "reload" {
            assert_eq!(request["args"]["url"], PROFILE_URL);
            fresh = true;
            return Some(Reply::text("reload_scheduled"));
        }
        if script == *scripts::STATUS {
            Some(Reply::json(status(if clicked {
                "/p/Target/"
            } else {
                "/fixture_profile/"
            })))
        } else if script == grid_script {
            Some(Reply::json(sized_grid(
                if moved { 700.0 } else { 0.0 },
                if fresh { 2000.0 } else { 800.0 },
            )))
        } else if script == anchor {
            Some(Reply::text(if fresh && moved {
                "found"
            } else {
                "not_found"
            }))
        } else if script == expected_search {
            assert!(
                fresh,
                "A confirmed partial bottom must be recovered before another scroll"
            );
            moved = true;
            Some(Reply::text("scrolled"))
        } else if script == expected_click {
            assert!(
                fresh && moved,
                "Only freshly verified target evidence permits a click"
            );
            clicked = true;
            Some(Reply::text("clicked"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.navigation = 0.2;
    configured.media = 0.02;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.open_post("Target").await.unwrap();
    assert_eq!(driver.count_op("reload"), 1);
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_script(&search), 1);
    assert_eq!(driver.count_script(&click), 1);
    assert!(driver.messages().iter().any(|message| {
        message.starts_with("Waiting for profile grid: reloading the exact profile once")
    }));
    browser.close().await.unwrap();
}

#[tokio::test]
async fn fresh_profile_recovery_shares_the_original_total_scroll_allowance() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
    let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let mut fresh = false;
    let mut scroll: f64 = 0.0;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if request["op"] == "reload" {
            assert_eq!(request["args"]["url"], PROFILE_URL);
            fresh = true;
            scroll = 0.0;
            return Some(Reply::text("reload_scheduled"));
        }
        if script == *scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == grid_script {
            Some(Reply::json(sized_grid(
                scroll,
                if fresh { 2000.0 } else { 1500.0 },
            )))
        } else if script == anchor {
            Some(Reply::text("not_found"))
        } else if script == expected_search {
            scroll = (scroll + 700.0).min(if fresh { 1200.0 } else { 700.0 });
            Some(Reply::text("scrolled"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.navigation = 0.2;
    configured.media = 0.02;
    configured.max_scrolls = 2;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser.open_post("Absent").await.unwrap_err().kind,
        Kind::Navigation
    );
    browser.close().await.unwrap();
    assert_eq!(driver.count_op("reload"), 1);
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_script(&search), 2);
    assert_eq!(driver.count_script(&click), 0);
    assert!(driver.messages().iter().any(|message| {
        message.contains("anchor_search; last=not_found; budget=max_scrolls; scrolls=2;")
    }));
}

#[tokio::test]
async fn fresh_profile_recovery_never_replays_ambiguous_or_failed_reload() {
    for mode in [
        "unknown_reload",
        "wrong_page",
        "unowned_grid",
        "loading_document",
        "cancelled",
    ] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let mut fresh = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                fresh = true;
                return Some(match mode {
                    "unknown_reload" => Reply::timeout(),
                    "wrong_page" => Reply::text("wrong_page"),
                    "cancelled" => {
                        trigger.cancel();
                        Reply::text("reload_scheduled")
                    }
                    _ => Reply::text("reload_scheduled"),
                });
            }
            if script == *scripts::STATUS {
                let mut current = status("/fixture_profile/");
                if fresh && mode == "loading_document" {
                    current["ready"] = json!("loading");
                }
                Some(Reply::json(current))
            } else if script == grid_script {
                Some(Reply::json(if fresh && mode == "unowned_grid" {
                    json!({"kind":"wrong_page"})
                } else {
                    sized_grid(0.0, 800.0)
                }))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.1;
        configured.media = 0.02;
        configured.navigation_retries = 3;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
            .await
            .unwrap();
        let expected = match mode {
            "unknown_reload" => Kind::PipeTimeout,
            "wrong_page" | "unowned_grid" => Kind::Validation,
            "cancelled" => Kind::Stopped,
            _ => Kind::Navigation,
        };
        assert_eq!(
            browser.open_post("Absent").await.unwrap_err().kind,
            expected
        );
        browser.close().await.unwrap();
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_script(&click), 0);
        assert_eq!(
            driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
            0
        );
    }
}

#[tokio::test]
async fn grid_seek_and_regular_moves_share_one_total_scroll_limit() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
    let seek = scripts::seek(PROFILE, 1200.0).unwrap();
    let expected_seek = seek.clone();
    let mut moved = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == grid_script {
            Some(Reply::json(grid(if moved { 1200.0 } else { 0.0 })))
        } else if script == anchor {
            Some(Reply::text("not_found"))
        } else if script == expected_seek {
            moved = true;
            Some(Reply::text("scrolled"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.max_scrolls = 1;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.grid_position = Some(GridPositionHint {
        generation: browser.generation,
        profile: PROFILE.into(),
        scroll: 1200.0,
    });
    assert_eq!(
        browser.open_post("Absent").await.unwrap_err().kind,
        Kind::Navigation
    );
    browser.close().await.unwrap();
    assert_eq!(driver.count_script(&seek), 1);
    assert_eq!(
        driver.count_script(&scripts::search(PROFILE, "up").unwrap()),
        0
    );
    assert_eq!(
        driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
        0
    );
    assert!(driver.messages().iter().any(|message| {
        message.contains("anchor_search; last=not_found; budget=max_scrolls; scrolls=1;")
    }));
}

#[tokio::test]
async fn progressing_anchor_search_renews_readiness_beyond_original_deadline() {
    let (driver, search, click) = deep_anchor_search_driver(3, false);
    let mut configured = settings();
    configured.navigation = 0.03;
    configured.scroll_delay = 0.07;
    configured.max_scrolls = 3;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    let started = Instant::now();
    browser.open_post("Deep").await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert_eq!(driver.count_script(&search), 3);
    assert_eq!(driver.count_script(&click), 1);
    assert_eq!(browser.proven_shortcode(), Some("Deep"));
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_op("reload"), 0);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn progressing_anchor_search_respects_total_scroll_limit() {
    let (driver, search, click) = deep_anchor_search_driver(3, false);
    let mut configured = settings();
    configured.navigation = 0.03;
    configured.scroll_delay = 0.07;
    configured.max_scrolls = 2;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser.open_post("Deep").await.unwrap_err().kind,
        Kind::Navigation
    );
    browser.close().await.unwrap();
    assert_eq!(driver.count_script(&search), 2);
    assert_eq!(driver.count_script(&click), 0);
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_op("reload"), 0);
    assert!(driver.messages().contains(&"Browser failure: anchor_search; last=not_found; budget=max_scrolls; scrolls=2; direction=down; reversed=true; start_y=0; start_height=5000; end_y=1000; end_height=5000.".to_owned()));
}

#[tokio::test]
async fn anchor_loading_after_progress_does_not_renew_readiness() {
    let (driver, search, click) = deep_anchor_search_driver(3, true);
    let mut configured = settings();
    configured.navigation = 0.03;
    configured.scroll_delay = 0.07;
    configured.max_scrolls = 3;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), browser.open_post("Deep"))
        .await
        .expect("Loading must exhaust the renewed readiness budget");
    assert_eq!(result.unwrap_err().kind, Kind::Navigation);
    browser.close().await.unwrap();
    assert_eq!(driver.count_script(&search), 1);
    assert_eq!(driver.count_script(&click), 0);
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_op("reload"), 0);
    assert!(driver.messages().contains(&"Browser failure: anchor_search; last=loading; budget=deadline; scrolls=1; direction=down; reversed=true; start_y=0; start_height=5000; end_y=500; end_height=5000.".to_owned()));
}

fn deep_anchor_search_driver(
    target_step: usize,
    loading_after_progress: bool,
) -> (Driver, String, String) {
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let anchor = scripts::anchor(PROFILE, "Deep", false).unwrap();
    let click = scripts::anchor(PROFILE, "Deep", true).unwrap();
    let expected_click = click.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let height = (target_step * 500 + 800).max(5_000);
    let mut steps = 0;
    let mut clicked = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status(if clicked {
                "/p/Deep/"
            } else {
                "/fixture_profile/"
            })));
        }
        if script == grid_script {
            return Some(Reply::json(
                json!({"kind":"grid","links":[],"observations":[],
                "postObservationCount":0,"profilePostCount":null,"height":height,
                "scrollY":steps * 500,"viewport":800,"maxScroll":height - 800,"bottom":false}),
            ));
        }
        if script == anchor {
            return Some(Reply::text(if loading_after_progress && steps > 0 {
                "loading"
            } else if steps >= target_step {
                "found"
            } else {
                "not_found"
            }));
        }
        if script == expected_search {
            steps += 1;
            return Some(Reply::text("scrolled"));
        }
        if script == expected_click {
            assert!(
                steps >= target_step,
                "Only the discovered target can be clicked"
            );
            clicked = true;
            return Some(Reply::text("clicked"));
        }
        None
    });
    (driver, search, click)
}

#[tokio::test]
async fn final_anchor_probe_runs_after_the_last_admitted_search_scroll() {
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
    let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
    let expected_click = click.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let mut moved = false;
    let mut clicked = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status(if clicked {
                "/p/Ab/"
            } else {
                "/fixture_profile/"
            })));
        }
        if script == grid_script {
            return Some(Reply::json(grid(if moved { 700.0 } else { 0.0 })));
        }
        if script == anchor {
            return Some(Reply::text(if moved { "found" } else { "not_found" }));
        }
        if script == expected_search {
            moved = true;
            return Some(Reply::text("scrolled"));
        }
        if script == expected_click {
            clicked = true;
            return Some(Reply::text("clicked"));
        }
        None
    });
    let mut configured = settings();
    configured.max_scrolls = 1;
    configured.navigation = 0.03;
    configured.scroll_delay = 0.07;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.open_post("Ab").await.unwrap();
    assert_eq!(driver.count_script(&search), 1);
    assert_eq!(driver.count_script(&click), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn a_search_that_takes_most_of_the_lists_of_a_day_is_given_up() {
    for (left, kind) in [(250, Kind::Navigation), (20, Kind::PaceWait)] {
        let fixture = crate::pace::permits::tests::Fixture::new();
        let (driver, search, click) = deep_anchor_search_driver(1_000, false);
        let mut configured = settings();
        configured.max_scrolls = 1_000;
        configured.action_pacing =
            crate::pace::pacing::ActionPacing::shared(fixture.lists_left(left).await, false);
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let error = browser.open_post("Deep").await.unwrap_err();
        // Only the second one is worth another try when the next lists may be read.
        assert_eq!(error.kind, kind, "{left}");
        assert_eq!(error.is_list_limit(), kind == Kind::PaceWait);
        // Two of three scrolls go through posts that the page has already.
        assert_eq!(driver.count_script(&search), 3 * left);
        assert_eq!(driver.count_script(&click), 0);
        browser.close().await.unwrap();
        crate::pace::permits::tests::unpaced();
    }
}
