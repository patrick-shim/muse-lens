//! Photos of a post: preparing, waiting and moving on.
use super::*;

#[tokio::test]
async fn media_preparation_is_once_and_requires_fresh_observation_after_any_acknowledgement() {
    let cases = [
        ("revealed", Some("prepared"), true, None),
        ("carousel_revealed", Some("revealed"), true, None),
        ("photo_revealed", Some("photo_revealed"), true, None),
        (
            "photo_unready",
            Some("photo_revealed"),
            false,
            Some(Kind::Media),
        ),
        (
            "photo_stale",
            Some("photo_revealed"),
            false,
            Some(Kind::Media),
        ),
        (
            "photo_expired",
            Some("photo_revealed"),
            false,
            Some(Kind::Media),
        ),
        ("photo_unknown_revealed", None, true, None),
        ("photo_unknown_unready", None, false, Some(Kind::Media)),
        (
            "carousel_missing",
            Some("missing"),
            false,
            Some(Kind::Media),
        ),
        ("carousel_unknown", None, true, None),
        ("carousel_stale", Some("revealed"), false, Some(Kind::Media)),
        ("unready", Some("prepared"), false, Some(Kind::Media)),
        ("missing", Some("missing"), false, Some(Kind::Media)),
        ("ambiguous", Some("ambiguous"), false, Some(Kind::Media)),
        ("covered", Some("not_visible"), false, Some(Kind::Media)),
        ("unknown_revealed", None, true, None),
        ("unknown_unready", None, false, Some(Kind::Media)),
        (
            "foreign_page",
            Some("wrong_page"),
            false,
            Some(Kind::Validation),
        ),
        (
            "foreign_owner",
            Some("wrong_owner"),
            false,
            Some(Kind::Validation),
        ),
        (
            "invalid",
            Some("PRIVATE_UNTRUSTED_REPLY"),
            false,
            Some(Kind::Protocol),
        ),
        ("stale_sample", Some("prepared"), false, Some(Kind::Media)),
        ("expired", Some("prepared"), false, Some(Kind::Media)),
    ];
    for (case, acknowledgement, reveal, failure) in cases {
        let expired = matches!(case, "expired" | "photo_expired");
        let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
        let preparation = scripts::prepare_media(PROFILE, "PrivateCode").unwrap();
        let expected_preparation = preparation.clone();
        let expected_observation = observation.clone();
        let mut prepared = false;
        let mut reads = 0;
        let mut subsequent_reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status("/p/PrivateCode/")));
            }
            if script == expected_preparation {
                prepared = true;
                return Some(acknowledgement.map_or_else(Reply::timeout, Reply::text));
            }
            if script == expected_observation {
                reads += 1;
                if prepared {
                    subsequent_reads += 1;
                }
                // One valid observation before activation and only one
                // afterward cannot satisfy two fresh post-activation reads.
                let media_visible =
                    if matches!(case, "stale_sample" | "carousel_stale" | "photo_stale") {
                        reads == 1 || (prepared && subsequent_reads == 1)
                    } else {
                        prepared && reveal && subsequent_reads >= 3
                    };
                return Some(Reply::json(
                    if media_visible && case.starts_with("carousel_") {
                        let mut current = media();
                        current["next"] = json!(true);
                        current["nextCount"] = json!(1);
                        current
                    } else if media_visible && case.starts_with("photo_") {
                        media()
                    } else if media_visible {
                        json!({"kind":"video","signature":json!({"v":2,"kind":"video","strong":["/PRIVATE_VIDEO"],"fallback":[]}).to_string(),
                        "owners":[PROFILE],"next":false,"nextCount":0})
                    } else {
                        json!({"kind":"loading","reason":if case.starts_with("carousel_") {
                        "carousel_control_not_visible"
                    } else { "native_media_unavailable" }})
                    },
                ));
            }
            None
        });
        let mut configured = settings();
        // Allow five serialized evaluation roundtrips independently of host CPU
        // scheduling; fresh-read acceptance and the explicit expired case stay exact.
        configured.media = if expired { 0.0 } else { 0.25 };
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = browser.media("PrivateCode", None).await;
        if let Some(kind) = failure {
            let error = result
                .err()
                .unwrap_or_else(|| panic!("{case}: expected {kind:?}"));
            assert_eq!(error.kind, kind, "{case}");
            assert!(
                error
                    .diagnostic()
                    .starts_with("Local operation media_observation failed.")
            );
            assert!(!error.diagnostic().contains("PRIVATE"));
        } else {
            let item = result.unwrap_or_else(|error| {
                panic!(
                    "{case}: expected fresh stable media; got {:?}; observations={}; status_reads={}; preparation_dispatches={}",
                    error.kind,
                    driver.count_script(&observation),
                    driver.count_script(&scripts::STATUS),
                    driver.count_script(&preparation),
                )
            });
            if case.starts_with("carousel_") {
                assert_eq!(item.kind, "photo");
                assert!(item.next && item.url.is_some());
            } else if case.starts_with("photo_") {
                assert_eq!(item.kind, "photo");
                assert!(!item.next && item.url.is_some());
            } else {
                assert_eq!(item.kind, "video");
                assert!(!item.next && item.url.is_none());
            }
            assert_eq!(driver.count_script(&observation), 5);
            assert_eq!(driver.count_script(&scripts::STATUS), 5);
        }
        assert_eq!(
            driver.count_script(&preparation),
            usize::from(!expired),
            "{case}"
        );
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert!(
            driver
                .messages()
                .iter()
                .all(|message| !message.contains("PRIVATE") && !message.contains("PrivateCode"))
        );
        assert_eq!(
            driver
                .messages()
                .iter()
                .filter(|message| message.as_str()
                    == "Activated the visible post video Play control; waiting for verified media.")
                .count(),
            usize::from(acknowledgement == Some("prepared") && !expired)
        );
        assert_eq!(driver.messages().iter().filter(|message| message.as_str() ==
            "Revealed the owned carousel Next control; verifying the current slide before advancing.").count(),
            usize::from(acknowledgement == Some("revealed") && !expired));
        assert_eq!(driver.messages().iter().filter(|message| message.as_str() ==
            "Revealed the current post photo vertically; waiting for fresh verified media.").count(),
            usize::from(acknowledgement == Some("photo_revealed") && !expired));
        let expected_diagnostic = match acknowledgement {
            Some("missing") => Some(PreparationDiagnostic::Missing),
            Some("ambiguous") => Some(PreparationDiagnostic::Ambiguous),
            Some("not_visible") => Some(PreparationDiagnostic::NotVisible),
            None => Some(PreparationDiagnostic::UnknownAcknowledgement),
            _ => None,
        }
        .filter(|_| !expired);
        let messages = driver.messages();
        let diagnostics: Vec<_> = messages
            .iter()
            .filter(|message| message.starts_with("Browser preparation outcome:"))
            .collect();
        assert_eq!(
            diagnostics.len(),
            usize::from(expected_diagnostic.is_some()),
            "{case}"
        );
        if let Some(expected) = expected_diagnostic {
            assert_eq!(diagnostics[0].as_str(), expected.message(), "{case}");
        }
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn media_timeouts_distinguish_unchanged_slides_and_closed_loading_reasons() {
    for mode in 0..3 {
        let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status("/p/PrivateCode/")))
            } else if script == observation {
                Some(Reply::json(match mode {
                    0 => media(),
                    1 => json!({"kind":"loading","reason":"missing_post_owner"}),
                    _ => json!({"kind":"loading","reason":"PRIVATE_UNTRUSTED_VALUE"}),
                }))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let previous = media()["signature"].as_str().unwrap().to_owned();
        assert_eq!(
            browser
                .media(
                    "PrivateCode",
                    if mode == 0 { Some(&previous) } else { None }
                )
                .await
                .err()
                .unwrap()
                .kind,
            Kind::Media
        );
        browser.close().await.unwrap();
        let expected = match mode {
            0 => "Browser failure: media_readiness; reason=unchanged_slide; expects_change=true.",
            1 => {
                "Browser failure: media_readiness; reason=missing_post_owner; expects_change=false."
            }
            _ => {
                "Browser failure: media_readiness; reason=unclassified_loading; expects_change=false."
            }
        };
        assert!(driver.messages().contains(&expected.to_owned()));
        assert!(
            driver
                .messages()
                .iter()
                .all(|message| !message.contains("PrivateCode")
                    && !message.contains("PRIVATE_UNTRUSTED_VALUE")
                    && !message.contains("fixture-original"))
        );
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(
            driver.count_script(&scripts::prepare_media(PROFILE, "PrivateCode").unwrap()),
            0
        );
    }
}

