//! Posts that are left out, and the answers to that.
use super::{seal::post_seal_fixture, *};

#[test]
fn membership_ignore_unknown_ack_preserves_exact_receipt_without_membership_promotion() {
    let (root, journal, job, _, _) = post_seal_fixture();
    let binding = ReceiptBinding::AcquisitionSkip(AcquisitionSkipExpectation {
        shortcode: "Registered".into(),
    });
    let mut body = crate::server::lease::lease_body(&job);
    body["stage"] = json!("membership");
    body["reason"] = json!("membership_unverified");
    body["attempts"] = json!(1);
    let request = envelope(job.job_id, Some("Registered"), None, &body).unwrap();
    let key = journal
        .bound_key(job.run_id, "post.skip", &request, Some(&binding))
        .unwrap();
    drop(journal);
    let reopened = Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
    let records = reopened.state().unwrap().records;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].request_id, key);
    assert!(records[0].response_binding == Some(binding.clone()));
    assert!(
        binding
            .validate_response(
                &json!({"post_id":1,"shortcode":"Other","state":"acquisition_skipped"})
            )
            .is_err()
    );
    assert_eq!(reopened.state().unwrap().records.len(), 1);
    binding
        .validate_response(
            &json!({"post_id":1,"shortcode":"Registered","state":"acquisition_skipped"}),
        )
        .unwrap();
    reopened.complete(key).unwrap();
    assert!(reopened.state().unwrap().records.is_empty());
}

#[test]
fn acquisition_skip_recovery_preserves_exact_identity_and_unknown_acknowledgments() {
    let (root, journal, job, _, _) = post_seal_fixture();
    let binding = ReceiptBinding::AcquisitionSkip(AcquisitionSkipExpectation {
        shortcode: "FailedPost".into(),
    });
    let mut body = crate::server::lease::lease_body(&job);
    body["stage"] = json!("carousel");
    body["reason"] = json!("carousel_incomplete");
    body["attempts"] = json!(1);
    let request = envelope(job.job_id, Some("FailedPost"), None, &body).unwrap();
    let path = format!("/api/v1/jobs/{}/posts/FailedPost/skip", job.job_id);
    binding.validate_dispatch(&path, &body, &request).unwrap();
    let key = journal
        .bound_key(job.run_id, "post.skip", &request, Some(&binding))
        .unwrap();
    drop(journal);
    let reopened = Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
    let records = reopened.state().unwrap().records;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].request_id, key);
    assert!(records[0].response_binding == Some(binding.clone()));
    let response = json!({"post_id":1,"shortcode":"FailedPost","state":"acquisition_skipped"});
    binding.validate_response(&response).unwrap();
    for invalid in [
        json!({"post_id":1,"shortcode":"AnotherPost","state":"acquisition_skipped"}),
        json!({"post_id":1,"shortcode":"FailedPost","state":"deferred_error"}),
    ] {
        assert!(binding.validate_response(&invalid).is_err());
    }
    assert!(
        binding
            .validate_dispatch(&path.replace("FailedPost", "Other"), &body, &request)
            .is_err()
    );
    body["attempts"] = json!(0);
    assert!(binding.validate_dispatch(&path, &body, &request).is_err());
    assert_eq!(reopened.state().unwrap().records.len(), 1);
    reopened.complete(key).unwrap();
    assert!(reopened.state().unwrap().records.is_empty());
}

#[test]
fn ownership_skip_acknowledgment_binds_the_exact_defer() {
    let job = ActiveJob {
        job_id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        lease_expires_at: String::new(),
        resolution_intent: None,
    };
    let binding = ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
        shortcode: "Known".to_owned(),
    });
    let mut body = json!({
        "run_id":job.run_id, "lease_token":"01234567890123456789012345678901",
        "fence_generation":1, "stage":"ownership", "reason":"ownership_unverified"
    });
    let path = format!("/api/v1/jobs/{}/posts/Known/defer", job.job_id);
    let request = envelope(job.job_id, Some("Known"), None, &body).unwrap();
    binding.validate_dispatch(&path, &body, &request).unwrap();
    binding.validate_request(&request, &job).unwrap();
    assert!(
        binding
            .validate_dispatch(&path.replace("Known", "Other"), &body, &request)
            .is_err()
    );
    body["reason"] = json!("navigation_failed");
    assert!(binding.validate_dispatch(&path, &body, &request).is_err());
    let mut response = json!({"post_id":1,"shortcode":"Known","state":"ownership_skipped"});
    binding.validate_response(&response).unwrap();
    response["state"] = json!("deferred_error");
    assert!(binding.validate_response(&response).is_err());
    response["state"] = json!("ownership_skipped");
    response["shortcode"] = json!("Other");
    assert!(binding.validate_response(&response).is_err());
}
