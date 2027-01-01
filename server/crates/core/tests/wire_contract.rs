//! External protocol fixtures and rejection cases, independent of SQL implementation.
use muselens_core::{
    base::canonical,
    contracts::{
        Timestamp, Validate, agents::*, captions::CaptionOffers, discovery::*, jobs::*, pace::*,
        read_answer,
    },
    photos::media::{AssetReceiptSnapshot, ByteIdentity},
};
use serde_json::{Value, json};
const ID: &str = "11111111-1111-4111-8111-111111111111";
const TOKEN: &str = "01234567890123456789012345678901";
fn lease() -> Value {
    json!({"run_id":ID,"lease_token":TOKEN,"fence_generation":1})
}
#[test]
fn ownership_skip_wire_is_explicit_and_legacy_deferral_is_unchanged() {
    let mut request = lease();
    request["stage"] = json!("ownership");
    request["reason"] = json!("ownership_unverified");
    let skip = PostDeferRequest::decode(request.clone()).unwrap();
    assert_eq!(skip.stage, PostDeferRequestStage::Ownership);
    assert_eq!(skip.reason, PostDeferRequestReason::OwnershipUnverified);
    request["stage"] = json!("media");
    assert!(PostDeferRequest::decode(request.clone()).is_err());
    request["stage"] = json!("ownership");
    request["reason"] = json!("media_unavailable");
    assert!(PostDeferRequest::decode(request.clone()).is_err());
    request["stage"] = json!("media");
    assert!(PostDeferRequest::decode(request).is_ok());

    let mut row = json!({
        "post_id":1, "shortcode":"Known", "canonical_url":"https://www.instagram.com/p/Known/",
        "discovery_position":1, "membership_state":"unresolved"
    });
    let legacy = JobWorklistPost::decode(row.clone()).unwrap();
    assert!(legacy.ownership_skipped.is_none());
    assert!(legacy.ownership_skip_eligible.is_none());
    row["ownership_skip_eligible"] = json!(true);
    assert_eq!(
        JobWorklistPost::decode(row.clone())
            .unwrap()
            .ownership_skip_eligible,
        Some(true)
    );
    row["ownership_skip_eligible"] = json!(false);
    assert!(JobWorklistPost::decode(row).is_err());

    let response = PostDeferResponse::decode(
        json!({"post_id":1,"shortcode":"Known","state":"ownership_skipped"}),
    )
    .unwrap();
    assert_eq!(response.state, PostDeferResponseState::OwnershipSkipped);
}
#[test]
fn finite_scope_membership_and_historical_omission_remain_distinct() {
    let mut old = lease();
    old["scan"] = json!({"mode":"bootstrap","batch_sequence":1});
    old["posts"] = json!([{"shortcode":"Fixture","canonical_url":"https://www.instagram.com/p/Fixture/","position":1}]);
    let historical = DiscoveryRequest::decode(old.clone()).unwrap();
    let serialized = serde_json::to_value(historical).unwrap();
    assert!(serialized["scan"].get("coverage_incomplete").is_none());
    assert!(serialized["posts"][0].get("membership_state").is_none());
    old["scan"]["coverage_incomplete"] = json!(false);
    old["posts"][0]["membership_state"] = json!("unresolved");
    let fresh = DiscoveryRequest::decode(old.clone()).unwrap();
    assert_eq!(
        fresh.posts[0].membership_state,
        Some(MembershipState::Unresolved)
    );
    assert_eq!(fresh.scan.coverage_incomplete, Some(false));
    let mut bottom = old.clone();
    bottom["scan"]["final_batch"] = json!(false);
    bottom["scan"]["reached_end"] = json!(true);
    bottom["posts"] = json!([]);
    assert!(DiscoveryRequest::decode(bottom.clone()).is_ok());
    bottom["scan"]["reached_end"] = json!(false);
    assert!(DiscoveryRequest::decode(bottom).is_err());
    old["posts"][0]["membership_state"] = json!("assumed");
    assert!(DiscoveryRequest::decode(old).is_err());
    assert!(
        ScopeSnapshot::decode(json!({"version":2,"published_at_or_before":"2026-01-01T00:00:00Z"}))
            .is_err()
    );
}
fn observed_post(slides: Value) -> Value {
    let mut request = lease();
    request["slides"] = slides;
    request
}
#[test]
fn post_seal_preserves_exact_mixed_observations_without_processing_claims() {
    let value = observed_post(json!([
        {"slide_index":1,"stable_key":"instagram:Observed:0001","kind":"photo"},
        {"slide_index":2,"stable_key":"instagram:Observed:0002","kind":"video"}
    ]));
    let request = PostSealRequest::decode(value.clone()).expect("exact observed post");
    assert_eq!(request.slides.len(), 2);
    assert!(matches!(
        request.slides[0].kind,
        muselens_core::photos::media::AssetKind::Photo
    ));
    assert!(matches!(
        request.slides[1].kind,
        muselens_core::photos::media::AssetKind::Video
    ));
    assert_eq!(serde_json::to_value(request).unwrap(), value);
}
#[test]
fn post_seal_rejects_incomplete_ambiguous_or_changed_observed_identity() {
    let valid = json!([
        {"slide_index":1,"stable_key":"observed:1","kind":"photo"},
        {"slide_index":2,"stable_key":"observed:2","kind":"video"}
    ]);
    for slides in [
        json!([]),
        json!([valid[1].clone()]),
        json!([valid[1].clone(), valid[0].clone()]),
        json!([valid[0].clone(), valid[0].clone()]),
    ] {
        assert!(PostSealRequest::decode(observed_post(slides)).is_err());
    }
    for (field, value) in [
        ("slide_index", json!(3)),
        ("slide_index", json!(1)),
        ("slide_index", json!("2")),
        ("stable_key", json!("observed:1")),
        ("stable_key", json!(" observed:2")),
        ("stable_key", json!("observed:2 ")),
        ("stable_key", json!("")),
        ("stable_key", json!("a".repeat(513))),
        ("kind", json!("unknown")),
        ("kind", json!(" photo ")),
        ("report_id", json!(ID)),
    ] {
        let mut slides = valid.clone();
        slides[1][field] = value;
        assert!(PostSealRequest::decode(observed_post(slides)).is_err());
    }
    let mut request = observed_post(valid);
    request["expected_assets"] = json!(2);
    assert!(PostSealRequest::decode(request).is_err());
}
#[test]
fn post_seal_wire_count_and_fence_bounds_are_enforced() {
    let slides: Vec<_> = (1..=10000)
        .map(|index| json!({"slide_index":index,"stable_key":format!("observed:{index}"),"kind":"photo"}))
        .collect();
    let mut request = observed_post(json!(slides));
    assert_eq!(
        PostSealRequest::decode(request.clone())
            .unwrap()
            .slides
            .len(),
        10000
    );
    request["slides"].as_array_mut().unwrap().push(json!({
        "slide_index":10001,"stable_key":"observed:10001","kind":"photo"
    }));
    assert!(PostSealRequest::decode(request).is_err());
    for (field, value) in [
        ("run_id", json!("not-a-uuid")),
        ("lease_token", json!("short")),
        ("fence_generation", json!(0)),
        ("fence_generation", json!(true)),
    ] {
        let mut request = observed_post(json!([{
            "slide_index":1,"stable_key":"observed:1","kind":"photo"
        }]));
        request[field] = value;
        assert!(PostSealRequest::decode(request).is_err());
    }
}
#[test]
fn post_seal_acknowledgment_cannot_claim_publication_or_accept_invalid_binding() {
    let value = json!({"post_id":1,"shortcode":"Observed","expected_assets":2});
    let response = PostSealResponse::decode(value.clone()).unwrap();
    assert!(!response.duplicate);
    assert_eq!(response.expected_assets, 2);
    for (field, replacement) in [
        ("post_id", json!(0)),
        ("shortcode", json!("other/post")),
        ("expected_assets", json!(0)),
        ("expected_assets", json!(10001)),
        ("expected_assets", json!("2")),
        ("duplicate", json!(1)),
    ] {
        let mut invalid = value.clone();
        invalid[field] = replacement;
        assert!(PostSealResponse::decode(invalid).is_err());
    }
    // More than the app knows counts for nothing.
    let mut more = value;
    more["terminal_for_job"] = json!(true);
    more["saved"] = json!(true);
    let read = serde_json::to_value(PostSealResponse::decode(more).unwrap()).unwrap();
    assert!(read.get("saved").is_none() && read.get("terminal_for_job").is_none());
}
#[test]
fn raw_post_seal_json_rejects_duplicates_before_identity_can_collapse() {
    let raw = format!(
        r#"{{"run_id":"{ID}","lease_token":"{TOKEN}","fence_generation":1,"slides":[{{"slide_index":1,"stable_key":"observed:1","kind":"photo"}}]}}"#
    );
    assert!(PostSealRequest::decode_json(raw.as_bytes()).is_ok());
    for ambiguous in [
        raw.replace(
            "\"fence_generation\":1",
            "\"fence_generation\":1,\"fence_generation\":2",
        ),
        raw.replace("\"slide_index\":1", "\"slide_index\":2,\"slide_index\":1"),
        raw.replace(
            "\"slide_index\":1",
            "\"slide_index\":1,\"slide_\\u0069ndex\":1",
        ),
        raw.replace(
            "\"kind\":\"photo\"",
            "\"kind\":\"video\",\"kind\":\"photo\"",
        ),
        raw.replace("\"slides\":[", "\"slides\":[],\"slides\":["),
    ] {
        assert!(PostSealRequest::decode_json(ambiguous.as_bytes()).is_err());
    }
    let mut heartbeat = lease();
    heartbeat["progress"] = json!({"nested":[{"safe":1}]});
    let raw = heartbeat.to_string();
    assert!(JobHeartbeatRequest::decode_json(raw.as_bytes()).is_ok());
    assert!(
        JobHeartbeatRequest::decode_json(
            raw.replace("\"safe\":1", "\"safe\":1,\"safe\":2")
                .as_bytes()
        )
        .is_err()
    );
}
#[test]
fn raw_json_validation_retains_typed_normalization_and_finite_body_bounds() {
    let mut request = lease();
    request["reason"] = json!("  same observed reason  ");
    let decoded = JobReleaseRequest::decode_json(request.to_string().as_bytes()).unwrap();
    assert_eq!(decoded.reason, "same observed reason");
    for invalid in [
        b"{} {}".as_slice(),
        b"{\"field\":NaN}".as_slice(),
        b"{\"field\":1,}".as_slice(),
        b"\x0b{}".as_slice(),
    ] {
        assert!(JobHeartbeatRequest::decode_json(invalid).is_err());
    }
    let mut request = lease();
    request["progress"] = json!({"number":1.5,"truth":true,"empty":null});
    assert_eq!(
        JobHeartbeatRequest::decode_json(request.to_string().as_bytes())
            .unwrap()
            .progress,
        request["progress"]
    );
    assert!(JobHeartbeatRequest::decode_json(&vec![b' '; 1_048_577]).is_err());
}
#[test]
fn every_portable_canonical_vector_matches_exact_bytes_and_hash() {
    let contract: Value =
        serde_json::from_str(include_str!("../../../contracts/portable/contract-v1.json"))
            .expect("embeddedcontract");
    let vectors = contract["canonical_vectors"].as_array().expect("vectors");
    assert!(vectors.len() >= 3);
    for v in vectors {
        assert_eq!(
            canonical::to_string(&v["value"]).expect("canonical"),
            v["canonical_json"].as_str().expect("bytes"),
            "{}",
            v["name"]
        );
        assert_eq!(
            canonical::sha256(&v["value"]).expect("digest"),
            v["sha256"].as_str().expect("digest"),
            "{}",
            v["name"]
        );
    }
}
#[test]
fn schema_decoder_is_strict_bounded_and_applies_defaults() {
    let p = JobHeartbeatRequest::decode(lease()).expect("validlease");
    assert_eq!(p.progress, json!({}));
    for replacement in [json!(true), json!(0), json!(-1), json!(1.5), json!("1")] {
        let mut v = lease();
        v["fence_generation"] = replacement;
        assert!(JobHeartbeatRequest::decode(v).is_err());
    }
    let mut v = lease();
    v["surprise"] = json!("rejected");
    assert!(JobHeartbeatRequest::decode(v).is_err());
    let mut v = lease();
    v["run_id"] = json!("malformed-identity");
    assert!(JobHeartbeatRequest::decode(v).is_err());
    let mut v = lease();
    v["progress"] = json!({"safe":{"authorization":"synthetic"}});
    let e = JobHeartbeatRequest::decode(v).err().expect("secretfailure");
    assert!(!e.message.contains("synthetic"));
    let mut v = lease();
    v["progress"] = json!({"message":"x".repeat(1_048_576)});
    assert!(JobHeartbeatRequest::decode(v).is_err());
}
#[test]
fn wire_literals_keep_their_number_and_boolean_kinds() {
    let v = json!({"revision_id":1,"schema":"instagram-agent-config","version":2,"sha256":"a".repeat(64),"document":{}});
    assert!(ConfigurationSnapshot::decode(v.clone()).is_ok());
    let mut bad = v;
    bad["version"] = json!("2");
    assert!(ConfigurationSnapshot::decode(bad).is_err());
    let v = json!({"campaign_id":ID,"capabilities":{}});
    let p = ClaimRequest::decode(v.clone()).expect("defaults");
    assert!(p.human_analysis_enabled);
    let mut bad = v;
    bad["human_analysis_enabled"] = json!(1);
    assert!(ClaimRequest::decode(bad).is_err());
}
#[test]
fn discovery_final_pass_and_reason_cross_fields_are_enforced() {
    let v = json!({"mode":"bootstrap","batch_sequence":1});
    assert!(DiscoveryScan::decode(v.clone()).is_ok());
    let mut bad = v;
    bad["pass_number"] = json!(2);
    assert!(DiscoveryScan::decode(bad).is_err());
    let v = json!({"mode":"full_rescan","batch_sequence":1,"reload_id":ID,"final_batch":true,"reached_end":true,"pass_number":2});
    assert!(DiscoveryScan::decode(v.clone()).is_ok());
    let mut bad = v;
    bad["reached_end"] = json!(false);
    assert!(DiscoveryScan::decode(bad).is_err());
    let nothing = |incomplete: bool| {
        let mut v = lease();
        v["posts"] = json!([]);
        v["scan"] = json!({"mode":"head","batch_sequence":2,"final_batch":false,"reached_end":false,"pass_number":1,"coverage_incomplete":incomplete});
        DiscoveryRequest::decode(v)
    };
    assert!(nothing(true).is_ok());
    assert!(nothing(false).is_err());
    let mut v = lease();
    v["stage"] = json!("download");
    v["reason"] = json!("download_failed");
    assert!(PostDeferRequest::decode(v.clone()).is_ok());
    v["reason"] = json!("navigation_failed");
    assert!(PostDeferRequest::decode(v).is_err());
}

