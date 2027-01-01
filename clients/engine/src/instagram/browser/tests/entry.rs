//! From the grid into a post, with one click.
use super::*;

#[tokio::test]
async fn initial_post_restart_requires_admitted_post_provenance() {
    let driver = Driver::new(|_| None);
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    let error = browser.restart_post_from_first("Ab").await.unwrap_err();
    assert_eq!(error.kind, Kind::Validation);
    assert!(
        error
            .diagnostic()
            .starts_with("Local operation post_navigation failed.")
    );
    assert_eq!(driver.count_op("reload"), 0);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn ambiguous_click_and_reset_acknowledgements_use_read_only_reconciliation() {
    let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
    let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
    let expected_click = click.clone();
    let reset = scripts::reset(PROFILE).unwrap();
    let expected_reset = reset.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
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
            return Some(Reply::json(grid(0.0)));
        }
        if script == anchor {
            return Some(Reply::text("found"));
        }
        if script == expected_click {
            clicked = true;
            return Some(Reply::timeout());
        }
        if script == expected_reset {
            return Some(Reply::timeout());
        }
        None
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    browser.reset().await.unwrap();
    browser.open_post("Ab").await.unwrap();
    assert_eq!(driver.count_script(&click), 1);
    assert_eq!(driver.count_script(&reset), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn ambiguous_click_preserves_fatal_readiness_failures() {
    for (state, expected) in [
        ("login", Kind::Login),
        ("challenge", Kind::Restriction),
        ("rate_limited", Kind::RateLimited),
        ("invalid", Kind::Protocol),
    ] {
        let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
        let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
        let expected_click = click.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                let mut observed = status(if clicked {
                    "/p/Ab/"
                } else {
                    "/fixture_profile/"
                });
                if clicked {
                    observed["state"] = json!(state);
                }
                return Some(Reply::json(observed));
            }
            if script == grid_script {
                return Some(Reply::json(grid(0.0)));
            }
            if script == anchor {
                return Some(Reply::text("found"));
            }
            if script == expected_click {
                clicked = true;
                return Some(Reply::timeout());
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(browser.open_post("Ab").await.err().unwrap().kind, expected);
        assert_eq!(driver.count_script(&click), 1);
        browser.close().await.unwrap();
    }
}
