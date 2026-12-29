//! Whether a post belongs to the profile, and what is told when that is not proven.
use super::*;

#[test]
fn browser_rate_limit_distinguishes_response_notice_and_unattributed_page() {
    let mut value = status("/p/Example/");
    value["state"] = json!("rate_limited");
    for (reason, expected) in [
        (
            "rate_limit_response",
            Some(RateLimitSource::BrowserResponse),
        ),
        ("rate_limit_notice", Some(RateLimitSource::PageNotice)),
        ("unrecognized", None),
    ] {
        value["reason"] = json!(reason);
        validate_status(&value).unwrap();
        let error = browser_rate_limit(&value);
        assert_eq!(error.kind, Kind::RateLimited);
        assert_eq!(error.rate_limit_source(), expected);
    }
    value["origin"] = json!("");
    value["reason"] = json!("rate_limit_response");
    validate_status(&value).unwrap();
    assert_eq!(browser_rate_limit(&value).rate_limit_source(), None);
}

#[test]
fn finite_scope_primary_grid_keeps_candidates_out_of_verified_links() {
    let mut value = grid(0.0);
    value["links"] = json!(["https://www.instagram.com/p/Verified/"]);
    value["observations"] = json!([{"url":"https://www.instagram.com/p/Verified/","pin_state":"unpinned","owner":PROFILE,"ownership":"exact_profile_grid","position":2}]);
    value["postObservationCount"] = json!(1);
    value["unresolvedMembers"] = json!([{"shortcode":"Candidate","position":1,"pin_state":"pinned","reason":"grid_membership_unresolved"}]);
    let parsed = validate_grid(&value, PROFILE).unwrap();
    assert_eq!(parsed.observations[0].shortcode, "Verified");
    assert_eq!(parsed.unresolved_members[0].shortcode, "Candidate");
    assert_eq!(parsed.unresolved_members[0].pin_state, "pinned");
    assert_eq!(
        parsed.unresolved_members[0].membership_state,
        MembershipState::Unresolved
    );
    for mutation in [
        "duplicate_position",
        "duplicate_identity",
        "reason",
        "pin",
        "coverage",
        "gap",
    ] {
        let mut invalid = value.clone();
        match mutation {
            "duplicate_position" => invalid["unresolvedMembers"][0]["position"] = json!(2),
            "duplicate_identity" => {
                invalid["unresolvedMembers"][0]["shortcode"] = json!("Verified")
            }
            "reason" => invalid["unresolvedMembers"][0]["reason"] = json!("admitted"),
            "pin" => invalid["unresolvedMembers"][0]["pin_state"] = json!("other"),
            "coverage" => {
                invalid
                    .as_object_mut()
                    .unwrap()
                    .remove("coverageIncomplete");
            }
            _ => invalid["unresolvedMembers"][0]["position"] = json!(3),
        }
        assert!(validate_grid(&invalid, PROFILE).is_err(), "{mutation}");
    }
}

#[test]
fn finite_scope_membership_details_are_closed_and_bounded() {
    let details = json!({"geometry_mask":4,"anchor_width":24000,"anchor_height":32000,
        "image_left_delta":-5,"image_top_delta":0,"image_right_delta":0,"image_bottom_delta":0,
        "cell_left_delta":0,"cell_top_delta":0,"cell_right_delta":0,"cell_bottom_delta":0,"detail_capped":0});
    let mut row = json!([
        "Candidate",
        "tile_geometry",
        null,
        null,
        null,
        0,
        2,
        null,
        null,
        details
    ]);
    let (_, facts) = membership_candidate(&row).unwrap();
    assert_eq!(facts["image_left_delta"], -5);
    assert_eq!(facts["failing_slot"], 2);
    row[9]["raw_html"] = json!("must_not_escape");
    assert!(membership_candidate(&row).is_none());
    row[9].as_object_mut().unwrap().remove("raw_html");
    row[9]["image_left_delta"] = json!(-1_000_000_001i64);
    assert!(membership_candidate(&row).is_none());
    assert!(
        membership_candidate(&json!([
            "Candidate",
            "wrapper_path",
            1,
            2,
            "empty_div",
            null,
            null,
            null,
            null
        ]))
        .is_some()
    );
}