#[test]
fn resume_checkpoint_wire_preserves_legacy_shape_and_requires_exact_passes() {
    let config = muselens_core::setup::configuration::default_configuration()
        .unwrap()
        .agent_envelope(1, Some("chrome"))
        .unwrap();
    let mut claim = json!({
        "campaign_id": ID, "job_id": ID, "run_id": ID, "lease_token": TOKEN,
        "fence_generation": 2, "lease_expires_at": "2026-01-01T00:00:00Z",
        "job_type": "scan", "browser": "chrome", "execution_contract": "client_analysis_v1",
        "profile": {"id": 1, "username": "fixture", "folder": "fixture"},
        "configuration": config,
        "head_sync": {"generation": 0, "bootstrap_status": "anchor_missing", "anchors": []}
    });
    let legacy = ClaimResponse::decode(claim.clone()).unwrap();
    assert_eq!(serde_json::to_value(legacy).unwrap(), claim);
    let mut visit = claim.clone();
    visit["visit_contract"] = json!(1);
    let decoded = ClaimResponse::decode(visit.clone()).unwrap();
    assert_eq!(decoded.visit_contract, Some(1));
    assert_eq!(serde_json::to_value(decoded).unwrap(), visit);
    for other in [json!(0), json!(2), json!(true), json!("1")] {
        visit["visit_contract"] = other;
        assert!(ClaimResponse::decode(visit.clone()).is_err());
    }
    let mut listed = claim.clone();
    listed["covered_posts"] = json!(["New_1", "Old-2"]);
    let decoded = ClaimResponse::decode(listed.clone()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), listed);
    listed["covered_posts"] = json!(["not a shortcode"]);
    assert!(ClaimResponse::decode(listed).is_err());
    let mut known = claim.clone();
    known["known_posts"] = json!(vec!["Own_1"; 200]);
    let decoded = ClaimResponse::decode(known.clone()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), known);
    known["known_posts"] = json!(vec!["Own_1"; 201]);
    assert!(ClaimResponse::decode(known).is_err());
    claim["resume_discovery"] = json!({
        "mode": "full_rescan", "reached_end": true, "state": "finalize",
        "passes": [
            {"pass_number":1,"next_batch_sequence":3,"reload_id":ID},
            {"pass_number":2,"next_batch_sequence":4,"reload_id":"22222222-2222-4222-8222-222222222222"}
        ]
    });
    assert!(ClaimResponse::decode(claim.clone()).is_ok());
    let mut duplicate = claim.clone();
    duplicate["resume_discovery"]["passes"][1]["reload_id"] = json!(ID);
    assert!(ClaimResponse::decode(duplicate).is_err());
    let mut first_only = claim.clone();
    first_only["resume_discovery"]["passes"] =
        json!([claim["resume_discovery"]["passes"][0].clone()]);
    assert!(ClaimResponse::decode(first_only).is_err());
    let mut second_only = claim.clone();
    second_only["resume_discovery"]["passes"] =
        json!([claim["resume_discovery"]["passes"][1].clone()]);
    assert!(ClaimResponse::decode(second_only).is_ok());
    claim["resume_discovery"]["state"] = json!("refresh");
    assert!(ClaimResponse::decode(claim.clone()).is_err());

    // A list that has no end yet is only for an app that asked for one.
    claim["job_type"] = json!("sync");
    claim["resume_discovery"] =
        json!({"mode":"bootstrap","reached_end":false,"state":"refresh","passes":[]});
    assert!(ClaimResponse::decode(claim.clone()).is_err());
    claim["open_list_contract"] = json!(1);
    assert!(ClaimResponse::decode(claim.clone()).is_ok());
    claim["resume_discovery"]["state"] = json!("finalize");
    assert!(ClaimResponse::decode(claim).is_err());

    let scan = json!({"mode":"bootstrap","batch_sequence":1});
    let legacy = DiscoveryScan::decode(scan.clone()).unwrap();
    assert!(
        serde_json::to_value(legacy)
            .unwrap()
            .get("restart_checkpoint")
            .is_none()
    );
    let mut restart = scan;
    restart["restart_checkpoint"] = json!(true);
    assert!(DiscoveryScan::decode(restart.clone()).is_ok());
    restart["batch_sequence"] = json!(2);
    assert!(DiscoveryScan::decode(restart).is_err());
}
#[test]
fn profile_and_reconcile_results_cannot_fabricate_cursors_or_acceptance() {
    let v = json!({"agent_id":ID,"profiles":[{"id":1,"username":"sample.account"},{"id":2,"username":"example"}],"next_after_profile_id":2});
    assert!(AgentProfilesResponse::decode(v.clone()).is_ok());
    let mut bad = v;
    bad["next_after_profile_id"] = json!(3);
    assert!(AgentProfilesResponse::decode(bad).is_err());
    let v = json!({"found":false,"operation":"job.claim","request_id":ID,"request_sha256":"a".repeat(64)});
    assert!(IdempotencyReconcileResponse::decode(v.clone()).is_ok());
    let mut bad = v;
    bad["response_status"] = json!(200);
    assert!(IdempotencyReconcileResponse::decode(bad).is_err());
}
#[test]
fn timestamp_offsets_microseconds_and_unknown_timezones_are_truthful() {
    let t = Timestamp::parse("2026-10-25T14:15:16.123456789+09:00").expect("offset");
    assert_eq!(t.to_string(), "2026-10-25T14:15:16.123456+09:00");
    assert_eq!(t.utc().to_rfc3339(), "2026-10-25T05:15:16.123456+00:00");
    for t in ["2026-10-25T00:00:00", "2026-99-25T00:00:00Z", "bad"] {
        assert!(Timestamp::parse(t).is_err());
    }
}
#[test]
fn free_text_failure_evidence_never_persists_credentials_or_signed_urls() {
    use muselens_core::base::security::{redact_diagnostic, reject_sensitive_json};
    for text in [
        "download failed password=synthetic-secret",
        "Bearer synthetic-token-of-adequate-length",
        "https://cdn.invalid/photo?signature=synthetic-secret",
        "postgresql://fixture:synthetic-secret@db.invalid/media",
        "iga1.11111111-1111-4111-8111-111111111111.synthetic-secret-of-adequate-length",
    ] {
        let redacted = redact_diagnostic(text);
        assert!(!redacted.contains("synthetic-secret"), "redactionclass");
        assert!(reject_sensitive_json(&json!({"detail":text})).is_err());
    }
    for key in ["access_token", "api-key", "SessionToken", "dsn", "token"] {
        assert!(reject_sensitive_json(&json!({key:"fixture"})).is_err());
    }
    assert!(
        reject_sensitive_json(&json!({"downloaded":3,"phase":"hash_verified","byte_size":1024}))
            .is_ok()
    );
}
#[test]
fn credential_scanning_cannot_hide_secrets_after_diagnostic_truncation() {
    use muselens_core::base::security::{redact_diagnostic, reject_sensitive_json};
    let value = format!("{} token=synthetic-secret", "x".repeat(4001));
    assert!(reject_sensitive_json(&json!({"detail":value})).is_err());
    let mut request = lease();
    request["progress"] = json!({"nested":[{"message":value}]});
    assert!(JobHeartbeatRequest::decode(request).is_err());
    assert!(redact_diagnostic(&value).chars().count() <= 4000);
    for value in [
        "Bearer x",
        "short password=x",
        "https://example.invalid/?signature=x",
    ] {
        assert!(reject_sensitive_json(&json!({"detail":value})).is_err());
    }
    assert!(reject_sensitive_json(&json!({"detail":"x".repeat(5000)})).is_ok());
}
#[test]
fn typed_text_is_normalized_without_changing_evidence_or_literal_enums() {
    let value = json!({"name":"  Fixture Mac  ","os_name":"macos","app_version":"  1.0  ","protocol_version":1,"enrollment_code":"  fixture-code-0123456789012345678901  ","capabilities":{"description":"  preserve evidence  "}});
    let request = EnrollmentRequest::decode(value.clone()).expect("typed normalization");
    assert_eq!(request.name, "Fixture Mac");
    assert_eq!(request.app_version, "1.0");
    assert_eq!(
        request.enrollment_code,
        "fixture-code-0123456789012345678901"
    );
    assert_eq!(request.capabilities["description"], "  preserve evidence  ");
    let mut invalid = value;
    invalid["os_name"] = json!(" macos ");
    assert!(EnrollmentRequest::decode(invalid).is_err());
    let named = |name: &str| {
        EnrollmentRequest::decode(
            json!({"name":name,"os_name":"macos","app_version":"1","protocol_version":1,"enrollment_code":"fixture-code-0123456789012345678901","capabilities":{}}),
        )
    };
    for name in [
        "accepted.name-1",
        "거실 맥",
        "Owner's Mac",
        &"가".repeat(128),
    ] {
        assert_eq!(named(name).unwrap().name, name);
    }
    for name in ["", "  ", "two\nlines", "\u{202e}", &"가".repeat(129)] {
        assert!(named(name).is_err(), "{name:?}");
    }
}
#[test]
fn catalog_search_and_nested_identity_validators_are_exact() {
    for search in ["A", " test", "test ", "%", "a/b", &"a".repeat(31)] {
        assert!(AgentProfilesQuery::decode(json!({"search":search})).is_err());
    }
    for search in ["", "vida", "a_b.c"] {
        assert!(AgentProfilesQuery::decode(json!({"search":search})).is_ok());
    }
    for username in [".", "..", " name"] {
        assert!(
            AgentProfilesResponse::decode(
                json!({"agent_id":ID,"profiles":[{"id":1,"username":username}]})
            )
            .is_err()
        );
    }
}
#[test]
fn catalog_folder_labels_are_optional_and_must_be_canonical() {
    let legacy = json!({"id":1,"username":"folder_fixture"});
    let choice = AgentProfileChoice::decode(legacy.clone()).unwrap();
    assert_eq!(choice.folder, None);
    assert_eq!(serde_json::to_value(choice).unwrap(), legacy);

    let opted = json!({"id":1,"username":"folder_fixture","folder":"소나무"});
    let nested = json!({"agent_id":ID,"profiles":[opted.clone()]});
    assert_eq!(
        AgentProfilesResponse::decode(nested).unwrap().profiles[0]
            .folder
            .as_deref(),
        Some("소나무")
    );
    for folder in [
        Value::Null,
        json!(""),
        json!(" 소나무"),
        json!("소나무"),
        json!("/Volumes/photos"),
        json!("a\\b"),
        json!("a\u{200e}b"),
        json!("아".repeat(86)),
    ] {
        let mut invalid = opted.clone();
        invalid["folder"] = folder;
        assert!(AgentProfileChoice::decode(invalid.clone()).is_err());
        assert!(
            AgentProfilesResponse::decode(json!({"agent_id":ID,"profiles":[invalid]})).is_err()
        );
    }
}
#[test]
fn per_field_json_limits_are_enforced_even_below_the_global_body_limit() {
    let mut heartbeat = lease();
    heartbeat["progress"] = json!({"message":"x".repeat(32760)});
    assert!(JobHeartbeatRequest::decode(heartbeat).is_err());
    let mut complete = lease();
    complete["summary"] = json!({"message":"x".repeat(65530)});
    assert!(JobCompleteRequest::decode(complete).is_err());
    let mut events = lease();
    events["request_id"] = json!(ID);
    events["events"] = json!([{"event_id":ID,"sequence":1,"occurred_at":"2026-10-25T00:00:00Z","event_type":"download","payload":{"message":"x".repeat(65530)}}]);
    assert!(EventBatchRequest::decode(events).is_err());
}
#[test]
fn a_secret_inside_one_event_is_refused() {
    let batch = |payload: Value| {
        let mut events = lease();
        events["request_id"] = json!(ID);
        events["events"] = json!([{"event_id":ID,"sequence":1,"occurred_at":"2026-10-25T00:00:00Z","event_type":"download","payload":payload}]);
        EventBatchRequest::decode(events)
    };
    assert!(batch(json!({"message":"one photo"})).is_ok());
    assert!(batch(json!({"access_token":"synthetic-secret"})).is_err());
}
#[test]
fn failure_field_normalization_precedes_canonical_request_hashing() {
    let mut value = lease();
    value["error_type"] = json!("  NavigationError  ");
    value["error_message"] = json!("download failed token=synthetic-secret");
    let request = JobFailRequest::decode(value).expect("normalizedfailure");
    assert_eq!(request.error_type, "NavigationError");
    assert!(!request.error_message.contains("synthetic-secret"));
    let serialized = serde_json::to_value(&request).expect("value");
    let replay = JobFailRequest::decode(serialized.clone()).expect("stable-normalization");
    assert_eq!(
        canonical::request_digest("job.fail", &request).expect("digest"),
        canonical::request_digest("job.fail", &replay).expect("digest")
    );
    assert_eq!(serde_json::to_value(replay).expect("value"), serialized);
}

