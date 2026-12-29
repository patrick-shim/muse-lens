//! A post that is closed.
use super::*;

pub(super) fn post_seal_fixture() -> (
    tempfile::TempDir,
    Journal,
    muselens_core::contracts::jobs::ClaimResponse,
    Value,
    ReceiptBinding,
) {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let journal = Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
    let job = crate::test_http::claim(Uuid::new_v4());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let mut body = crate::server::lease::lease_body(&job);
    body["slides"] =
        json!([{"slide_index":1,"stable_key":"instagram:ExpectedPost:0001","kind":"photo"}]);
    let request = envelope(job.job_id, Some("ExpectedPost"), None, &body).unwrap();
    let binding = ReceiptBinding::PostSeal(PostSealExpectation {
        post_id: 91,
        shortcode: "ExpectedPost".into(),
        expected_assets: 1,
    });
    (root, journal, job, request, binding)
}

#[test]
fn post_seal_context_is_atomic_private_metadata_and_existing_keys_require_exact_context() {
    let (_root, journal, job, request, binding) = post_seal_fixture();
    let original = std::fs::read(&journal.path).unwrap();
    assert!(journal.key(job.run_id, "post.seal", &request).is_err());
    assert_eq!(std::fs::read(&journal.path).unwrap(), original);
    let key = journal
        .bound_key(job.run_id, "post.seal", &request, Some(&binding))
        .unwrap();
    assert_eq!(
        journal
            .bound_key(job.run_id, "post.seal", &request, Some(&binding))
            .unwrap(),
        key
    );
    let original = std::fs::read(&journal.path).unwrap();
    let conflicting = ReceiptBinding::PostSeal(PostSealExpectation {
        post_id: 92,
        shortcode: "ExpectedPost".into(),
        expected_assets: 1,
    });
    assert!(
        journal
            .bound_key(job.run_id, "post.seal", &request, Some(&conflicting))
            .is_err()
    );
    assert_eq!(std::fs::read(&journal.path).unwrap(), original);
    let encoded = String::from_utf8(original).unwrap();
    assert!(
        !encoded.contains(&job.lease_token)
            && !encoded.contains("slides")
            && !encoded.contains("lease_token")
    );
    let state = parse_state(encoded.as_bytes()).unwrap();
    assert!(state.records[0].response_binding.as_ref() == Some(&binding));
    assert_eq!(
        state.records[0].request_sha256,
        digest("post.seal", &request).unwrap()
    );
    assert_eq!(state.records[0].run_identity, job.run_id);
}

#[test]
fn post_seal_context_must_match_canonical_envelope_contiguous_slides_and_current_job() {
    let (_root, journal, job, request, binding) = post_seal_fixture();
    let original = std::fs::read(&journal.path).unwrap();
    for case in 0..8 {
        let mut changed = request.clone();
        match case {
            0 => changed["job_id"] = json!(Uuid::new_v4()),
            1 => changed["run_id"] = json!(Uuid::new_v4()),
            2 => changed["shortcode"] = json!("AnotherPost"),
            3 => changed["slides"] = json!([]),
            4 => changed["slides"][0]["stable_key"] = json!("instagram:AnotherPost:0001"),
            5 => changed["slides"][0]["slide_index"] = json!(2),
            6 => changed["slides"][0]["kind"] = json!("unknown"),
            _ => changed["unexpected"] = json!(true),
        }
        assert!(
            journal
                .bound_key(job.run_id, "post.seal", &changed, Some(&binding))
                .is_err()
        );
        assert_eq!(std::fs::read(&journal.path).unwrap(), original);
    }
    for expected in [
        PostSealExpectation {
            post_id: 0,
            shortcode: "ExpectedPost".into(),
            expected_assets: 1,
        },
        PostSealExpectation {
            post_id: 91,
            shortcode: "ExpectedPost".into(),
            expected_assets: 2,
        },
        PostSealExpectation {
            post_id: 91,
            shortcode: "bad/route".into(),
            expected_assets: 1,
        },
    ] {
        assert!(
            journal
                .bound_key(
                    job.run_id,
                    "post.seal",
                    &request,
                    Some(&ReceiptBinding::PostSeal(expected))
                )
                .is_err()
        );
        assert_eq!(std::fs::read(&journal.path).unwrap(), original);
    }
    assert!(
        journal
            .bound_key(job.run_id, "post.resume", &request, Some(&binding))
            .is_err()
    );
}

#[test]
fn post_seal_reader_requires_closed_valid_context_without_changing_other_record_shapes() {
    let (_root, journal, job, request, binding) = post_seal_fixture();
    journal
        .bound_key(job.run_id, "post.seal", &request, Some(&binding))
        .unwrap();
    let original = serde_json::to_value(journal.state().unwrap()).unwrap();
    for case in 0..7 {
        let mut value = original.clone();
        match case {
            0 => {
                value["records"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("response_binding");
            }
            1 => value["records"][0]["response_binding"] = Value::Null,
            2 => value["records"][0]["response_binding"]["expected"]["post_id"] = json!(0),
            3 => value["records"][0]["response_binding"]["expected"]["extra"] = json!(true),
            4 => value["records"][0]["response_binding"]["extra"] = json!(true),
            5 => value["records"][0]["response_binding"]["expected"]["expected_assets"] = json!(0),
            _ => value["records"][0]["operation"] = json!("post.resume"),
        }
        assert!(parse_state(&serde_json::to_vec(&value).unwrap()).is_err());
    }
    let record = &journal.state().unwrap().records[0];
    journal.complete(record.request_id).unwrap();
    journal.key(job.run_id, "post.resume", &request).unwrap();
    let encoded = serde_json::to_value(journal.state().unwrap()).unwrap();
    assert_eq!(encoded["records"][0].as_object().unwrap().len(), 5);
    assert!(encoded["records"][0].get("response_binding").is_none());
    assert!(parse_state(&serde_json::to_vec(&encoded).unwrap()).is_ok());
}