#[tokio::test]
async fn membership_ignore_probes_keep_session_readiness_and_unknown_ack_failures_retryable() {
    for (reply, expected) in [
        ("membership_unverified", Ok(Some("membership_unverified"))),
        ("membership_unavailable", Ok(Some("membership_unavailable"))),
        ("login", Err(Kind::Login)),
        ("challenge", Err(Kind::Restriction)),
        ("restricted", Err(Kind::Restriction)),
        ("unavailable", Ok(None)),
        ("ownership_document_unavailable", Ok(None)),
        ("wrong_page", Ok(None)),
        ("membership_refusal_authentication", Ok(None)),
        ("membership_refusal_missing", Ok(None)),
        ("membership_refusal_missing_main", Ok(None)),
        ("membership_refusal_missing_metadata", Ok(None)),
        ("membership_refusal_missing_exact_marker", Ok(None)),
        ("membership_refusal_generic_error_surface", Ok(None)),
        ("membership_refusal_ambiguous", Ok(None)),
        ("membership_refusal_busy", Ok(None)),
        ("membership_refusal_not_visible", Ok(None)),
        ("membership_refusal_scope_mismatch", Ok(None)),
        ("membership_refusal_context_changed", Ok(None)),
        ("membership_refusal_unknown", Err(Kind::Protocol)),
        ("rate_limited", Err(Kind::RateLimited)),
    ] {
        let mut path = PROFILE_URL
            .trim_start_matches("https://www.instagram.com")
            .to_owned();
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                path = "/p/Target/".into();
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                let mut observed = status(&path);
                if reply == "rate_limited" && path == "/p/Target/" {
                    observed["state"] = json!("rate_limited");
                    observed["reason"] = json!("rate_limit_notice");
                }
                return Some(Reply::json(observed));
            }
            if script == scripts::membership_check(PROFILE, "Target").unwrap() {
                assert_eq!(
                    request["args"]["ownership_document"],
                    json!({"url":"https://www.instagram.com/p/Target/","profile":PROFILE,"entry":"membership_check"})
                );
                return Some(Reply::text(reply));
            }
            None
        });
        let mut configured = settings();
        configured.navigation = 0.015;
        configured.poll = 0.001;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let observed = browser.check_unresolved_membership("Target").await;
        match expected {
            Ok(reason) => assert_eq!(observed.unwrap(), reason),
            Err(kind) => assert_eq!(observed.unwrap_err().kind, kind),
        }
        assert_eq!(browser.proven_shortcode(), None);
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
    let driver = Driver::new(move |request| {
        if request["op"] == "navigate" {
            return Some(Reply::timeout());
        }
        if request["args"]["script"] == *scripts::STATUS {
            return Some(Reply::json(status("/p/Target/")));
        }
        None
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser
            .check_unresolved_membership("Target")
            .await
            .unwrap_err()
            .kind,
        Kind::PipeTimeout
    );
    assert_eq!(driver.count_op("navigate"), 1);
    assert_eq!(
        driver.count_script(&scripts::membership_check(PROFILE, "Target").unwrap()),
        0
    );
    browser.close().await.unwrap();
}

#[test]
fn membership_refusal_diagnostics_are_closed_and_keep_only_the_first_poll_reason() {
    let contract: Value = serde_json::from_str(crate::base::host_files::TRACE_CONTRACT).unwrap();
    let allowed = contract["facts"]["enums"]["reason"].as_array().unwrap();
    for (reply, reason) in [
        ("membership_refusal_authentication", "authentication"),
        ("membership_refusal_missing", "missing"),
        ("membership_refusal_missing_main", "membership_main_missing"),
        (
            "membership_refusal_missing_metadata",
            "membership_metadata_missing",
        ),
        (
            "membership_refusal_missing_exact_marker",
            "membership_marker_missing",
        ),
        (
            "membership_refusal_generic_error_surface",
            "membership_error_surface",
        ),
        ("membership_refusal_ambiguous", "ambiguous"),
        ("membership_refusal_busy", "busy"),
        ("membership_refusal_not_visible", "not_visible"),
        ("membership_refusal_scope_mismatch", "scope_mismatch"),
        ("membership_refusal_context_changed", "context_changed"),
    ] {
        assert_eq!(
            MembershipCheck::reply(reply).unwrap(),
            MembershipCheck::Refused(reason)
        );
        assert!(allowed.iter().any(|value| value.as_str() == Some(reason)));
        let mut candidate = FirstMembershipRefusal::default();
        let mut diagnostics = Vec::new();
        for observed in [reason, reason, "busy", "scope_mismatch", "context_changed"] {
            if let Some(first) = candidate.observe(observed) {
                diagnostics.push(first);
            }
        }
        assert_eq!(diagnostics, vec![reason]);
        let mut next_candidate = FirstMembershipRefusal::default();
        assert_eq!(next_candidate.observe("missing"), Some("missing"));
    }
    for unknown in [
        "membership_refusal_unknown",
        "membership_refusal_authentication extra",
        "membership_refusal_",
        "membership_refusal_missing_main PRIVATE_MEMBERSHIP_CANARY",
        "membership_refusal_missing_metadata:https://private.invalid/",
        "<main>PRIVATE_MEMBERSHIP_CANARY</main>",
    ] {
        let error = MembershipCheck::reply(unknown).unwrap_err();
        assert_eq!(error.kind, Kind::Protocol);
        assert!(!error.to_string().contains(unknown));
        assert_eq!(crate::base::trace::reason(unknown), "unclassified");
    }
}