#[test]
fn person_processing_upgrade_and_analysis_deferral_have_strict_wire_bindings() {
    use muselens_core::photos::media::{
        APPROVED_MODEL_MANIFEST, AnalysisPolicy, HISTORICAL_MODEL_MANIFEST, PersonFilter,
    };
    let request = json!({"campaign_id":ID,"previous_run_id":ID,"previous_model_manifest_sha256":HISTORICAL_MODEL_MANIFEST,"model_manifest_sha256":APPROVED_MODEL_MANIFEST,"capabilities":{}});
    ProcessingUpgradeRequest::decode(request).unwrap();
    let policy = AnalysisPolicy::create_person_only(PersonFilter::default()).unwrap();
    let mut response = json!({"campaign_id":ID,"job_id":ID,"previous_run_id":ID,"previous_configuration_sha256":"a".repeat(64),"configuration_sha256":"b".repeat(64),"previous_policy_sha256":"c".repeat(64),"policy":policy,"previous_model_manifest_sha256":HISTORICAL_MODEL_MANIFEST,"model_manifest_sha256":APPROVED_MODEL_MANIFEST,"configuration_revision_id":1,"upgraded_job_count":1});
    ProcessingUpgradeResponse::decode(response.clone()).unwrap();
    response["policy"]["person_filter"]["confidence_threshold"] = json!(0.8);
    assert!(ProcessingUpgradeResponse::decode(response).is_err());
    let mut defer = lease();
    defer["stage"] = json!("analysis");
    defer["reason"] = json!("analysis_failed");
    PostDeferRequest::decode(defer.clone()).unwrap();
    defer["reason"] = json!("download_failed");
    assert!(PostDeferRequest::decode(defer).is_err());
}

