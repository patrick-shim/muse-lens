//! Remembered places of posts, which help and never decide.
use super::*;

#[tokio::test]
async fn finding_one_post_learns_a_later_target_without_another_grid_sweep() {
    fn observed_grid(scroll: f64) -> Value {
        let mut frame = sized_grid(scroll, 5000.0);
        let shortcode = if scroll == 1000.0 {
            Some("LookupB")
        } else if scroll == 2000.0 {
            Some("LookupA")
        } else {
            None
        };
        if let Some(shortcode) = shortcode {
            let url = format!("https://www.instagram.com/p/{shortcode}/");
            frame["links"] = json!([url]);
            frame["observations"] = json!([{
                "url": url, "pin_state": "unpinned",
                "owner": PROFILE, "ownership": "exact_profile_grid"
            }]);
            frame["postObservationCount"] = json!(1);
        }
        frame
    }
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor_a = scripts::anchor(PROFILE, "LookupA", false).unwrap();
    let anchor_b = scripts::anchor(PROFILE, "LookupB", false).unwrap();
    let click_a = scripts::anchor(PROFILE, "LookupA", true).unwrap();
    let click_b = scripts::anchor(PROFILE, "LookupB", true).unwrap();
    let expected_click_a = click_a.clone();
    let expected_click_b = click_b.clone();
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let seek_b = scripts::seek(PROFILE, 1000.0).unwrap();
    let expected_seek_b = seek_b.clone();
    let history = scripts::history(PROFILE, "LookupA").unwrap();
    let mut scroll = 0.0;
    let mut route = "/fixture_profile/";
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status(route)))
        } else if script == grid_script {
            Some(Reply::json(observed_grid(scroll)))
        } else if script == anchor_a {
            Some(Reply::text(if scroll == 2000.0 {
                "found"
            } else {
                "not_found"
            }))
        } else if script == anchor_b {
            Some(Reply::text(if scroll == 1000.0 {
                "found"
            } else {
                "not_found"
            }))
        } else if script == expected_search {
            scroll += 1000.0;
            Some(Reply::text("scrolled"))
        } else if script == expected_seek_b {
            scroll = 1000.0;
            Some(Reply::text("scrolled"))
        } else if script == expected_click_a {
            assert_eq!(scroll, 2000.0, "A coordinate is never click authority");
            route = "/p/LookupA/";
            Some(Reply::text("clicked"))
        } else if script == expected_click_b {
            assert_eq!(
                scroll, 1000.0,
                "The later target still requires a fresh exact hit"
            );
            route = "/p/LookupB/";
            Some(Reply::text("clicked"))
        } else if script == history {
            route = "/fixture_profile/";
            scroll = 0.0;
            Some(Reply::text("back_started"))
        } else {
            None
        }
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    browser.open_post("LookupA").await.unwrap();
    assert_eq!(driver.count_script(&search), 2);
    assert_eq!(browser.post_grid_positions["LookupB"].scroll, 1000.0);
    browser.open_post("LookupB").await.unwrap();
    assert_eq!(driver.count_script(&search), 2);
    assert_eq!(driver.count_script(&seek_b), 1);
    assert_eq!(driver.count_script(&click_a), 1);
    assert_eq!(driver.count_script(&click_b), 1);
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_op("reload"), 0);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn only_validated_grid_returns_learn_new_post_hints() {
    for mode in [
        "valid",
        "loading",
        "wrong_owner",
        "invalid_count",
        "wrong_page",
    ] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            if script != grid_script {
                return None;
            }
            reads += 1;
            let mut frame = grid(if reads == 1 { 1200.0 } else { 0.0 });
            frame["links"] = json!(["https://www.instagram.com/p/Observed/"]);
            frame["observations"] = json!([{
                "url": "https://www.instagram.com/p/Observed/", "pin_state": "unpinned",
                "owner": if mode == "wrong_owner" { "foreign_profile" } else { PROFILE },
                "ownership": "exact_profile_grid"
            }]);
            frame["postObservationCount"] = json!(if mode == "invalid_count" { 0 } else { 1 });
            if mode == "loading" {
                frame["kind"] = json!("loading");
                frame["reason"] = json!("missing_profile_owner");
            } else if mode == "wrong_page" {
                frame["kind"] = json!("wrong_page");
            }
            Some(Reply::json(frame))
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.remember_post_grid_position("Preserved", 700.0);
        let result = browser.grid().await;
        if mode == "valid" {
            result.unwrap();
            browser.grid().await.unwrap();
            assert_eq!(browser.post_grid_positions["Observed"].scroll, 1200.0);
        } else {
            assert_eq!(
                result.err().unwrap().kind,
                match mode {
                    "loading" => Kind::Grid,
                    "wrong_page" => Kind::Validation,
                    _ => Kind::Protocol,
                }
            );
            assert!(!browser.post_grid_positions.contains_key("Observed"));
        }
        assert_eq!(browser.post_grid_positions["Preserved"].scroll, 700.0);
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn discovered_post_hints_restore_each_target_before_a_fresh_click() {
    for (start, target) in [(0.0, 2400.0), (3200.0, 800.0)] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "HintTarget", false).unwrap();
        let click = scripts::anchor(PROFILE, "HintTarget", true).unwrap();
        let expected_click = click.clone();
        let seek = scripts::seek(PROFILE, target).unwrap();
        let expected_seek = seek.clone();
        let mut restored = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/HintTarget/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                Some(Reply::json(sized_grid(
                    if restored { target } else { start },
                    5000.0,
                )))
            } else if script == expected_seek {
                restored = true;
                Some(Reply::text("scrolled"))
            } else if script == anchor {
                Some(Reply::text(if restored { "found" } else { "not_found" }))
            } else if script == expected_click {
                assert!(restored, "A cached coordinate cannot authorize a click");
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let mut discovered = validate_grid(&sized_grid(target, 5000.0), PROFILE).unwrap();
        discovered.observations.push(Observation {
            shortcode: "HintTarget".into(),
            pin_state: "unpinned".into(),
            position: 1,
            membership_state: MembershipState::Verified,
        });
        browser.remember_grid_positions(&discovered);
        // A different previous post must not replace this target's own hint.
        browser.grid_position = Some(GridPositionHint {
            generation: browser.generation,
            profile: PROFILE.into(),
            scroll: 4200.0,
        });
        browser.open_post("HintTarget").await.unwrap();
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(driver.count_script(&click), 1);
        for direction in ["up", "down"] {
            assert_eq!(
                driver.count_script(&scripts::search(PROFILE, direction).unwrap()),
                0
            );
        }
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(browser.proven_shortcode(), Some("HintTarget"));
        assert_eq!(browser.post_grid_positions["HintTarget"].scroll, target);
        browser.close().await.unwrap();
        assert!(browser.post_grid_positions.is_empty());
        assert!(browser.post_grid_position_order.is_empty());
    }
}