#[tokio::test]
async fn membership_refusal_then_healthy_metadata_preserves_the_positive_decision() {
    for refusal in [
        "membership_refusal_busy",
        "membership_refusal_missing_main",
        "membership_refusal_missing_metadata",
        "membership_refusal_missing_exact_marker",
        "membership_refusal_generic_error_surface",
    ] {
        let mut path = "/fixture_profile/";
        let mut observations = 0;
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                assert_eq!(
                    request["args"]["url"],
                    "https://www.instagram.com/p/Target/"
                );
                path = "/p/Target/";
                return Some(Reply::text("started"));
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                return Some(Reply::json(status(path)));
            }
            if script == scripts::membership_check(PROFILE, "Target").unwrap() {
                observations += 1;
                return Some(Reply::text(if observations == 1 {
                    refusal
                } else {
                    "membership_unverified"
                }));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser.check_unresolved_membership("Target").await.unwrap(),
            Some("membership_unverified")
        );
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(
            driver.count_script(&scripts::membership_check(PROFILE, "Target").unwrap()),
            2
        );
        assert_eq!(browser.proven_shortcode(), None);
        assert_eq!(
            driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }
}

#[test]
fn membership_diagnostic_values_are_closed_bounded_and_optional() {
    let parsed = membership_diagnostics(&json!({
        "factory_header": 1, "tile_image_ready": 10000,
        "row_structure": 0, "row_geometry": 10001,
        "tile_geometry": -1, "admitted": "private",
        "header_parts": 4, "third_is_hr": 0, "first_is_header": 2,
        "foreign_candidates": 10001,
        "private_unknown_reason": 3
    }));
    assert_eq!(
        parsed,
        BTreeMap::from([
            ("factory_header", 1),
            ("header_parts", 4),
            ("third_is_hr", 0),
            ("tile_image_ready", 10000)
        ])
    );
    for value in [Value::Null, json!([]), json!("private")] {
        assert!(membership_diagnostics(&value).is_empty());
    }
}

#[tokio::test]
async fn membership_diagnostics_preserve_grid_acceptance_and_mutation_count() {
    let driver = Driver::new(|request| match request["args"]["script"].as_str() {
        Some(script) if script == *scripts::STATUS => {
            Some(Reply::json(status("/fixture_profile/")))
        }
        Some(_) => {
            let mut value = grid(0.0);
            value["membershipDiagnostics"] = json!({"factory_composite": 1, "private": "secret"});
            value["membershipCandidates"] = json!([
                [
                    "Candidate",
                    "tile_image_count",
                    null,
                    null,
                    null,
                    0,
                    1,
                    2,
                    2
                ],
                [
                    "https://private",
                    "wrapper_grid",
                    null,
                    null,
                    null,
                    null,
                    null,
                    null,
                    null
                ],
                [
                    "BadDetail",
                    "tile_image_count",
                    null,
                    null,
                    null,
                    3,
                    1,
                    2,
                    2
                ]
            ]);
            Some(Reply::json(value))
        }
        _ => None,
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    let observed = browser.grid().await.unwrap();
    assert!(observed.observations.is_empty());
    assert_eq!(
        observed.membership_candidates,
        vec![(
            "Candidate".to_owned(),
            json!({"reason":"tile_image_count","candidate_slot":0,"failing_slot":1,"image_count":2,"rendered_image_count":2})
        )]
    );
    browser.report_grid_membership().await;
    browser.close().await.unwrap();
    let messages = driver.messages();
    assert!(
        messages
            .iter()
            .any(|message| message.contains("factory_composite=1"))
    );
    assert!(
        messages
            .iter()
            .all(|message| !message.contains("private") && !message.contains("secret"))
    );
    assert_eq!(driver.count_op("evaluate"), 2);
}
