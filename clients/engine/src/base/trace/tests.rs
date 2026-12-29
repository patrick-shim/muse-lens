#[test]
fn a_panic_names_its_file_without_the_folders_of_the_computer() {
    assert_eq!(
        super::place("src/browser/mod.rs", 7),
        "src/browser/mod.rs:7"
    );
    let place = super::place(r"C:\Users\a\registry\serde\src\lib.rs", 7);
    assert_eq!(place, "serde/src/lib.rs:7");
    assert_eq!(
        super::place("/home/a/engine/src/app/pipe.rs", 7),
        "engine/src/app/pipe.rs:7"
    );
}
use super::{unix::write_auxiliary, *};
use rustix::io::write;
use std::os::fd::OwnedFd;
use tokio::io::unix::AsyncFd;
#[test]
fn ownership_skip_trace_reports_only_closed_decisions() {
    for value in [
        "ownership_skip_ineligible",
        "ownership_skip_owned",
        "ownership_skip_foreign_author",
        "ownership_skip_missing_author",
        "ownership_skip_possible_collaborator",
        "ownership_skip_document_unavailable",
        "ownership_skip_probe_unavailable",
    ] {
        assert!(
            encode(
                "navigation",
                "decision",
                "info",
                json!({"shortcode":"Fixture","generation":1}),
                json!({"phase":"independent_owner","reason":value}),
                None
            )
            .is_some()
        );
    }
    assert!(
        encode(
            "navigation",
            "decision",
            "info",
            json!({"shortcode":"Fixture"}),
            json!({"phase":"independent_owner","reason":"https://example.test/private"}),
            None
        )
        .is_none()
    );
}
#[test]
fn finite_scope_trace_accepts_signed_geometry_and_open_coverage() {
    assert!(
        encode(
            "discovery",
            "observe",
            "info",
            json!({"shortcode":"Candidate"}),
            json!({
                "phase":"grid_membership","reason":"tile_geometry","geometry_mask":4,
                "anchor_width":24000,"anchor_height":32000,"image_left_delta":-25,"detail_capped":0,
            }),
            None
        )
        .is_some()
    );
    assert!(encode("discovery","end","info",json!({}),json!({
            "phase":"response","coverage_closed":false,"unresolved_count":2,"outcome":"incomplete",
        }),None).is_some());
    assert!(
        encode(
            "discovery",
            "observe",
            "info",
            json!({}),
            json!({"image_left_delta":-1_000_000_001i64}),
            None
        )
        .is_none()
    );
    assert!(
        encode(
            "discovery",
            "observe",
            "info",
            json!({}),
            json!({"raw_geometry":"private"}),
            None
        )
        .is_none()
    );
}
#[test]
fn canonical_trace_contract_rejects_private_and_untyped_values() {
    let good = encode(
        "carousel",
        "decision",
        "warning",
        json!({"shortcode":"FixtureOne","slide":2}),
        json!({"signature_equal":true,"reason":"unchanged_slide"}),
        Some(Duration::from_millis(15)),
    )
    .unwrap();
    assert!(good.len() < 8192);
    let value: Value = serde_json::from_slice(&good).unwrap();
    assert_eq!(value["duration_ms"], 15);
    for (stage, facts) in [
        (
            "discovery",
            json!({"mode":"bootstrap","profile_total":274,"scope_total":257,"observed_count":254}),
        ),
        (
            "discovery",
            json!({"phase":"grid_membership","reason":"wrapper_path","wrapper_depth":2,"wrapper_children":2,"sibling_kind":"empty_div"}),
        ),
        (
            "hash",
            json!({"operation":"calculate_hashes","hash_count":3,"hash_algorithms":"sha256_sha512_blake3","byte_size":123}),
        ),
        (
            "navigation",
            json!({"phase":"publication","resolver_stage":"preclose_article_moved","resolver_popup_code":1}),
        ),
        (
            "navigation",
            json!({"phase":"canonical_readiness","reason":"membership_main_missing"}),
        ),
        (
            "navigation",
            json!({"phase":"canonical_readiness","reason":"membership_metadata_missing"}),
        ),
        (
            "navigation",
            json!({"phase":"canonical_readiness","reason":"membership_marker_missing"}),
        ),
        (
            "navigation",
            json!({"phase":"canonical_readiness","reason":"membership_error_surface"}),
        ),
        (
            "navigation",
            json!({"phase":"anchor_search","mode":"profile_link","outcome":"exhausted",
                    "anchor_result":"not_found","search_stop":"bottom","search_scrolls":48,
                    "search_direction":"down","direction_reversed":true,"profile_reloaded":true,
                    "start_scroll_y":0,"start_grid_height":600,"end_scroll_y":999999999400u64,
                    "end_grid_height":1000000000000u64}),
        ),
        (
            "analysis",
            json!({"decision":"uncertain","weak_count":1,"error_count":0,"integrity_verified":true}),
        ),
        (
            "carousel",
            json!({"signature_equal":true,"raw_signature_equal":false,"phase":"carousel_revalidation"}),
        ),
        (
            "carousel",
            json!({"phase":"carousel_revalidation", "expected_signature_valid":true,
                    "actual_signature_valid":true, "expected_strong_count":0,
                    "actual_strong_count":0, "expected_fallback_count":2,
                    "actual_fallback_count":2, "expected_blob_count":1,
                    "actual_blob_count":1, "strong_match_count":0,
                    "fallback_match_count":1, "identity_match_count":1,
                    "expected_source_class":"fallback_only", "actual_source_class":"fallback_only"}),
        ),
    ] {
        assert!(encode(stage, "observe", "info", json!({}), facts, None).is_some());
    }
    for facts in [
        json!({"signature":"PRIVATE"}),
        json!({"reason":"https://PRIVATE"}),
        json!({"phase":"canonical_readiness","reason":"membership_main_missing PRIVATE_MEMBERSHIP_CANARY"}),
        json!({"resolver_stage":"PRIVATE_RESOLVER_CANARY"}),
        json!({"resolver_popup_code":100}),
        json!({"resolver_popup_code":"1"}),
        json!({"anchor_result":"raw_dom"}),
        json!({"search_stop":"https://PRIVATE"}),
        json!({"search_direction":"left"}),
        json!({"search_scrolls":1000001}),
        json!({"start_scroll_y":-1}),
        json!({"end_grid_height":1000000000001u64}),
        json!({"profile_reloaded":1}),
        json!({"byte_size":"123"}),
        json!({"next":1}),
        json!({"http_status":99}),
        json!({"sibling_kind":"untyped_dom"}),
        json!({"candidate_slot":3}),
        json!({"expected_signature_valid":1}),
        json!({"actual_blob_count":65537}),
        json!({"strong_match_count":-1}),
        json!({"expected_source_class":"blob:https://PRIVATE"}),
    ] {
        assert!(encode("carousel", "observe", "info", json!({}), facts, None).is_none());
    }
    for context in [
        json!({"token":"PRIVATE"}),
        json!({"profile":"https://PRIVATE"}),
        json!({"slide":0}),
        json!({"campaign_id":"bad"}),
    ] {
        assert!(encode("carousel", "observe", "info", context, json!({}), None).is_none());
    }
}
#[tokio::test]
async fn bounded_auxiliary_backpressure_never_uses_primary_transport() {
    let (output, _unread) = std::os::unix::net::UnixStream::pair().unwrap();
    let sink = TraceSink::from_descriptor(output.into()).unwrap();
    for _ in 0..5000 {
        sink.emit(
            "carousel",
            "observe",
            "info",
            json!({}),
            json!({"next":true}),
            None,
        );
    }
    assert!(sink.dropped.load(Ordering::Relaxed) > 0);
    assert_eq!(sink.regular.max_capacity(), 128);
    assert_eq!(sink.failures.max_capacity(), 16);
}
#[tokio::test]
async fn trace_context_is_correlated_and_post_change_clears_old_slide() {
    use tokio::io::AsyncBufReadExt;
    let (output, input) = std::os::unix::net::UnixStream::pair().unwrap();
    input.set_nonblocking(true).unwrap();
    let sink = TraceSink::from_descriptor(output.into()).unwrap();
    let id = uuid::Uuid::new_v4();
    sink.context(json!({"campaign_id":id,"job_id":id,"run_id":id,"profile":"fixture"}));
    sink.post("First", Some(2));
    sink.emit(
        "carousel",
        "observe",
        "info",
        json!({}),
        json!({"signature_equal":true,"raw_signature_equal":false}),
        None,
    );
    sink.post("Second", None);
    sink.emit(
        "carousel",
        "observe",
        "info",
        json!({}),
        json!({"next":false}),
        None,
    );
    let next_campaign = uuid::Uuid::new_v4();
    sink.context(json!({"campaign_id":next_campaign}));
    sink.emit(
        "server",
        "begin",
        "info",
        json!({}),
        json!({"operation":"job.claim"}),
        None,
    );
    let mut reader = tokio::io::BufReader::new(tokio::net::UnixStream::from_std(input).unwrap());
    let mut lines = Vec::new();
    for _ in 0..3 {
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(1), reader.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        lines.push(serde_json::from_str::<Value>(&line).unwrap());
    }
    assert_eq!(lines[0]["context"]["campaign_id"], id.to_string());
    assert_eq!(lines[0]["context"]["slide"], 2);
    assert_eq!(lines[1]["context"]["shortcode"], "Second");
    assert!(lines[1]["context"].get("slide").is_none());
    assert!(lines[0]["facts"].get("signature").is_none());
    assert_eq!(lines[2]["context"], json!({"campaign_id":next_campaign}));
    assert_eq!(lines[2]["facts"]["operation"], "job.claim");
}
#[tokio::test]
async fn truncated_auxiliary_record_is_separated_from_the_next_valid_record() {
    use tokio::io::AsyncBufReadExt;
    let (output, input) = std::os::unix::net::UnixStream::pair().unwrap();
    output.set_nonblocking(true).unwrap();
    input.set_nonblocking(true).unwrap();
    let output = AsyncFd::new(OwnedFd::from(output)).unwrap();
    write(output.get_ref(), b"{\"v\":1,\"type\":\"trace\"").unwrap();
    let line = encode(
        "carousel",
        "fail",
        "warning",
        json!({}),
        json!({"reason":"unchanged_slide"}),
        None,
    )
    .unwrap();
    let mut truncated = true;
    assert!(write_auxiliary(&output, &line, &mut truncated).await);
    assert!(!truncated);
    let mut reader = tokio::io::BufReader::new(tokio::net::UnixStream::from_std(input).unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).await.unwrap();
    assert!(serde_json::from_str::<Value>(&first).is_err());
    let mut second = String::new();
    reader.read_line(&mut second).await.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&second).unwrap()["facts"]["reason"],
        "unchanged_slide"
    );
}