#[test]
fn acquisition_skip_wire_requires_bounded_paired_post_failure_and_opt_in() {
    let lease =
        json!({"run_id":uuid::Uuid::new_v4(),"lease_token":"a".repeat(32),"fence_generation":1});
    let mut body = lease.clone();
    body["stage"] = json!("download");
    body["reason"] = json!("download_failed");
    body["attempts"] = json!(1);
    PostSkipRequest::decode(body.clone()).unwrap();
    body["attempts"] = json!(0);
    assert!(PostSkipRequest::decode(body.clone()).is_err());
    body["attempts"] = json!(4);
    assert!(PostSkipRequest::decode(body.clone()).is_err());
    body["attempts"] = json!(1);
    body["stage"] = json!("ownership");
    body["reason"] = json!("ownership_unverified");
    assert!(PostSkipRequest::decode(body.clone()).is_err());
    body["stage"] = json!("carousel");
    body["reason"] = json!("download_failed");
    assert!(PostSkipRequest::decode(body).is_err());
    let response = PostSkipResponse::decode(
        json!({"post_id":1,"shortcode":"ExactPost","state":"acquisition_skipped"}),
    )
    .unwrap();
    assert_eq!(response.state, PostSkipResponseState::AcquisitionSkipped);
    assert!(
        PostDeferResponse::decode(
            json!({"post_id":1,"shortcode":"ExactPost","state":"acquisition_skipped"})
        )
        .is_err()
    );
    let plain = JobWorklistRequest::decode(lease.clone()).unwrap();
    assert!(plain.post_skips.is_none());
    let mut opted = lease;
    opted["post_skips"] = json!(true);
    assert_eq!(
        JobWorklistRequest::decode(opted.clone())
            .unwrap()
            .post_skips,
        Some(true)
    );
    opted["post_skips"] = json!(false);
    assert!(JobWorklistRequest::decode(opted).is_err());
}

