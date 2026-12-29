//! Opening the next post of the list.
use super::*;

#[tokio::test]
async fn worklist_retained_response_allows_only_one_fresh_guarded_entry() {
    for fresh in [
        "healthy",
        "rate_limit_response",
        "rate_limit_notice",
        "login",
        "challenge",
        "invalid",
        "wrong_route",
    ] {
        let later_limit = Arc::new(AtomicBool::new(false));
        let later = later_limit.clone();
        let mut navigated = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                navigated = true;
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                let mut value = status(if !navigated {
                    "/p/Retained/"
                } else if fresh == "wrong_route" {
                    "/p/Other/"
                } else {
                    "/p/Target/"
                });
                if !navigated || later.load(Ordering::Relaxed) {
                    value["state"] = json!("rate_limited");
                    value["reason"] = json!("rate_limit_response");
                } else {
                    match fresh {
                        "rate_limit_response" | "rate_limit_notice" => {
                            value["state"] = json!("rate_limited");
                            value["reason"] = json!(fresh);
                        }
                        "login" | "challenge" => value["state"] = json!(fresh),
                        "invalid" => {
                            value.as_object_mut().unwrap().remove("hasMain");
                        }
                        _ => {}
                    }
                }
                return Some(Reply::json(value));
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                assert!(
                    navigated,
                    "retained pre-entry state grants no media authority"
                );
                assert_eq!(fresh, "healthy");
                return Some(Reply::json(owned_worklist_media(PROFILE)));
            }
            None
        });
        let configured = settings();
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        if fresh == "healthy" {
            assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
            assert_eq!(browser.proven_shortcode(), Some("Target"));
            assert_eq!(browser.profile_link_shortcode(), None);
            assert!(browser.post_association("Target").is_none());
            let requests = driver.requests.lock().unwrap().clone();
            let navigation = requests.iter().position(|r| r["op"] == "navigate").unwrap();
            let media = requests
                .iter()
                .position(|r| {
                    r["args"]["script"] == scripts::worklist_media(PROFILE, "Target").unwrap()
                })
                .unwrap();
            assert!(navigation < media);
            // The allowance belongs only to the retained pre-entry page.
            // A later response cannot grant another navigation or owner proof.
            later_limit.store(true, Ordering::Relaxed);
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Next", PROFILE))
                .await
                .unwrap_err();
            assert_eq!(error.kind, Kind::RateLimited);
            assert_eq!(
                error.rate_limit_source(),
                Some(RateLimitSource::BrowserResponse)
            );
            assert!(browser.provenance.is_none());
        } else {
            let error = result.unwrap_err();
            assert_eq!(
                error.kind,
                match fresh {
                    "rate_limit_response" | "rate_limit_notice" => Kind::RateLimited,
                    "login" => Kind::Login,
                    "challenge" => Kind::Restriction,
                    "invalid" => Kind::Protocol,
                    _ => Kind::Navigation,
                },
                "{fresh}"
            );
            if fresh.starts_with("rate_limit_") {
                assert_eq!(
                    error.rate_limit_source(),
                    Some(if fresh == "rate_limit_response" {
                        RateLimitSource::BrowserResponse
                    } else {
                        RateLimitSource::PageNotice
                    })
                );
            }
            assert!(browser.provenance.is_none(), "{fresh}");
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0,
                "{fresh}"
            );
        }
        assert_eq!(driver.count_op("navigate"), 1, "{fresh}");
        assert_eq!(driver.count_op("reload"), 0, "{fresh}");
        assert_eq!(driver.count_op("replace"), 0, "{fresh}");
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_retained_entry_keeps_notice_session_protocol_and_cancel_refusals() {
    for case in [
        "notice",
        "unattributed",
        "loading_response",
        "invalid_route",
        "invalid_fields",
        "foreign_origin",
        "empty_origin",
        "login",
        "challenge",
        "cancelled",
    ] {
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let driver = Driver::new(move |request| {
            if request["args"]["script"] != *scripts::STATUS {
                return None;
            }
            let mut value = status("/p/Retained/");
            value["state"] = json!("rate_limited");
            value["reason"] = json!("rate_limit_response");
            match case {
                "notice" => value["reason"] = json!("rate_limit_notice"),
                "unattributed" => value["reason"] = json!("unrecognized"),
                "loading_response" => value["ready"] = json!("loading"),
                "invalid_route" => value["path"] = json!("/not/a/canonical/post/path/"),
                "invalid_fields" => {
                    value.as_object_mut().unwrap().remove("hasMain");
                }
                "foreign_origin" => value["origin"] = json!("https://foreign.invalid"),
                "empty_origin" => value["origin"] = json!(""),
                "login" | "challenge" => value["state"] = json!(case),
                "cancelled" => trigger.cancel(),
                _ => unreachable!(),
            }
            Some(Reply::json(value))
        });
        let configured = settings();
        let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
            .await
            .unwrap();
        let error = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await
            .unwrap_err();
        assert_eq!(
            error.kind,
            match case {
                "invalid_fields" | "foreign_origin" => Kind::Protocol,
                "login" => Kind::Login,
                "challenge" => Kind::Restriction,
                "cancelled" => Kind::Stopped,
                _ => Kind::RateLimited,
            },
            "{case}"
        );
        assert_eq!(driver.count_op("navigate"), 0, "{case}");
        assert_eq!(driver.count_op("reload"), 0, "{case}");
        assert_eq!(driver.count_op("replace"), 0, "{case}");
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            0
        );
        assert!(browser.provenance.is_none());
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_retained_permission_ends_after_prior_browser_operations() {
    for operation in ["navigate", "replace", "evaluate", "status"] {
        let driver = Driver::new(move |request| {
            if request["args"]["script"] == *scripts::STATUS {
                let mut value = status("/fixture_profile/");
                value["state"] = json!("rate_limited");
                value["reason"] = json!("rate_limit_response");
                return Some(Reply::json(value));
            }
            if request["args"]["script"] == "fixture_read" {
                return Some(Reply::text("observed"));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        match operation {
            "navigate" => {
                assert_eq!(
                    browser.navigate(PROFILE_URL).await.unwrap_err().kind,
                    Kind::RateLimited
                );
            }
            "replace" => browser.replace().await.unwrap(),
            "evaluate" => {
                assert_eq!(browser.evaluate("fixture_read").await.unwrap(), "observed")
            }
            "status" => assert_eq!(browser.status().await.unwrap_err().kind, Kind::RateLimited),
            _ => unreachable!(),
        }
        let navigations = driver.count_op("navigate");
        let replacements = driver.count_op("replace");
        let error = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::RateLimited, "{operation}");
        assert_eq!(driver.count_op("navigate"), navigations, "{operation}");
        assert_eq!(driver.count_op("replace"), replacements, "{operation}");
        assert_eq!(driver.count_op("reload"), 0);
        assert!(browser.provenance.is_none());
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_retained_permission_is_consumed_before_invalid_status_or_navigation_ack() {
    for refusal in ["invalid_status", "navigation_failed", "command_timeout"] {
        let mut status_reads = 0;
        let mut navigated = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                navigated = true;
                return Some(Reply {
                    value: Err(refusal),
                    delay: Duration::ZERO,
                });
            }
            if request["args"]["script"] == *scripts::STATUS {
                status_reads += 1;
                let mut value = status("/p/Retained/");
                if refusal == "invalid_status" && status_reads == 1 {
                    value.as_object_mut().unwrap().remove("hasMain");
                } else if navigated && (2..=3).contains(&status_reads) {
                    // Even a healthy read cannot repair a refused/unknown ACK.
                    value = status("/p/Target/");
                } else {
                    value["state"] = json!("rate_limited");
                    value["reason"] = json!("rate_limit_response");
                }
                return Some(Reply::json(value));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        for attempt in 0..2 {
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err();
            assert_eq!(
                error.kind,
                if attempt == 1 {
                    Kind::RateLimited
                } else {
                    match refusal {
                        "invalid_status" => Kind::Protocol,
                        "command_timeout" => Kind::PipeTimeout,
                        _ => Kind::Navigation,
                    }
                },
                "{refusal}/{attempt}"
            );
            assert!(browser.provenance.is_none());
        }
        assert_eq!(
            driver.count_op("navigate"),
            usize::from(refusal != "invalid_status")
        );
        assert_eq!(driver.count_op("replace"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn worklist_replacement_loads_same_member_before_reading_fresh_view() {
    for failed_phase in [0, 1] {
        let mut stage = 0;
        let mut replaced = false;
        let mut loaded = true;
        let driver = Driver::new(move |request| {
            if request["op"] == "replace" {
                replaced = true;
                loaded = false;
                stage = 0;
                return Some(Reply::text("replaced"));
            }
            if request["op"] == "navigate" {
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                loaded = true;
                stage = 1;
                return Some(Reply::text("started"));
            }
            if request["op"] == "evaluate" && !loaded {
                // A new WebContentsView has no loaded document in which this
                // evaluation can complete. It becomes readable after load.
                return Some(Reply::timeout());
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(if !replaced && stage == failed_phase {
                    Reply::timeout()
                } else {
                    Reply::json(status(if stage == 0 {
                        "/fixture_profile/"
                    } else {
                        "/p/Target/"
                    }))
                });
            }
            if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                assert!(replaced && loaded && stage == 1);
                return Some(Reply::json(owned_worklist_media(PROFILE)));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let result = browser
            .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
            .await;
        let requests = driver.requests.lock().unwrap().clone();
        let replacement = requests
            .iter()
            .position(|request| request["op"] == "replace")
            .unwrap();
        assert_eq!(
            requests[replacement + 1]["op"],
            "navigate",
            "failed phase {failed_phase}: first load must precede evaluation"
        );
        assert_eq!(
            requests[replacement + 1]["args"]["url"],
            "https://www.instagram.com/p/Target/"
        );
        assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
        assert_eq!(driver.count_op("replace"), 1);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(browser.proven_shortcode(), Some("Target"));
        assert_eq!(browser.profile_link_shortcode(), None);
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        browser.close().await.unwrap();
    }
}
