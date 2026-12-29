use super::*;
fn report(
    policy: &AnalysisPolicy,
    decision: AnalysisDecision,
    error: bool,
    provider: &str,
) -> ProcessingReport {
    ProcessingReport {
        report_id: Uuid::new_v4().to_string(),
        byte_identity: ByteIdentity {
            byte_size: 1,
            sha256: "a".repeat(64),
            sha512: "b".repeat(128),
            blake3: "c".repeat(64),
        },
        metadata: ImageMetadata {
            width: 1,
            height: 1,
            format: "PNG".into(),
            mime_type: "image/png".into(),
            file_suffix: ".png".into(),
        },
        analysis: AnalysisResult {
            decision,
            had_error: error,
            policy_sha256: policy.policy_sha256.clone(),
            model_manifest_sha256: policy.model_manifest_sha256.clone(),
            analyzer_version: policy.analyzer_version.clone(),
            decision_policy_version: policy.decision_policy_version.clone(),
            runtime_provider: provider.into(),
            runtime_versions: serde_json::json!({}),
            evidence: serde_json::json!({}),
            wanted: false,
        },
    }
}
#[test]
fn person_policy_only_retains_successful_person_and_binds_actual_provider() {
    let policy = AnalysisPolicy::create_person_only(PersonFilter::default()).unwrap();
    for provider in ["onnx_cpu", "onnx_cuda", "onnx_coreml"] {
        let human = report(&policy, AnalysisDecision::Human, false, provider);
        verify_report(&human, &policy, &human.byte_identity).unwrap();
        assert_eq!(
            retention_decision(&human.analysis, &policy).unwrap(),
            (true, "human_kept")
        );
    }
    let negative = report(&policy, AnalysisDecision::NoHuman, false, "onnx_cpu");
    assert_eq!(
        retention_decision(&negative.analysis, &policy).unwrap(),
        (false, "non_human_filtered")
    );
    for (decision, error) in [
        (AnalysisDecision::Uncertain, false),
        (AnalysisDecision::Uncertain, true),
        (AnalysisDecision::Human, true),
    ] {
        assert!(
            retention_decision(
                &report(&policy, decision, error, "onnx_cpu").analysis,
                &policy
            )
            .is_err()
        );
    }
    let wrong = report(&policy, AnalysisDecision::Human, false, "opencv_cpu");
    assert!(verify_report(&wrong, &policy, &wrong.byte_identity).is_err());
    let cpu = AnalysisPolicy::create_person_only(PersonFilter {
        device: "cpu".into(),
        ..PersonFilter::default()
    })
    .unwrap();
    let wrong = report(&cpu, AnalysisDecision::Human, false, "onnx_cuda");
    assert!(verify_report(&wrong, &cpu, &wrong.byte_identity).is_err());
}
#[test]
fn the_policy_for_uncertain_photos_also_saves_them() {
    let filter = PersonFilter {
        uncertain_threshold: Some(0.2),
        ..PersonFilter::default()
    };
    let policy = AnalysisPolicy::create_with_uncertain(filter.clone()).unwrap();
    policy.validate_supported().unwrap();
    use AnalysisDecision::{Human, NoHuman, Uncertain};
    for (decision, had_error, expected) in [
        (Human, false, Some((true, "human_kept"))),
        (Uncertain, false, Some((true, "uncertain_kept"))),
        (Uncertain, true, Some((true, "detector_error_kept"))),
        (NoHuman, false, Some((false, "non_human_filtered"))),
        (Human, true, None),
    ] {
        let report = report(&policy, decision, had_error, "onnx_cpu");
        verify_report(&report, &policy, &report.byte_identity).unwrap();
        assert_eq!(retention_decision(&report.analysis, &policy).ok(), expected);
    }
    // The reports of one policy never count under the other one.
    let strict = AnalysisPolicy::create_person_only(PersonFilter::default()).unwrap();
    let report = report(&policy, Uncertain, false, "onnx_cpu");
    assert!(retention_decision(&report.analysis, &strict).is_err());
    // Each policy has exactly its own values, and the lower one is lower.
    assert!(AnalysisPolicy::create_person_only(filter.clone()).is_err());
    assert!(AnalysisPolicy::create_with_uncertain(PersonFilter::default()).is_err());
    for lower in [0.0, 0.4, 0.9, f64::NAN] {
        let filter = PersonFilter {
            uncertain_threshold: Some(lower),
            ..filter.clone()
        };
        assert!(AnalysisPolicy::create_with_uncertain(filter).is_err());
    }
    let strict = serde_json::to_value(strict).unwrap();
    assert!(strict["person_filter"].get("uncertain_threshold").is_none());
}
#[test]
fn historical_policy_serialization_remains_unextended_and_readable() {
    let historical = AnalysisPolicy::create(HumanFilter::default()).unwrap();
    let value = serde_json::to_value(&historical).unwrap();
    assert!(!value.as_object().unwrap().contains_key("person_filter"));
    assert_eq!(value["contract_version"], 1);
    assert_eq!(value["model_manifest_sha256"], HISTORICAL_MODEL_MANIFEST);
    let decoded: AnalysisPolicy = serde_json::from_value(value.clone()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), value);
    assert!(historical.validate_supported().is_err());
    let report = report(&historical, AnalysisDecision::Uncertain, true, "opencv_cpu");
    assert_eq!(
        retention_decision(&report.analysis, &historical).unwrap(),
        (true, "detector_error_kept")
    );
}