#[test]
fn membership_ignores_have_explicit_reasons_and_an_unverified_post_may_wait() {
    let mut body = json!({"run_id":uuid::Uuid::new_v4(),"lease_token":"a".repeat(32),"fence_generation":1,
        "stage":"membership","reason":"membership_unverified","attempts":1});
    PostSkipRequest::decode(body.clone()).unwrap();
    body["reason"] = json!("membership_unavailable");
    PostSkipRequest::decode(body.clone()).unwrap();
    let mut defer = body.clone();
    defer.as_object_mut().unwrap().remove("attempts");
    assert!(PostDeferRequest::decode(defer.clone()).is_err());
    defer["reason"] = json!("membership_unverified");
    PostDeferRequest::decode(defer.clone()).unwrap();
    defer["stage"] = json!("navigation");
    assert!(PostDeferRequest::decode(defer).is_err());
    body["reason"] = json!("publication_unavailable");
    assert!(PostSkipRequest::decode(body.clone()).is_err());
    body["stage"] = json!("publication");
    body["reason"] = json!("membership_unavailable");
    assert!(PostSkipRequest::decode(body).is_err());
    let skipped = JobWorklistPost::decode(json!({"post_id":1,"shortcode":"ExactIgnored",
        "canonical_url":"https://www.instagram.com/p/ExactIgnored/","discovery_position":1,
        "membership_state":"unresolved","acquisition_skipped":true,
        "skip_stage":"membership","skip_reason":"membership_unverified"}))
    .unwrap();
    assert_eq!(skipped.membership_state, MembershipState::Unresolved);
    assert_eq!(
        skipped.skip_reason,
        Some(PostDeferRequestReason::MembershipUnverified)
    );
}