#[tokio::test]
async fn media_terminal_diagnostic_uses_only_last_closed_observation() {
    for mode in ["replace", "clear", "malformed", "unknown_stage"] {
        let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
        let preparation = scripts::prepare_media(PROFILE, "PrivateCode").unwrap();
        let observed_script = observation.clone();
        let preparation_script = preparation.clone();
        let mut polls = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                Some(Reply::json(status("/p/PrivateCode/")))
            } else if script == preparation_script {
                Some(Reply::text("missing"))
            } else if script == observed_script {
                polls += 1;
                let diagnostic = if polls == 1 {
                    Some(json!({"stage":"blocking_surface","reason":"login_required",
                        "scrollY":999,"viewportHeight":720,
                        "private":"PRIVATE_FIRST https://signed.example/?secret"}))
                } else {
                    match mode {
                        "replace" => {
                            Some(json!({"stage":"active_scope","reason":"split_owner_row",
                            "scope":"split_media_pane","mediaCount":0,"scrollY":414,"viewportHeight":227,
                            "private":"PRIVATE_LAST https://signed.example/?secret"}))
                        }
                        "clear" => None,
                        "malformed" => Some(json!({"stage":"media_cardinality",
                            "reason":"PRIVATE_REASON https://signed.example/?secret",
                            "scope":"PRIVATE_OWNER","mediaCount":1.5,"scrollY":"414",
                            "viewportHeight":1000000001u64,"url":"https://signed.example/?secret"})),
                        _ => Some(json!({"stage":"PRIVATE_STAGE","reason":"split_owner_row",
                            "scrollY":414,"viewportHeight":227})),
                    }
                };
                let mut value = json!({"kind":"loading","reason":"native_media_unavailable"});
                if let Some(diagnostic) = diagnostic {
                    value["diagnostic"] = diagnostic;
                }
                Some(Reply::json(value))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let error = browser.media("PrivateCode", None).await.err().unwrap();
        assert_eq!(error.kind, Kind::Media, "{mode}");
        assert_eq!(
            workflow::recoverable(&error),
            Some(("carousel", "carousel_incomplete")),
            "{mode}"
        );
        let failure = error.diagnostic();
        assert!(failure.starts_with("Local operation media_observation failed."));
        browser.close().await.unwrap();
        let messages = driver.messages();
        let terminal: Vec<_> = messages
            .iter()
            .filter(|message| message.starts_with("Browser failure: media_readiness;"))
            .collect();
        assert_eq!(terminal.len(), 1, "{mode}");
        let message = terminal[0];
        let legacy = "Browser failure: media_readiness; reason=native_media_unavailable; expects_change=false.";
        assert!(message.starts_with(legacy), "{mode}");
        assert!(message.len() <= 512, "{mode}");
        match mode {
            "replace" => assert_eq!(
                message.as_str(),
                format!(
                    "{legacy} diagnostic_stage=active_scope; diagnostic_reason=split_owner_row; scope=split_media_pane; media_count=0; scroll_y=414; viewport_height=227; preparation_attempted=true; profile_proven=false; association_present=false."
                )
            ),
            "malformed" => assert_eq!(
                message.as_str(),
                format!(
                    "{legacy} diagnostic_stage=media_cardinality; diagnostic_reason=unclassified; preparation_attempted=true; profile_proven=false; association_present=false."
                )
            ),
            _ => assert_eq!(message.as_str(), legacy, "{mode}"),
        }
        for message in messages.iter().chain(std::iter::once(&failure)) {
            assert!(
                ![
                    "PRIVATE",
                    "PrivateCode",
                    "signed.example",
                    "login_required",
                    "999"
                ]
                .iter()
                .any(|private| message.contains(private)),
                "{mode}"
            );
        }
        let observed_polls = driver.count_script(&observation);
        assert!(observed_polls >= 2, "{mode}");
        assert_eq!(
            driver.count_script(&scripts::STATUS),
            observed_polls,
            "{mode}"
        );
        assert_eq!(driver.count_script(&preparation), 1, "{mode}");
        assert_eq!(
            driver.count_op("evaluate"),
            observed_polls * 2 + 1,
            "{mode}"
        );
        assert_eq!(driver.count_op("navigate"), 0, "{mode}");
        assert_eq!(driver.count_op("reload"), 0, "{mode}");
        assert_eq!(driver.count_op("replace"), 0, "{mode}");
    }
}
