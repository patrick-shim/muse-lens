//! Asking for leave before Instagram is asked for anything.
use super::*;

#[tokio::test]
async fn request_pacing_keeps_reads_unpaced_and_navigation_outside_request_budget() {
    let driver = Driver::new(|request| {
        if request["args"]["script"] == *scripts::STATUS {
            return Some(Reply::json(status("/fixture_profile/")));
        }
        None
    });
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_millis(140));
    configured.navigation_delay = 0.03;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.status().await.unwrap();
    assert_eq!(browser.pacing_elapsed(), Duration::ZERO);
    let started = Instant::now();
    browser.navigate(PROFILE_URL).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(165));
    assert_eq!(driver.count_op("navigate"), 1);
    assert!(browser.pacing_elapsed() >= Duration::from_millis(140));
    browser.close().await.unwrap();
    assert!(
        driver
            .messages()
            .iter()
            .any(|event| event == "Request pacing: waiting 0.140 seconds before navigation.")
    );
}

#[tokio::test]
async fn no_page_scroll_or_slide_during_a_long_wait() {
    let fixture = crate::pace::permits::tests::Fixture::new();
    let pace = fixture.hurried();
    let driver = Driver::new(|request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        (script == *scripts::STATUS).then(|| Reply::json(status("/fixture_profile/")))
    });
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.navigate(PROFILE_URL).await.unwrap();
    pace.rate_limited(None, &Cancellation::default())
        .await
        .unwrap();
    let before = validate_grid(&grid(0.0), PROFILE).unwrap();
    let signature = media()["signature"].as_str().unwrap().to_owned();
    for refused in [
        browser.navigate(PROFILE_URL).await.err(),
        browser.reload(PROFILE_URL).await.err(),
        browser.reset().await.err(),
        browser.scroll(&before, None).await.err(),
        browser.next("Ab", &signature).await.err(),
    ] {
        let refused = refused.unwrap();
        assert_eq!(refused.kind, Kind::PaceWait);
        assert!(refused.hold().unwrap().seconds.unwrap() > 28_000);
        assert!(workflow::recoverable(&refused).is_none());
    }
    {
        let requests = driver.requests.lock().unwrap();
        assert_eq!(requests.iter().filter(|r| scripts::counts(r)).count(), 1);
        assert!(requests.iter().all(|request| {
            !request["args"]["script"]
                .as_str()
                .unwrap_or("")
                .contains("transportNext(\"")
        }));
    }
    fixture.rules().later += 28_801;
    browser.navigate(PROFILE_URL).await.unwrap();
    assert_eq!(driver.count_op("navigate"), 2);
    assert_eq!(fixture.rules().granted, 2);
    browser.close().await.unwrap();
    crate::pace::permits::tests::unpaced();
}

#[tokio::test]
async fn a_permit_that_ends_while_the_grid_is_read_is_asked_for_again() {
    let fixture = crate::pace::permits::tests::Fixture::new();
    fixture.rules().permits = [3].into();
    let scroll_script = scripts::scroll(PROFILE).unwrap();
    let expected = scroll_script.clone();
    let mut reads = 0;
    let driver = Driver::new(move |request| {
        if request["op"] != "evaluate" {
            return None;
        }
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status("/fixture_profile/")));
        }
        if script == expected {
            return Some(Reply::text("moved"));
        }
        reads += 1;
        let mut reply = Reply::json(grid(if reads > 2 { 700.0 } else { 0.0 }));
        if reads == 1 {
            reply.delay = Duration::from_millis(3_100);
        }
        Some(reply)
    });
    let mut configured = settings();
    configured.automation = 5.0;
    configured.media = 5.0;
    configured.action_pacing = crate::pace::pacing::ActionPacing::shared(fixture.hurried(), false)
        .resting(Duration::from_millis(1));
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    let before = validate_grid(&grid(0.0), PROFILE).unwrap();
    let _ = browser.scroll(&before, None).await;
    assert_eq!(driver.count_script(&scroll_script), 1);
    assert_eq!(fixture.rules().granted, 2);
    browser.close().await.unwrap();
    crate::pace::permits::tests::unpaced();
}

#[tokio::test]
async fn pages_tell_how_quickly_and_how_well_instagram_answered() {
    for (http, delay, late, expected) in [
        ("200", 150, false, Some(Some(150..450))),
        ("503", 0, false, Some(None)),
        ("404", 0, false, None),
        // The pages of the old view stay readable, but there was no answer.
        ("0", 0, true, None),
        ("200", 0, true, Some(Some(500..900))),
    ] {
        let fixture = crate::pace::permits::tests::Fixture::new();
        let pace = fixture.hurried();
        let mut asked = 0;
        let driver = Driver::answering(http, move |request| {
            (request["args"]["script"] == *scripts::STATUS).then(|| {
                asked += 1;
                let mut value = status("/fixture_profile/");
                if late {
                    value["hasMain"] = json!(false);
                }
                let mut reply = Reply::json(value);
                if asked == 1 {
                    reply.delay = Duration::from_millis(delay);
                }
                reply
            })
        });
        let mut configured = settings();
        configured.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(browser.navigate(PROFILE_URL).await.is_err(), late);
        let loads = pace.loads().await;
        match expected {
            None => assert!(loads.is_empty(), "{http}"),
            Some(None) => assert_eq!(loads, [None], "{http}"),
            Some(Some(range)) => {
                assert_eq!(loads.len(), 1, "{http}");
                assert!(range.contains(&loads[0].unwrap()), "{http} {loads:?}");
            }
        }
        browser.close().await.unwrap();
        crate::pace::permits::tests::unpaced();
    }
}