#[test]
fn pace_questions_name_an_account_by_number_and_answers_are_complete() {
    use muselens_core::collection::pace::{LoginPace, Report, Wanted};
    let question = |login: &str| PaceAskRequest::decode(json!({"login":login,"wants":"action"}));
    let plain = question("71000000001").unwrap();
    assert_eq!(
        (plain.gentler, plain.by_hand, plain.requests),
        (false, 0, 0)
    );
    for login in ["", "0123", "some.name", "123456789012345678901"] {
        assert!(question(login).is_err(), "{login}");
    }
    // Outer spaces go, as in every contract, so one login has one record.
    assert_eq!(question(" 71000000001 ").unwrap().login, plain.login);
    for refused in [
        json!({"login":"71000000001","wants":"everything"}),
        json!({"login":"71000000001","wants":"action","by_hand":-1}),
        json!({"login":"71000000001","wants":"action","username":"fixture"}),
    ] {
        assert!(PaceAskRequest::decode(refused).is_err());
    }
    let mut pace = LoginPace::new(1_800_000_000);
    let computer = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
    for wanted in [Wanted::Action, Wanted::Photos, Wanted::Nothing] {
        let now = 1_800_000_000;
        let allowance = pace.ask(now, computer, wanted, false, Report::default());
        let answer = serde_json::to_value(PaceAnswer::new(allowance, wanted, now)).unwrap();
        assert!(PaceAnswer::decode(answer.clone()).is_ok(), "{answer}");
        assert_eq!(
            answer.get("use_within_seconds").is_some(),
            wanted == Wanted::Action
        );
    }
    let allowance = pace.slow_down(1_800_000_000, computer, 0, None, false);
    let answer = PaceAnswer::new(allowance, Wanted::Nothing, 1_800_000_000);
    let answer = serde_json::to_value(answer).unwrap();
    assert!(PaceAnswer::decode(answer.clone()).is_ok(), "{answer}");
    assert_eq!(answer["wait"]["seconds"], 8 * 3_600);
    assert!(answer.get("lists_ahead").is_none());
    let now = 1_800_000_000;
    let allowance = pace.ask(now, computer, Wanted::Nothing, false, Report::default());
    let answer = PaceAnswer::new(allowance, Wanted::Nothing, now);
    let answer = serde_json::to_value(
        answer.with_lists_ahead(pace.tell_ahead(now, computer.0, false, None)),
    )
    .unwrap();
    assert!(PaceAnswer::decode(answer.clone()).is_ok(), "{answer}");
    assert_eq!(answer["lists_ahead"][0]["in_seconds"], 8 * 3_600);
    assert_eq!(answer["keeps_long_lists"], true);
}
#[test]
fn an_answer_may_say_more_than_the_app_knows_and_a_request_may_not() {
    let answer = json!({"granted":false,"factor":1,"change":0,"round":0,"later":{"a":[1]},
        "wait":{"reason":"rest","seconds":5,"later":true}});
    let read = serde_json::to_value(PaceAnswer::decode(answer).unwrap()).unwrap();
    assert_eq!(read["wait"], json!({"reason":"rest","seconds":5}));
    assert!(read.get("later").is_none());
    // What it knows stays as strict as before.
    let wrong = json!({"granted":false,"factor":0,"change":0,"round":0,"later":1});
    assert!(PaceAnswer::decode(wrong).is_err());
    let mut request = lease();
    assert!(JobHeartbeatRequest::decode(request.clone()).is_ok());
    request["later"] = json!(1);
    assert!(JobHeartbeatRequest::decode(request).is_err());
}
#[test]
fn answers_without_rules_of_their_own_may_say_more_too() {
    let identity = json!({"byte_size":1,"sha256":"a","sha512":"b","blake3":"c","later":1});
    let receipt = json!({"contract_version":1,"receipt_id":ID,"job_id":ID,"asset_id":1,"later":{},
        "state":"awaiting_analysis","action":"analyze","byte_identity":identity.clone(),
        "report_id":null,"upload_id":null,"verified_file_version_id":null,
        "verification_origin":null,"replayed":false});
    let read: AssetReceiptSnapshot = read_answer(receipt).unwrap();
    assert_eq!(read.byte_identity.sha256, "a");
    let offers = json!({"archive":ID,"photos":[
        {"photo":1,"identity":identity.clone(),"person_checked":true,"later":1}]});
    let read: CaptionOffers = read_answer(offers).unwrap();
    assert_eq!(read.photos[0].identity.blake3, "c");
    // The same in a request is refused.
    assert!(serde_json::from_value::<ByteIdentity>(identity).is_err());
}