#[tokio::test]
async fn stale_post_hint_clamps_then_searches_without_replaying_an_unknown_seek() {
    for unknown in [false, true] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "HintTarget", false).unwrap();
        let click = scripts::anchor(PROFILE, "HintTarget", true).unwrap();
        let expected_click = click.clone();
        let seek = scripts::seek(PROFILE, 1200.0).unwrap();
        let expected_seek = seek.clone();
        let up = scripts::search(PROFILE, "up").unwrap();
        let expected_up = up.clone();
        let mut offset = 0.0;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/HintTarget/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                Some(Reply::json(grid(offset)))
            } else if script == expected_seek {
                if unknown {
                    Some(Reply::timeout())
                } else {
                    offset = 1200.0;
                    Some(Reply::text("scrolled"))
                }
            } else if script == anchor {
                Some(Reply::text(if offset == 600.0 {
                    "found"
                } else {
                    "not_found"
                }))
            } else if script == expected_up {
                assert_eq!(offset, 1200.0);
                offset = 600.0;
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert_eq!(offset, 600.0);
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 2;
        // Allow the bounded hydration wait before exercising stale fallback.
        configured.navigation = 2.0;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let mut discovered = validate_grid(&sized_grid(9000.0, 10000.0), PROFILE).unwrap();
        discovered.observations.push(Observation {
            shortcode: "HintTarget".into(),
            pin_state: "unpinned".into(),
            position: 1,
            membership_state: MembershipState::Verified,
        });
        browser.remember_grid_positions(&discovered);
        let result = browser.open_post("HintTarget").await;
        if unknown {
            assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
        } else {
            result.unwrap();
            assert_eq!(browser.post_grid_positions["HintTarget"].scroll, 600.0);
        }
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(driver.count_script(&up), usize::from(!unknown));
        assert_eq!(driver.count_script(&click), usize::from(!unknown));
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn stale_depth_is_abandoned_once_across_fresh_profile_recovery() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
    let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
    let seek = scripts::seek(PROFILE, 1200.0).unwrap();
    let expected_seek = seek.clone();
    let up = scripts::search(PROFILE, "up").unwrap();
    let expected_up = up.clone();
    let down = scripts::search(PROFILE, "down").unwrap();
    let expected_down = down.clone();
    let mut offset = 0.0;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if request["op"] == "reload" {
            assert_eq!(request["args"]["url"], PROFILE_URL);
            offset = 0.0;
            Some(Reply::text("reload_scheduled"))
        } else if script == *scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == grid_script {
            Some(Reply::json(grid(offset)))
        } else if script == anchor {
            Some(Reply::text("not_found"))
        } else if script == expected_seek {
            offset = 1200.0;
            Some(Reply::text("scrolled"))
        } else if script == expected_up {
            offset = (offset - 600.0).max(0.0);
            Some(Reply::text("scrolled"))
        } else if script == expected_down {
            offset = (offset + 600.0).min(1200.0);
            Some(Reply::text("scrolled"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.max_scrolls = 8;
    configured.navigation = 0.2;
    configured.media = 0.02;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.grid_position = Some(GridPositionHint {
        generation: browser.generation,
        profile: PROFILE.into(),
        scroll: 9000.0,
    });
    assert_eq!(
        browser.open_post("Absent").await.unwrap_err().kind,
        Kind::Navigation
    );
    assert_eq!(driver.count_script(&seek), 1);
    assert_eq!(driver.count_script(&up), 2);
    assert_eq!(driver.count_script(&down), 4);
    assert_eq!(driver.count_script(&click), 0);
    assert_eq!(driver.count_op("reload"), 1);
    assert_eq!(driver.count_op("navigate"), 0);
    browser.close().await.unwrap();
    let messages = driver.messages();
    assert!(
        messages.iter().any(|message| {
            message.contains("anchor_search; last=not_found; budget=bottom; scrolls=7;")
        }),
        "{messages:?}"
    );
}

#[tokio::test]
async fn post_grid_hints_are_bounded_ephemeral_and_never_cross_owner_generation() {
    let driver = Driver::new(|_| None);
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    let mut frame = grid(0.0);
    frame["links"] = json!(["https://www.instagram.com/p/FirstSeen/"]);
    frame["observations"] = json!([{
        "url": "https://www.instagram.com/p/FirstSeen/",
        "pin_state": "unpinned",
        "owner": PROFILE,
        "ownership": "exact_profile_grid",
        "position": 1
    }]);
    frame["postObservationCount"] = json!(1);
    let mut observed = validate_grid(&frame, PROFILE).unwrap();
    browser.remember_grid_positions(&observed);
    observed.scroll = 1200.0;
    browser.remember_grid_positions(&observed);
    assert_eq!(browser.post_grid_positions["FirstSeen"].scroll, 0.0);
    for index in 0..MAX_POST_GRID_HINTS {
        browser.remember_post_grid_position(&format!("Bounded{index}"), 1200.0);
    }
    assert_eq!(browser.post_grid_positions.len(), MAX_POST_GRID_HINTS);
    assert_eq!(browser.post_grid_position_order.len(), MAX_POST_GRID_HINTS);
    assert!(!browser.post_grid_positions.contains_key("FirstSeen"));
    for scroll in [f64::NAN, f64::INFINITY, -1.0, 1e12 + 1.0] {
        browser.remember_post_grid_position("Unsafe", scroll);
    }
    assert!(!browser.post_grid_positions.contains_key("Unsafe"));
    for stale_generation in [false, true] {
        browser.remember_post_grid_position("Foreign", 1200.0);
        let hint = browser.post_grid_positions.get_mut("Foreign").unwrap();
        if stale_generation {
            hint.generation += 1;
        } else {
            hint.profile = "other_profile".into();
        }
        assert_eq!(browser.grid_restoration_target("Foreign", &observed), None);
        assert!(!browser.post_grid_positions.contains_key("Foreign"));
    }
    browser.replace().await.unwrap();
    assert!(browser.post_grid_positions.is_empty());
    assert!(browser.post_grid_position_order.is_empty());
    browser.remember_post_grid_position("Current", 1200.0);
    browser.close().await.unwrap();
    assert!(browser.post_grid_positions.is_empty());
    assert!(browser.post_grid_position_order.is_empty());
}

#[tokio::test]
async fn grid_position_hint_cannot_cross_profile_or_generation() {
    for foreign_profile in [false, true] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(grid(0.0)))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 0;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.grid_position = Some(GridPositionHint {
            generation: browser.generation + u64::from(!foreign_profile),
            profile: if foreign_profile {
                "other_profile"
            } else {
                PROFILE
            }
            .into(),
            scroll: 700.0,
        });
        assert_eq!(
            browser.open_post("Absent").await.unwrap_err().kind,
            Kind::Navigation
        );
        assert!(browser.grid_position.is_none());
        assert_eq!(
            driver.count_script(&scripts::seek(PROFILE, 700.0).unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
    let driver = Driver::new(|_| None);
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    browser.grid_position = Some(GridPositionHint {
        generation: browser.generation,
        profile: PROFILE.into(),
        scroll: 700.0,
    });
    browser.replace().await.unwrap();
    assert!(browser.grid_position.is_none());
    browser.close().await.unwrap();
}
