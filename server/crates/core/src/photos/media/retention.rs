//! Whether a photo is kept, and what its verified file has to match.
use super::*;
use crate::base::refusals::Refusal;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifiedImageMetadata {
    #[serde(flatten)]
    pub byte_identity: ByteIdentity,
    pub detected_mime_type: String,
    pub image_format: String,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub display_width: u32,
    pub display_height: u32,
    pub color_mode: String,
    pub bits_per_channel: Option<u8>,
    pub has_alpha: bool,
    pub frame_count: u32,
    pub is_animated: bool,
    pub exif_orientation: Option<u8>,
    pub exif_present: bool,
    pub exif_sha256: Option<String>,
    pub icc_profile_sha256: Option<String>,
    pub file_mtime_ns: i64,
    pub metadata_extractor: String,
    pub metadata_extractor_version: String,
    pub metadata_error: Option<String>,
    pub file_suffix: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetentionOutcome {
    pub retained: bool,
    pub decision: AnalysisDecision,
    pub action: String,
    pub detection: Value,
}
/// The requested history representation. Building a document does not establish
/// byte or archive proof; only the verification workflow can persist that fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectionProvenance {
    ClientReported,
    StagedFile,
    ArchiveFile,
}
impl DetectionProvenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClientReported => "client_reported",
            Self::StagedFile => "staged_file",
            Self::ArchiveFile => "archive_file",
        }
    }
}
/// One projection for history persistence and prospective storage admission.
/// The immutable report and its digest are never rewritten or truncated.
pub fn detection_document(
    report: &ProcessingReport,
    provenance: DetectionProvenance,
) -> Result<Value> {
    report.validate()?;
    let mut detection = serde_json::to_value(&report.analysis)
        .map_err(|_| Error::invalid("Analysis cannot be serialized."))?;
    let object = detection
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Analysis must be an object."))?;
    for (name, value) in [
        ("analysis_origin", Value::from(CLIENT_EXECUTION)),
        ("report_id", Value::from(report.report_id.clone())),
        ("report_sha256", Value::from(report.sha256()?)),
        ("verification_origin", Value::from(provenance.as_str())),
    ] {
        object.insert(name.into(), value);
    }
    if provenance != DetectionProvenance::ClientReported {
        object.insert(
            "server_byte_verification".into(),
            Value::from("sha256_sha512_blake3"),
        );
    }
    Ok(detection)
}
pub fn retention_decision(
    analysis: &AnalysisResult,
    policy: &AnalysisPolicy,
) -> Result<(bool, &'static str)> {
    analysis.validate_policy(policy)?;
    if analysis.wanted {
        return Ok((true, "owner_kept"));
    }
    if policy.contract_version == 2 {
        if analysis.had_error || analysis.decision == AnalysisDecision::Uncertain {
            return Err(Error::refused(
                Refusal::ReportUnsure,
                "Person analysis must succeed before acceptance; retry or defer this photo.",
            ));
        }
        return Ok(match analysis.decision {
            AnalysisDecision::Human => (true, "human_kept"),
            _ => (false, "non_human_filtered"),
        });
    }
    if policy.contract_version == 3 {
        return match (analysis.decision, analysis.had_error) {
            (AnalysisDecision::Human, false) => Ok((true, "human_kept")),
            (AnalysisDecision::Uncertain, false) => Ok((true, "uncertain_kept")),
            // The detector works for other photos and could not judge this one.
            (AnalysisDecision::Uncertain, true) => Ok((true, "detector_error_kept")),
            (AnalysisDecision::NoHuman, _) => Ok((false, "non_human_filtered")),
            (AnalysisDecision::Human, true) => Err(Error::refused(
                Refusal::ReportDiffers,
                "A failed person analysis cannot report a person.",
            )),
        };
    }
    let filter = policy
        .human_filter
        .as_ref()
        .ok_or_else(|| Error::invalid("Historical analysis settings are missing."))?;
    Ok(if !filter.enabled {
        (true, "uncertain_kept")
    } else if analysis.had_error {
        (true, "detector_error_kept")
    } else {
        match analysis.decision {
            AnalysisDecision::Human => (true, "human_kept"),
            AnalysisDecision::NoHuman => (false, "non_human_filtered"),
            AnalysisDecision::Uncertain => match filter.uncertain_policy.as_str() {
                "filter" => (false, "uncertain_filtered"),
                "review" => (true, "uncertain_review_kept"),
                _ => (true, "uncertain_kept"),
            },
        }
    })
}
pub fn verify_report(
    report: &ProcessingReport,
    policy: &AnalysisPolicy,
    identity: &ByteIdentity,
) -> Result<()> {
    report.validate()?;
    report.analysis.validate_policy(policy)?;
    let provider_matches = if policy.contract_version == 1 {
        report.analysis.runtime_provider == "opencv_cpu"
    } else {
        let filter = policy.person_settings()?;
        ["onnx_cpu", "onnx_cuda", "onnx_coreml"]
            .contains(&report.analysis.runtime_provider.as_str())
            && (filter.device != "cpu" || report.analysis.runtime_provider == "onnx_cpu")
    };
    if !provider_matches || &report.byte_identity != identity {
        return Err(Error::refused(
            Refusal::ReportDiffers,
            "Client report does not match the approved provider or byte identity.",
        ));
    }
    if u64::from(report.metadata.width) * u64::from(report.metadata.height)
        > policy.max_decode_pixels()
    {
        return Err(Error::refused(
            Refusal::PhotoTooLarge,
            "Client image exceeds the pinned pixel bound.",
        ));
    }
    Ok(())
}
pub fn verified_outcome(
    report: &ProcessingReport,
    policy: &AnalysisPolicy,
    metadata: &VerifiedImageMetadata,
) -> Result<RetentionOutcome> {
    verify_report(report, policy, &metadata.byte_identity)?;
    let suffix_matches = report.metadata.file_suffix == metadata.file_suffix
        || (metadata.image_format == "JPEG"
            && [".jpg", ".jpeg"].contains(&report.metadata.file_suffix.as_str()));
    let exact_format = report.metadata.format == metadata.image_format
        && report.metadata.mime_type == metadata.detected_mime_type
        && suffix_matches;
    let hevc_family = |format: &str, mime: &str, suffix: &str| {
        matches!(
            (format, mime, suffix),
            ("HEIC", "image/heic", ".heic") | ("HEIF", "image/heif", ".heif")
        )
    };
    let family_equivalent = hevc_family(
        &report.metadata.format,
        &report.metadata.mime_type,
        &report.metadata.file_suffix,
    ) && hevc_family(
        &metadata.image_format,
        &metadata.detected_mime_type,
        &metadata.file_suffix,
    );
    if report.metadata.width != metadata.pixel_width
        || report.metadata.height != metadata.pixel_height
        || !(exact_format || family_equivalent)
    {
        return Err(Error::refused(
            Refusal::ReportDiffers,
            "Client metadata does not match independently verified image bytes.",
        ));
    }
    let (retained, action) = retention_decision(&report.analysis, policy)?;
    let detection = detection_document(report, DetectionProvenance::StagedFile)?;
    Ok(RetentionOutcome {
        retained,
        decision: if policy.analysis_enabled() {
            report.analysis.decision
        } else {
            AnalysisDecision::Uncertain
        },
        action: action.into(),
        detection,
    })
}
