//! A job that gets newer rules.
use super::*;

fn processing_upgrade_checkpoint() -> (
    tempfile::TempDir,
    Journal,
    ProcessingUpgradeExpectation,
    Value,
) {
    let (root, journal, identity) = failed_checkpoint();
    journal
        .transaction(true, |state| {
            state.campaign.as_mut().unwrap().processing_model_manifest =
                muselens_core::photos::media::HISTORICAL_MODEL_MANIFEST.into();
            Ok(())
        })
        .unwrap();
    let campaign = journal.state().unwrap().campaign.unwrap();
    let job = campaign.job.unwrap();
    let policy = muselens_core::photos::media::AnalysisPolicy::create_person_only(
        muselens_core::photos::media::PersonFilter::default(),
    )
    .unwrap();
    let expected = ProcessingUpgradeExpectation {
        job_id: job.job_id,
        request: ProcessingUpgradeRequest {
            campaign_id: identity.campaign_id,
            previous_run_id: job.run_id,
            previous_model_manifest_sha256: campaign.processing_model_manifest,
            model_manifest_sha256: policy.model_manifest_sha256.clone(),
            capabilities: json!({"client_processing_contracts":[1],"analysis_policy_contracts":[2],
            "content_hashes":["sha256","sha512","blake3"],"model_manifests":[policy.model_manifest_sha256],
            "analysis_providers":["onnx_cpu"]}),
        },
    };
    let response = json!({"campaign_id":identity.campaign_id,"job_id":job.job_id,"previous_run_id":job.run_id,
        "previous_configuration_sha256":"a".repeat(64),"configuration_sha256":"b".repeat(64),
        "previous_policy_sha256":"c".repeat(64),"policy":policy,
        "previous_model_manifest_sha256":expected.request.previous_model_manifest_sha256,
        "model_manifest_sha256":expected.request.model_manifest_sha256,"configuration_revision_id":2,"upgraded_job_count":1});
    (root, journal, expected, response)
}

#[test]
fn processing_upgrade_ack_atomically_preserves_campaign_job_and_replays_after_restart() {
    let (_root, journal, expected, response) = processing_upgrade_checkpoint();
    let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
    let receipt = expected.receipt().unwrap();
    let key = journal
        .bound_key(
            expected.request.previous_run_id,
            "job.processing_upgrade",
            &receipt,
            Some(&binding),
        )
        .unwrap();
    let reopened = Journal::open(journal.path.clone()).unwrap();
    assert_eq!(
        reopened
            .bound_key(
                expected.request.previous_run_id,
                "job.processing_upgrade",
                &receipt,
                Some(&binding)
            )
            .unwrap(),
        key
    );
    assert_eq!(
        reopened
            .state()
            .unwrap()
            .campaign
            .unwrap()
            .processing_model_manifest,
        expected.request.previous_model_manifest_sha256
    );
    reopened
        .commit_processing_upgrade(&expected, response.clone())
        .unwrap();
    let after = Journal::existing(&journal.path).unwrap();
    let campaign = after.campaign.unwrap();
    assert_eq!(campaign.campaign_id, expected.request.campaign_id);
    assert_eq!(campaign.job.as_ref().unwrap().job_id, expected.job_id);
    assert_eq!(
        campaign.job.as_ref().unwrap().run_id,
        expected.request.previous_run_id
    );
    assert_eq!(
        campaign.processing_model_manifest,
        expected.request.model_manifest_sha256
    );
    assert_eq!(
        serde_json::to_value(campaign.processing_upgrade.unwrap()).unwrap(),
        response
    );
    assert!(after.records.is_empty());
    reopened
        .commit_processing_upgrade(&expected, response)
        .unwrap();
    assert!(reopened.state().unwrap().records.is_empty());
}

#[test]
fn processing_upgrade_refuses_unbound_or_foreign_ack_without_changing_recovery() {
    let (_root, journal, expected, response) = processing_upgrade_checkpoint();
    assert!(
        journal
            .commit_processing_upgrade(&expected, response.clone())
            .is_err()
    );
    let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
    journal
        .bound_key(
            expected.request.previous_run_id,
            "job.processing_upgrade",
            &expected.receipt().unwrap(),
            Some(&binding),
        )
        .unwrap();
    let before = fs::read(&journal.path).unwrap();
    for field in ["campaign_id", "job_id", "previous_run_id"] {
        let mut foreign = response.clone();
        foreign[field] = json!(Uuid::new_v4());
        assert!(
            journal
                .commit_processing_upgrade(&expected, foreign)
                .is_err()
        );
        assert_eq!(fs::read(&journal.path).unwrap(), before);
    }
    let mut wrong_policy = response;
    wrong_policy["policy"]["person_filter"]["confidence_threshold"] = json!(0.9);
    assert!(
        journal
            .commit_processing_upgrade(&expected, wrong_policy)
            .is_err()
    );
    assert_eq!(fs::read(&journal.path).unwrap(), before);
    let mut changed = expected.body().unwrap();
    changed["capabilities"]["analysis_providers"] = json!(["onnx_cuda"]);
    assert!(
        binding
            .validate_dispatch(
                &format!("/api/v1/jobs/{}/processing-upgrade", expected.job_id),
                &changed,
                &expected.receipt().unwrap()
            )
            .is_err()
    );
}
