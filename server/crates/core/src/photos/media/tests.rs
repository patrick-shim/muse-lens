use super::*;
use serde_json::json;

fn identity() -> ByteIdentity {
    ByteIdentity {
        byte_size: 1,
        sha256: "a".repeat(64),
        sha512: "b".repeat(128),
        blake3: "c".repeat(64),
    }
}
fn analysis(
    policy: &AnalysisPolicy,
    decision: AnalysisDecision,
    had_error: bool,
) -> AnalysisResult {
    AnalysisResult {
        decision,
        had_error,
        policy_sha256: policy.policy_sha256.clone(),
        model_manifest_sha256: policy.model_manifest_sha256.clone(),
        analyzer_version: policy.analyzer_version.clone(),
        decision_policy_version: policy.decision_policy_version.clone(),
        runtime_provider: "opencv_cpu".into(),
        runtime_versions: json!({}),
        evidence: json!({}),
        wanted: false,
    }
}
#[test]
fn identities_reject_oversize_uppercase_and_missing_fields() {
    assert!(identity().validate().is_ok());
    let mut value = identity();
    value.byte_size = MAX_IMAGE_BYTES + 1;
    assert!(value.validate().is_err());
    value = identity();
    value.sha256 = "A".repeat(64);
    assert!(value.validate().is_err());
    assert!(serde_json::from_value::<ByteIdentity>(json!({"byte_size":1})).is_err());
    let mut value = serde_json::to_value(identity()).unwrap();
    value["unexpected"] = json!(true);
    assert!(serde_json::from_value::<ByteIdentity>(value).is_err());
}
#[test]
fn policy_digest_and_retention_are_bound_to_current_report() {
    let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    assert!(policy.validate().is_ok());
    assert!(policy.validate_supported().is_err());
    assert_eq!(
        retention_decision(&analysis(&policy, AnalysisDecision::Human, false), &policy).unwrap(),
        (true, "human_kept")
    );
    assert_eq!(
        retention_decision(
            &analysis(&policy, AnalysisDecision::NoHuman, false),
            &policy
        )
        .unwrap(),
        (false, "non_human_filtered")
    );
    // The owner chose it. A report without that is written as it always was.
    let mut chosen = analysis(&policy, AnalysisDecision::NoHuman, false);
    assert!(serde_json::to_value(&chosen).unwrap()["wanted"].is_null());
    chosen.wanted = true;
    assert_eq!(
        retention_decision(&chosen, &policy).unwrap(),
        (true, "owner_kept")
    );
    assert!(
        analysis(&policy, AnalysisDecision::NoHuman, true)
            .validate()
            .is_err()
    );
    let mut changed = policy.clone();
    changed.human_filter.as_mut().unwrap().enabled = false;
    assert!(changed.validate().is_err());
}
#[test]
fn nested_secret_evidence_is_rejected() {
    let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    let mut report = analysis(&policy, AnalysisDecision::Human, false);
    report.evidence = json!({"nested":[{"access-token":"hidden"}]});
    assert!(report.validate().is_err());
}
#[test]
fn analysis_evidence_rejects_late_text_secrets_and_camel_case_credentials() {
    let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    for evidence in [
        json!({"nested":[{"detail":format!("{} token=synthetic-secret","x".repeat(4001))}]}),
        json!({"nested":{"accessToken":"synthetic-secret"}}),
        json!({"nested":{"detail":"Bearer x"}}),
    ] {
        let mut report = analysis(&policy, AnalysisDecision::Human, false);
        report.evidence = evidence.clone();
        assert!(report.validate().is_err());
        report.evidence = json!({});
        report.runtime_versions = evidence;
        assert!(report.validate().is_err());
    }
}
#[test]
fn heic_heif_verification_accepts_only_valid_family_triples_and_preserves_report_digest() {
    let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    let mut metadata = VerifiedImageMetadata {
        byte_identity: identity(),
        detected_mime_type: "image/heif".into(),
        image_format: "HEIF".into(),
        pixel_width: 2,
        pixel_height: 3,
        display_width: 2,
        display_height: 3,
        color_mode: "RGB".into(),
        bits_per_channel: Some(8),
        has_alpha: false,
        frame_count: 1,
        is_animated: false,
        exif_orientation: None,
        exif_present: false,
        exif_sha256: None,
        icc_profile_sha256: None,
        file_mtime_ns: 1,
        metadata_extractor: "synthetic-domain-fixture".into(),
        metadata_extractor_version: "1".into(),
        metadata_error: None,
        file_suffix: ".heif".into(),
    };
    let mut report = ProcessingReport {
        report_id: Uuid::new_v4().to_string(),
        byte_identity: identity(),
        metadata: ImageMetadata {
            width: 2,
            height: 3,
            format: "HEIC".into(),
            mime_type: "image/heic".into(),
            file_suffix: ".heic".into(),
        },
        analysis: analysis(&policy, AnalysisDecision::Human, false),
    };
    let raw_report = report.clone();
    let raw_metadata = metadata.clone();
    let outcome = verified_outcome(&report, &policy, &metadata).unwrap();
    assert_eq!(outcome.detection["report_sha256"], report.sha256().unwrap());
    assert_eq!(report, raw_report);
    assert_eq!(metadata, raw_metadata);
    report.metadata = ImageMetadata {
        width: 2,
        height: 3,
        format: "HEIF".into(),
        mime_type: "image/heif".into(),
        file_suffix: ".heif".into(),
    };
    metadata.image_format = "HEIC".into();
    metadata.detected_mime_type = "image/heic".into();
    metadata.file_suffix = ".heic".into();
    assert!(verified_outcome(&report, &policy, &metadata).is_ok());
    metadata.file_suffix = ".heif".into();
    assert!(verified_outcome(&report, &policy, &metadata).is_err());
    metadata.image_format = "AVIF".into();
    metadata.detected_mime_type = "image/avif".into();
    metadata.file_suffix = ".avif".into();
    assert!(verified_outcome(&report, &policy, &metadata).is_err());
    metadata = raw_metadata;
    metadata.pixel_width = 3;
    assert!(verified_outcome(&report, &policy, &metadata).is_err());
}
#[test]
fn retained_receipt_needs_report_and_archive_binding() {
    let mut receipt = AssetReceiptSnapshot {
        contract_version: 1,
        receipt_id: Uuid::new_v4().to_string(),
        job_id: Uuid::new_v4().to_string(),
        asset_id: 1,
        state: ReceiptState::Retained,
        action: ReceiptAction::Complete,
        byte_identity: identity(),
        report_id: None,
        upload_id: None,
        verified_file_version_id: None,
        verification_origin: None,
        replayed: false,
    };
    assert!(receipt.validate().is_err());
    receipt.report_id = Some(Uuid::new_v4().to_string());
    receipt.verified_file_version_id = Some(1);
    receipt.verification_origin = Some("archive_file".into());
    assert!(receipt.validate().is_ok());
}
#[test]
fn detection_projection_preserves_reports_and_declares_only_its_requested_provenance() {
    let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    let report = ProcessingReport {
        report_id: Uuid::new_v4().to_string(),
        byte_identity: identity(),
        metadata: ImageMetadata {
            width: 1,
            height: 1,
            format: "PNG".into(),
            mime_type: "image/png".into(),
            file_suffix: ".png".into(),
        },
        analysis: analysis(&policy, AnalysisDecision::Human, false),
    };
    let original = report.clone();
    let digest = report.sha256().unwrap();
    for provenance in [
        DetectionProvenance::ClientReported,
        DetectionProvenance::StagedFile,
        DetectionProvenance::ArchiveFile,
    ] {
        let document = detection_document(&report, provenance).unwrap();
        assert_eq!(document["verification_origin"], provenance.as_str());
        assert_eq!(document["report_sha256"], digest);
        assert_eq!(document["report_id"], report.report_id);
        assert_eq!(
            document.get("server_byte_verification").is_some(),
            provenance != DetectionProvenance::ClientReported
        );
        assert_eq!(report, original);
    }
}