#[tokio::test]
async fn request_pacing_cancellation_dispatches_no_navigation_and_preserves_close() {
    let driver = Driver::new(|_| None);
    let cancellation = Cancellation::default();
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_secs(1));
    let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation.clone())
        .await
        .unwrap();
    let cancel = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancellation.cancel();
    };
    let (result, ()) = tokio::join!(browser.navigate(PROFILE_URL), cancel);
    assert_eq!(result.unwrap_err().kind, Kind::Stopped);
    assert_eq!(driver.count_op("navigate"), 0);
    browser.close().await.unwrap();
    assert_eq!(driver.count_op("close"), 1);
}

#[tokio::test]
async fn request_pacing_refreshes_scroll_baseline_without_inventing_movement_or_resetting_budgets()
{
    let scroll = scripts::scroll(PROFILE).unwrap();
    let expected = scroll.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status("/fixture_profile/")));
        }
        if script == expected {
            return Some(Reply::timeout());
        }
        if script == grid_script {
            return Some(Reply::json(grid(400.0)));
        }
        None
    });
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_millis(120));
    configured.media = 0.015;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    let before = validate_grid(&grid(0.0), PROFILE).unwrap();
    let mut outer = ReadinessDeadline::new(0.08, browser.budget_pauses());
    assert_eq!(
        browser.scroll(&before, None).await.err().unwrap().kind,
        Kind::PipeTimeout
    );
    assert_eq!(driver.count_script(&scroll), 1);
    assert!(!outer.expired(browser.budget_pauses()));
    tokio::time::sleep(Duration::from_millis(85)).await;
    assert!(outer.expired(browser.budget_pauses()));
    browser.close().await.unwrap();
}

#[tokio::test]
async fn request_pacing_longer_than_short_ownership_budget_still_requires_fresh_exact_entry() {
    let mut path = "/fixture_profile/";
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            return Some(Reply::json(status(path)));
        }
        if script == scripts::profile_ownership_health(PROFILE).unwrap() {
            return Some(Reply::text("ready"));
        }
        if script == scripts::grid(PROFILE).unwrap() {
            let mut value = grid(0.0);
            value["links"] = json!(["https://www.instagram.com/p/Target/"]);
            value["observations"] = json!([{"url":"https://www.instagram.com/p/Target/","owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}]);
            value["postObservationCount"] = json!(1);
            return Some(Reply::json(value));
        }
        if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
            return Some(Reply::text("found"));
        }
        if script == scripts::verified_anchor(PROFILE, "Target").unwrap() {
            path = "/p/Target/";
            return Some(Reply::text("clicked"));
        }
        None
    });
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_millis(600));
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser
            .short_profile_ownership_check_with_budget("Target", true, Duration::from_millis(500))
            .await
            .unwrap(),
        ShortProfileCheck::Entered
    );
    assert_eq!(browser.proven_shortcode(), Some("Target"));
    assert!(browser.pacing_elapsed() >= Duration::from_millis(1200));
    assert_eq!(driver.count_op("navigate"), 1);
    assert_eq!(
        driver.count_script(&scripts::verified_anchor(PROFILE, "Target").unwrap()),
        1
    );
    browser.close().await.unwrap();
}

#[tokio::test]
async fn request_pacing_never_replays_unknown_worklist_navigation() {
    let driver = Driver::new(|request| {
        if request["op"] == "navigate" {
            return Some(Reply::timeout());
        }
        if request["args"]["script"] == *scripts::STATUS {
            return Some(Reply::json(status("/p/Target/")));
        }
        None
    });
    let mut configured = settings();
    configured.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_millis(20));
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser
            .navigate_worklist_canonical("https://www.instagram.com/p/Target/")
            .await
            .unwrap_err()
            .kind,
        Kind::PipeTimeout
    );
    assert_eq!(driver.count_op("navigate"), 1);
    assert_eq!(driver.count_op("reload"), 0);
    assert_eq!(driver.count_op("replace"), 0);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn cancellation_still_closes_the_owned_session_once() {
    let driver = Driver::new(|_| None);
    let cancellation = Cancellation::default();
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation.clone())
        .await
        .unwrap();
    cancellation.cancel();
    assert_eq!(
        browser.evaluate("1").await.err().unwrap().kind,
        Kind::Stopped
    );
    browser.close().await.unwrap();
    browser.close().await.unwrap();
    assert_eq!(driver.count_op("close"), 1);
    assert_eq!(driver.count_op("evaluate"), 0);
}
