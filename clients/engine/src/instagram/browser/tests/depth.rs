//! Going back to the depth where the last post was.
use super::*;

#[tokio::test]
async fn restored_grid_position_reuses_verified_entry_without_direct_post_navigation() {
    for restored_scroll in [0.0, 500.0] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let previous_probe = scripts::anchor(PROFILE, "Previous", false).unwrap();
        let previous_click = scripts::anchor(PROFILE, "Previous", true).unwrap();
        let next_probe = scripts::anchor(PROFILE, "Next", false).unwrap();
        let next_click = scripts::anchor(PROFILE, "Next", true).unwrap();
        let expected_click = next_click.clone();
        let history = scripts::history(PROFILE, "Previous").unwrap();
        let expected_history = history.clone();
        let seek = scripts::seek(PROFILE, 2000.0).unwrap();
        let expected_seek = seek.clone();
        let mut path = "/fixture_profile/";
        let mut scroll = 2000.0;
        let mut restored = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status(path)))
            } else if script == grid_script {
                Some(Reply::json(sized_grid(scroll, 5000.0)))
            } else if script == previous_probe {
                Some(Reply::text("found"))
            } else if script == previous_click {
                path = "/p/Previous/";
                Some(Reply::text("clicked"))
            } else if script == expected_history {
                path = "/fixture_profile/";
                scroll = restored_scroll;
                Some(Reply::text("back_started"))
            } else if script == next_probe {
                Some(Reply::text(if restored { "found" } else { "not_found" }))
            } else if script == expected_seek {
                scroll = 2000.0;
                restored = true;
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert!(restored, "A position hint alone never admits a click");
                path = "/p/Next/";
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Previous").await.unwrap();
        assert_eq!(browser.grid_position.as_ref().unwrap().scroll, 2000.0);
        browser.open_post("Next").await.unwrap();
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(driver.count_script(&next_click), 1);
        assert_eq!(driver.count_script(&history), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert!(driver.messages().iter().any(|message| {
            message.starts_with("Restoring profile grid position: currently loaded ")
        }));
        browser.close().await.unwrap();
        assert!(browser.grid_position.is_none());
    }
}

#[tokio::test]
async fn remembered_depth_survives_a_shrunken_grid_and_progressive_regrowth() {
    let mut failures = Vec::new();
    for target_specific in [false, true] {
        let depth = if target_specific { 4800.0 } else { 6000.0 };
        let grid_script = scripts::grid(PROFILE).unwrap();
        let previous_probe = scripts::anchor(PROFILE, "Previous", false).unwrap();
        let previous_click = scripts::anchor(PROFILE, "Previous", true).unwrap();
        let next_probe = scripts::anchor(PROFILE, "Next", false).unwrap();
        let next_click = scripts::anchor(PROFILE, "Next", true).unwrap();
        let expected_click = next_click.clone();
        let history = scripts::history(PROFILE, "Previous").unwrap();
        let expected_history = history.clone();
        let up = scripts::search(PROFILE, "up").unwrap();
        let expected_up = up.clone();
        let down = scripts::search(PROFILE, "down").unwrap();
        let expected_down = down.clone();
        let seeks =
            [1200.0, 3000.0, depth].map(|target| (scripts::seek(PROFILE, target).unwrap(), target));
        let expected_seeks = seeks.clone();
        let mut path = "/fixture_profile/";
        let mut scroll = 6000.0;
        let mut height = 8000.0;
        let mut pending_growth = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status(path)))
            } else if script == grid_script {
                if pending_growth {
                    height = if height == 2000.0 { 3800.0 } else { 7400.0 };
                    pending_growth = false;
                }
                Some(Reply::json(sized_grid(scroll, height)))
            } else if script == previous_probe {
                Some(Reply::text("found"))
            } else if script == previous_click {
                path = "/p/Previous/";
                Some(Reply::text("clicked"))
            } else if script == expected_history {
                path = "/fixture_profile/";
                scroll = 0.0;
                height = 2000.0;
                Some(Reply::text("back_started"))
            } else if script == next_probe {
                if scroll == depth {
                    Some(Reply::text("found"))
                } else {
                    pending_growth = scroll == height - 800.0 && height < 7400.0;
                    Some(Reply::text("not_found"))
                }
            } else if let Some((_, target)) = expected_seeks
                .iter()
                .find(|(expected, _)| script == expected)
            {
                assert!(
                    *target <= height - 800.0,
                    "A seek stays within loaded geometry"
                );
                scroll = *target;
                Some(Reply::text("scrolled"))
            } else if script == expected_up {
                scroll = (scroll - 600.0).max(0.0);
                Some(Reply::text("scrolled"))
            } else if script == expected_down {
                scroll = (scroll + 600.0).min(height - 800.0);
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert_eq!(scroll, depth, "Only a fresh exact target admits the click");
                path = "/p/Next/";
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 3;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Previous").await.unwrap();
        assert_eq!(browser.grid_position.as_ref().unwrap().scroll, 6000.0);
        if target_specific {
            browser.remember_post_grid_position("Next", depth);
        }
        if let Err(error) = browser.open_post("Next").await {
            failures.push((target_specific, error.kind));
            browser.close().await.unwrap();
            continue;
        }
        for (seek, _) in seeks {
            assert_eq!(driver.count_script(&seek), 1);
        }
        assert_eq!(driver.count_script(&up), 0);
        assert_eq!(driver.count_script(&down), 0);
        assert_eq!(driver.count_script(&next_click), 1);
        assert_eq!(driver.count_script(&history), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(browser.post_grid_positions["Next"].scroll, depth);
        browser.close().await.unwrap();
    }
    assert!(
        failures.is_empty(),
        "Failed target-specific modes: {failures:?}"
    );
}

#[tokio::test]
async fn bottom_hydration_growth_reopens_search_before_deferral() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Deep", false).unwrap();
    let click = scripts::anchor(PROFILE, "Deep", true).unwrap();
    let expected_click = click.clone();
    let search = scripts::search(PROFILE, "down").unwrap();
    let expected_search = search.clone();
    let mut reads = 0;
    let mut grown = false;
    let mut moved = false;
    let mut clicked = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status(if clicked {
                "/p/Deep/"
            } else {
                "/fixture_profile/"
            })))
        } else if script == grid_script {
            reads += 1;
            grown |= reads >= 4;
            Some(Reply::json(sized_grid(
                if moved { 700.0 } else { 0.0 },
                if grown { 2000.0 } else { 800.0 },
            )))
        } else if script == anchor {
            Some(Reply::text(if moved { "found" } else { "not_found" }))
        } else if script == expected_search {
            assert!(grown, "The old rendered bottom cannot admit a scroll");
            moved = true;
            Some(Reply::text("scrolled"))
        } else if script == expected_click {
            assert!(moved);
            clicked = true;
            Some(Reply::text("clicked"))
        } else {
            None
        }
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    browser.open_post("Deep").await.unwrap();
    assert_eq!(driver.count_script(&search), 1);
    assert_eq!(driver.count_script(&click), 1);
    assert_eq!(driver.count_op("navigate"), 0);
    assert!(
        driver
            .messages()
            .iter()
            .any(|message| { message.starts_with("Waiting for profile grid: currently loaded ") })
    );
    assert!(
        driver
            .messages()
            .iter()
            .all(|message| !message.contains("anchor_search;"))
    );
    browser.close().await.unwrap();
}
