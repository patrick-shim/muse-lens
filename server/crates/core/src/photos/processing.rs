//! Pure immutable analysis acceptance plans used inside fenced persistence.
use crate::{
    Error, Result,
    base::refusals::Refusal,
    photos::media::{
        AnalysisPolicy, AssetDescriptor, AssetKind, ByteIdentity, ProcessingReport, ReceiptState,
        retention_decision, verify_report,
    },
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseContext {
    pub job_id: Uuid,
    pub agent_id: Uuid,
    pub run_id: Uuid,
    pub lease_token: String,
    pub fence_generation: i64,
}
impl LeaseContext {
    pub fn request_identity(&self) -> serde_json::Value {
        serde_json::json!({"job_id":self.job_id,"run_id":self.run_id,"lease_token":self.lease_token,"fence_generation":self.fence_generation})
    }
}
pub struct ReceiptFacts {
    pub byte_identity: ByteIdentity,
    pub declared_mime: String,
    pub state: ReceiptState,
    pub report_id: Option<String>,
}
pub struct AnalysisAcceptance {
    pub retained: bool,
    pub action: &'static str,
    pub next_state: ReceiptState,
    pub verification_origin: Option<&'static str>,
}
pub fn plan_preflight(
    descriptor: &AssetDescriptor,
    identity: &ByteIdentity,
) -> Result<ReceiptState> {
    descriptor.validate()?;
    identity.validate()?;
    if descriptor.kind != AssetKind::Photo
        || descriptor.declared_byte_size != Some(identity.byte_size)
    {
        return Err(Error::refused(
            Refusal::PhotoBytesDiffer,
            "Preflight requires matching photo bytes.",
        ));
    }
    Ok(ReceiptState::AwaitingAnalysis)
}
pub fn plan_analysis(
    policy: &AnalysisPolicy,
    report: &ProcessingReport,
    receipt: &ReceiptFacts,
) -> Result<AnalysisAcceptance> {
    verify_report(report, policy, &receipt.byte_identity)?;
    if report.metadata.mime_type != receipt.declared_mime
        && !(["image/heic", "image/heif"].contains(&report.metadata.mime_type.as_str())
            && ["image/heic", "image/heif"].contains(&receipt.declared_mime.as_str()))
    {
        return Err(Error::refused(
            Refusal::ReportDiffers,
            "Analysis image type conflicts with the declared media.",
        ));
    }
    if receipt
        .report_id
        .as_ref()
        .is_some_and(|id| *id != report.report_id)
    {
        return Err(Error::refused(
            Refusal::ReportDiffers,
            "Receipt already has a different accepted report.",
        ));
    }
    if matches!(
        receipt.state,
        ReceiptState::Quarantined | ReceiptState::DeferredError
    ) {
        return Err(Error::refused(
            Refusal::PhotoSetAside,
            "A failed receipt requires explicit recovery before accepting analysis.",
        ));
    }
    let (retained, action) = retention_decision(&report.analysis, policy)?;
    Ok(AnalysisAcceptance {
        retained,
        action,
        next_state: if retained {
            ReceiptState::VerifyingExisting
        } else {
            ReceiptState::Filtered
        },
        verification_origin: if retained {
            None
        } else {
            Some("client_reported")
        },
    })
}

/// Claims must advertise the exact approved hash/provider/model contract.
pub fn validate_capabilities(value: &serde_json::Value, policy: &AnalysisPolicy) -> Result<()> {
    let versions = value["client_processing_contracts"]
        .as_array()
        .ok_or_else(|| {
            Error::refused(
                Refusal::DetectorDiffers,
                "Client processing capabilities are required.",
            )
        })?;
    if versions.is_empty()
        || versions.len() > 16
        || !versions.iter().any(|v| v.as_u64() == Some(1))
        || versions
            .iter()
            .any(|v| v.as_u64().is_none_or(|n| !(1..=1000).contains(&n)))
        || versions
            .iter()
            .enumerate()
            .any(|(i, v)| versions[..i].contains(v))
    {
        return Err(Error::refused(
            Refusal::DetectorDiffers,
            "Client processing contract versions are invalid.",
        ));
    }
    let hashes = value["content_hashes"].as_array().ok_or_else(|| {
        Error::refused(
            Refusal::DetectorDiffers,
            "Client content hashes are required.",
        )
    })?;
    if hashes.len() != 3
        || ["sha256", "sha512", "blake3"]
            .iter()
            .any(|name| !hashes.iter().any(|v| v.as_str() == Some(name)))
    {
        return Err(Error::refused(
            Refusal::DetectorDiffers,
            "The exact triple-hash capability profile is required.",
        ));
    }
    let manifests = value["model_manifests"].as_array().ok_or_else(|| {
        Error::refused(
            Refusal::DetectorDiffers,
            "Client model manifests are required.",
        )
    })?;
    if manifests.is_empty()
        || manifests.len() > 16
        || !manifests
            .iter()
            .any(|v| v.as_str() == Some(&policy.model_manifest_sha256))
        || manifests.iter().any(|v| {
            v.as_str().is_none_or(|s| {
                s.len() != 64
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        })
        || manifests
            .iter()
            .enumerate()
            .any(|(i, v)| manifests[..i].contains(v))
    {
        return Err(Error::refused(
            Refusal::DetectorDiffers,
            "Client model manifest capabilities are invalid.",
        ));
    }
    let provider_valid = if policy.contract_version == 1 {
        value["analysis_providers"] == serde_json::json!(["opencv_cpu"])
    } else {
        let settings = policy.person_settings()?;
        value["analysis_policy_contracts"]
            .as_array()
            .is_some_and(|versions| {
                (1..=16).contains(&versions.len())
                    && versions
                        .iter()
                        .any(|version| version.as_u64() == Some(u64::from(policy.contract_version)))
                    && versions
                        .iter()
                        .all(|version| version.as_u64().is_some_and(|n| (1..=1000).contains(&n)))
                    && versions
                        .iter()
                        .enumerate()
                        .all(|(index, version)| !versions[..index].contains(version))
            })
            && value["analysis_providers"]
                .as_array()
                .is_some_and(|providers| {
                    (1..=3).contains(&providers.len())
                        && providers.iter().all(|provider| {
                            provider.as_str().is_some_and(|name| {
                                ["onnx_cpu", "onnx_cuda", "onnx_coreml"].contains(&name)
                            })
                        })
                        && providers
                            .iter()
                            .enumerate()
                            .all(|(index, provider)| !providers[..index].contains(provider))
                        && (settings.device != "cpu"
                            || providers.iter().any(|provider| provider == "onnx_cpu"))
                })
    };
    if !provider_valid {
        return Err(Error::invalid(
            "The approved local analysis provider is required.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::media::{AnalysisDecision, AnalysisResult, HumanFilter, ImageMetadata};
    use serde_json::json;

    #[test]
    fn analysis_receipts_accept_only_valid_hevc_family_aliases() {
        let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
        let identity = ByteIdentity {
            byte_size: 1,
            sha256: "a".repeat(64),
            sha512: "b".repeat(128),
            blake3: "c".repeat(64),
        };
        let mut report = ProcessingReport {
            report_id: Uuid::new_v4().to_string(),
            byte_identity: identity.clone(),
            metadata: ImageMetadata {
                width: 1,
                height: 1,
                format: "HEIC".into(),
                mime_type: "image/heic".into(),
                file_suffix: ".heic".into(),
            },
            analysis: AnalysisResult {
                decision: AnalysisDecision::Uncertain,
                had_error: false,
                policy_sha256: policy.policy_sha256.clone(),
                model_manifest_sha256: policy.model_manifest_sha256.clone(),
                analyzer_version: policy.analyzer_version.clone(),
                decision_policy_version: policy.decision_policy_version.clone(),
                runtime_provider: "opencv_cpu".into(),
                runtime_versions: json!({}),
                evidence: json!({}),
                wanted: false,
            },
        };
        let mut receipt = ReceiptFacts {
            byte_identity: identity,
            declared_mime: "image/heif".into(),
            state: ReceiptState::AwaitingAnalysis,
            report_id: None,
        };
        let original_digest = report.sha256().unwrap();
        assert!(plan_analysis(&policy, &report, &receipt).is_ok());
        assert_eq!(original_digest, report.sha256().unwrap());
        receipt.declared_mime = "image/avif".into();
        assert!(plan_analysis(&policy, &report, &receipt).is_err());
        receipt.declared_mime = "image/heif".into();
        report.metadata.file_suffix = ".heif".into();
        assert!(plan_analysis(&policy, &report, &receipt).is_err());
    }
}

#[cfg(test)]
mod person_capability_tests {
    use super::*;
    use crate::photos::media::{AnalysisPolicy, PersonFilter};
    #[test]
    fn an_app_gets_the_policy_for_uncertain_photos_only_when_it_knows_it() {
        let policy = AnalysisPolicy::create_with_uncertain(PersonFilter {
            uncertain_threshold: Some(0.2),
            ..PersonFilter::default()
        })
        .unwrap();
        let mut capabilities = serde_json::json!({"client_processing_contracts":[1],"analysis_policy_contracts":[2],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[policy.model_manifest_sha256],"analysis_providers":["onnx_cpu"]});
        assert!(validate_capabilities(&capabilities, &policy).is_err());
        capabilities["analysis_policy_contracts"] = serde_json::json!([2, 3]);
        validate_capabilities(&capabilities, &policy).unwrap();
    }
    #[test]
    fn supported_acceleration_and_cpu_policy_are_distinct_from_actual_report_provider() {
        let policy = AnalysisPolicy::create_person_only(PersonFilter {
            device: "cpu".into(),
            ..PersonFilter::default()
        })
        .unwrap();
        let mut capabilities = serde_json::json!({"client_processing_contracts":[1],"analysis_policy_contracts":[2],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[policy.model_manifest_sha256],"analysis_providers":["onnx_coreml","onnx_cpu"]});
        validate_capabilities(&capabilities, &policy).unwrap();
        for providers in [
            serde_json::json!(["onnx_coreml"]),
            serde_json::json!(["onnx_cpu", "onnx_cpu"]),
            serde_json::json!(["opencv_cpu"]),
        ] {
            capabilities["analysis_providers"] = providers;
            assert!(validate_capabilities(&capabilities, &policy).is_err());
        }
    }
}