#[test]
fn a_refusal_names_the_field_and_never_a_value() {
    let place = |error: muselens_core::Error| {
        let misfit = error.misfit().expect("a place").clone();
        (misfit.place, misfit.of_answer)
    };
    let post = json!({"post_id":1,"shortcode":"secret1","canonical_url":"https://www.instagram.com/p/secret1/",
        "discovery_position":1_000_001,"membership_state":"verified"});
    let list = json!({"job_id":ID,"run_id":ID,"fence_generation":1,"scope_total":1,
        "history_terminal_count":0,"posts":[post],"coverage_closed":true,"unresolved_count":0});
    let told = place(JobWorklistResponse::decode(list).err().unwrap());
    let position = "JobWorklistResponse.posts.0.discovery_position:maximum";
    assert_eq!(told, (position.to_owned(), true));
    let left_out = |stage: &str, reason: &str| {
        let post = json!({"post_id":1,"shortcode":"secret1","canonical_url":"https://www.instagram.com/p/secret1/",
            "discovery_position":1,"membership_state":"unresolved","acquisition_skipped":true,
            "skip_stage":stage,"skip_reason":reason});
        JobWorklistResponse::decode(
            json!({"job_id":ID,"run_id":ID,"fence_generation":1,"scope_total":1,
            "history_terminal_count":0,"posts":[post],"coverage_closed":true,"unresolved_count":0}),
        )
    };
    assert!(left_out("membership", "membership_unverified").is_ok());
    assert_eq!(
        place(left_out("download", "download_failed").err().unwrap()),
        ("JobWorklistResponse:together".to_owned(), true)
    );
    let status = place(
        JobStatusResponse::decode(json!({"job_id":ID}))
            .err()
            .unwrap(),
    );
    assert!(status.0.ends_with(":required") && status.1, "{status:?}");
    let ask = json!({"display_name":"x","secret2":1});
    let ask = place(AgentHeartbeatRequest::decode(ask).err().unwrap());
    assert!(!ask.1 && !ask.0.contains("secret2"), "{ask:?}");
    let offers = json!({"archive":ID,"photos":[{"photo":"secret3"}]});
    let offers = place(read_answer::<CaptionOffers>(offers).unwrap_err());
    assert!(
        offers.0.starts_with("CaptionOffers.photos.0.") && offers.1,
        "{offers:?}"
    );
}
