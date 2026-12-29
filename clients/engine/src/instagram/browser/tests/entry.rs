//! From the grid into a post, with one click.
use super::*;

#[tokio::test]
async fn captured_association_is_bound_to_one_click_and_only_canonical_restart_preserves_it() {
    const CODE: &str = "SharedFixture";
    let captured = json!({"kind":"association","association":{"v":1,
        "profile":PROFILE,"shortcode":CODE,"original_author":"original_author",
        "published_at_utc":"2026-10-01T01:00:00.000Z"}});
    let association =
        parse_post_association(&captured.to_string(), PROFILE, CODE, "2026-10-01T01:00:00Z")
            .unwrap()
            .unwrap();
    let publication = scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap();
    let corroborated_publication =
        scripts::publication_with_association(PROFILE, CODE, true, Some(&association)).unwrap();
    let media = scripts::media_with_association(PROFILE, CODE, true, Some(&association)).unwrap();
    let preparation =
        scripts::prepare_media_with_association(PROFILE, CODE, true, Some(&association)).unwrap();
    let signature =
        json!({"v":2,"kind":"video","strong":["/fixture-video"],"fallback":[]}).to_string();
    let next = scripts::next_with_association(PROFILE, CODE, &signature, true, Some(&association))
        .unwrap();
    let capture_script = scripts::association(PROFILE, CODE).unwrap();
    for invalidation in [
        "reload",
        "navigate",
        "replace",
        "close",
        "new_visit",
        "unknown_reload",
        "route_change",
    ] {
        let expected_publication = publication.clone();
        let expected_corroboration = corroborated_publication.clone();
        let expected_media = media.clone();
        let expected_preparation = preparation.clone();
        let expected_next = next.clone();
        let expected_capture = capture_script.clone();
        let capture = captured.clone();
        let video_signature = signature.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, CODE, false).unwrap();
        let click = scripts::anchor(PROFILE, CODE, true).unwrap();
        let history = scripts::history(PROFILE, CODE).unwrap();
        let mut on_post = false;
        let mut reloaded = false;
        let mut prepared = false;
        let mut reloads = 0;
        let changed_route = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let native_changed_route = changed_route.clone();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                reloads += 1;
                assert_eq!(
                    request["args"]["url"],
                    format!("https://www.instagram.com/p/{CODE}/")
                );
                reloaded = true;
                return Some(if invalidation == "unknown_reload" && reloads == 2 {
                    Reply::timeout()
                } else {
                    Reply::text("reload_scheduled")
                });
            }
            if request["op"] == "navigate" {
                on_post = false;
                return Some(Reply::text("started"));
            }
            if script == *scripts::STATUS {
                Some(Reply::json(status(
                    if native_changed_route.load(std::sync::atomic::Ordering::SeqCst) {
                        "/p/AnotherPost/"
                    } else if on_post {
                        "/p/SharedFixture/"
                    } else {
                        "/fixture_profile/"
                    },
                )))
            } else if script == grid_script {
                let mut observed = grid(0.0);
                observed["links"] = json!([format!("https://www.instagram.com/p/{CODE}/")]);
                observed["observations"] = json!([{"url":format!("https://www.instagram.com/p/{CODE}/"),"owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned"}]);
                observed["postObservationCount"] = json!(1);
                Some(Reply::json(observed))
            } else if script == anchor {
                Some(Reply::text("found"))
            } else if script == click {
                on_post = true;
                Some(Reply::text("clicked"))
            } else if script == history {
                on_post = false;
                Some(Reply::text("back_started"))
            } else if script == expected_publication || script == expected_corroboration {
                Some(Reply::json(
                    json!({"kind":"publication","owners":[PROFILE],"candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]}),
                ))
            } else if script == expected_capture {
                assert!(
                    !reloaded,
                    "Only the fresh profile-click view can establish association"
                );
                Some(Reply::json(capture.clone()))
            } else if script == expected_media {
                assert!(reloaded);
                Some(Reply::json(if prepared {
                    json!({"kind":"video","signature":video_signature,"owners":[PROFILE],"next":false,"nextCount":0})
                } else {
                    json!({"kind":"loading","reason":"native_media_unavailable"})
                }))
            } else if script == expected_preparation {
                prepared = true;
                Some(Reply::text("prepared"))
            } else if script == expected_next {
                Some(Reply::text("missing"))
            } else {
                None
            }
        });
        let mut configured = settings();
        // Preparing the media takes several exchanges on a busy test machine.
        configured.media = 0.5;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.open_post(CODE).await.unwrap();
        assert!(
            browser.post_association(CODE).is_none(),
            "Bare entry provenance is not a foreign-owner capability"
        );
        browser.publication(CODE).await.unwrap();
        assert!(browser.post_association(CODE).is_some());
        assert!(browser.post_association("OtherPost").is_none());
        browser.generation += 1;
        assert!(browser.post_association(CODE).is_none());
        browser.generation -= 1;
        browser.settings.profile = "other_profile".to_owned();
        assert!(browser.post_association(CODE).is_none());
        browser.settings.profile = PROFILE.to_owned();
        browser.restart_post_from_first(CODE).await.unwrap();
        assert!(browser.post_association(CODE).is_some());
        browser.publication(CODE).await.unwrap();
        assert_eq!(browser.media(CODE, None).await.unwrap().kind, "video");
        assert_eq!(browser.next(CODE, &signature).await.unwrap(), "missing");
        assert_eq!(driver.count_script(&capture_script), 1);
        assert_eq!(driver.count_script(&corroborated_publication), 1);
        assert_eq!(
            driver.count_script(&media),
            3,
            "Preparation acknowledgement requires two fresh reads"
        );
        assert_eq!(driver.count_script(&preparation), 1);
        assert_eq!(driver.count_script(&next), 1);
        match invalidation {
            "reload" => browser
                .reload(&format!("https://www.instagram.com/p/{CODE}/"))
                .await
                .unwrap(),
            "navigate" => browser.navigate(PROFILE_URL).await.unwrap(),
            "replace" => browser.replace().await.unwrap(),
            "close" => browser.close().await.unwrap(),
            "new_visit" => browser.open_post(CODE).await.unwrap(),
            "unknown_reload" => assert_eq!(
                browser
                    .restart_post_from_first(CODE)
                    .await
                    .unwrap_err()
                    .kind,
                Kind::PipeTimeout
            ),
            "route_change" => {
                changed_route.store(true, std::sync::atomic::Ordering::SeqCst);
                browser.status().await.unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            browser.post_association(CODE).is_none(),
            "An association cannot survive an ordinary visit/invalidation or unknown reload"
        );
        if invalidation == "new_visit" {
            assert_eq!(browser.proven_shortcode(), Some(CODE));
        }
        assert_eq!(driver.count_script(&capture_script), 1);
        browser.close().await.unwrap();
    }
}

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
