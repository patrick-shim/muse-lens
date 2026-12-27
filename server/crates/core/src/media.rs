//! Client media contracts and pure archive verification plans.
//!
//! Reported analysis is an observation. Only a separately verified file binding
//! establishes retained storage; no type here opens a file or a database.
use chrono::{DateTime, SecondsFormat, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{Error, Result, canonical};

pub const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_PERSON_DECODE_PIXELS: u64 = 80_000_000;
pub const MAX_EVIDENCE_BYTES: usize = 64 * 1024;
pub const MAX_CAROUSEL_ASSETS: u32 = 10_000;
pub const APPROVED_MODEL_MANIFEST: &str =
    "404d0f22e8c3369653e9f4b51cfc70a0516197f6f9b5608e14bc0740a904b5ec";
pub const ANALYZER_VERSION: &str = "native-yolo11-person-v2";
pub const DECISION_POLICY_VERSION: &str = "person-only-confidence-v2";
pub const UNCERTAIN_DECISION_POLICY_VERSION: &str = "person-or-uncertain-confidence-v3";
pub const HISTORICAL_MODEL_MANIFEST: &str =
    "9ca302fb3a47e0fcb771758fb0cfa24c188278686a1bdccb39463a7e91d26e85";
const HISTORICAL_ANALYZER_VERSION: &str = "native-human-ensemble-v1";
const HISTORICAL_DECISION_POLICY_VERSION: &str = "native-conservative-corroboration-v1";
pub const CLIENT_EXECUTION: &str = "client_analysis_v1";

fn text(value: &str, maximum: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.len() <= maximum
        && !value.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}')
}
fn digest(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ByteIdentity {
    pub byte_size: u64,
    pub sha256: String,
    pub sha512: String,
    pub blake3: String,
}
impl ByteIdentity {
    pub fn validate(&self) -> Result<()> {
        if !(1..=MAX_IMAGE_BYTES).contains(&self.byte_size)
            || !digest(&self.sha256, 64)
            || !digest(&self.sha512, 128)
            || !digest(&self.blake3, 64)
        {
            return Err(Error::invalid("Invalid bounded image byte identity."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Photo,
    Video,
}
impl AssetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisDecision {
    Human,
    NoHuman,
    Uncertain,
}
impl AnalysisDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::NoHuman => "no_human",
            Self::Uncertain => "uncertain",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub mime_type: String,
    pub file_suffix: String,
}
impl ImageMetadata {
    pub fn validate(&self) -> Result<()> {
        let accepted = match self.format.as_str() {
            "JPEG" => {
                self.mime_type == "image/jpeg"
                    && [".jpg", ".jpeg"].contains(&self.file_suffix.as_str())
            }
            "PNG" => self.mime_type == "image/png" && self.file_suffix == ".png",
            "WEBP" => self.mime_type == "image/webp" && self.file_suffix == ".webp",
            "AVIF" => self.mime_type == "image/avif" && self.file_suffix == ".avif",
            "HEIC" => self.mime_type == "image/heic" && self.file_suffix == ".heic",
            "HEIF" => self.mime_type == "image/heif" && self.file_suffix == ".heif",
            _ => false,
        };
        if !(1..=1_000_000_000).contains(&self.width)
            || !(1..=1_000_000_000).contains(&self.height)
            || !accepted
        {
            return Err(Error::invalid(
                "Image dimensions, format, MIME and suffix disagree.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanFilter {
    pub enabled: bool,
    pub uncertain_policy: String,
    pub person_threshold: f64,
    pub person_weak_threshold: f64,
    pub face_threshold: f64,
    pub face_weak_threshold: f64,
    pub palm_threshold: f64,
    pub palm_weak_threshold: f64,
    pub segmentation_threshold: f64,
    pub segmentation_weak_threshold: f64,
    pub max_decode_pixels: u64,
    pub device: String,
}
impl HumanFilter {
    pub fn validate(&self) -> Result<()> {
        if !["keep", "filter", "review"].contains(&self.uncertain_policy.as_str())
            || !["auto", "cpu"].contains(&self.device.as_str())
            || !(1..=1_000_000_000).contains(&self.max_decode_pixels)
        {
            return Err(Error::invalid("Invalid human-analysis policy."));
        }
        for (strong, weak) in [
            (self.person_threshold, self.person_weak_threshold),
            (self.face_threshold, self.face_weak_threshold),
            (self.palm_threshold, self.palm_weak_threshold),
            (
                self.segmentation_threshold,
                self.segmentation_weak_threshold,
            ),
        ] {
            if !(strong.is_finite()
                && weak.is_finite()
                && 0.0 < weak
                && weak < strong
                && strong <= 1.0)
            {
                return Err(Error::invalid("Invalid human-analysis threshold ordering."));
            }
        }
        Ok(())
    }
}
impl Default for HumanFilter {
    fn default() -> Self {
        Self {
            enabled: true,
            uncertain_policy: "keep".into(),
            person_threshold: 0.4,
            person_weak_threshold: 0.3,
            face_threshold: 0.7,
            face_weak_threshold: 0.5,
            palm_threshold: 0.65,
            palm_weak_threshold: 0.35,
            segmentation_threshold: 0.05,
            segmentation_weak_threshold: 0.025,
            max_decode_pixels: 80_000_000,
            device: "auto".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonFilter {
    /// Policy 2: from which score a photo is saved. Policy 3: from which score it certainly
    /// shows a person.
    pub confidence_threshold: f64,
    /// Policy 3 only: from which score a photo is saved. Below the other value it is saved
    /// as uncertain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_threshold: Option<f64>,
    pub device: String,
    pub max_decode_pixels: u64,
}
impl Default for PersonFilter {
    fn default() -> Self {
        Self {
            confidence_threshold: 0.4,
            uncertain_threshold: None,
            device: "auto".into(),
            max_decode_pixels: 80_000_000,
        }
    }
}
impl PersonFilter {
    pub fn validate(&self) -> Result<()> {
        if !(self.confidence_threshold.is_finite()
            && 0.0 < self.confidence_threshold
            && self.confidence_threshold <= 1.0
            && self
                .uncertain_threshold
                .is_none_or(|lower| 0.0 < lower && lower < self.confidence_threshold)
            && ["auto", "cpu"].contains(&self.device.as_str())
            && (1..=MAX_PERSON_DECODE_PIXELS).contains(&self.max_decode_pixels))
        {
            return Err(Error::invalid("Person-analysis settings are invalid."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisPolicy {
    pub contract_version: u32,
    pub policy_sha256: String,
    pub model_manifest_sha256: String,
    pub analyzer_version: String,
    pub decision_policy_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_filter: Option<HumanFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_filter: Option<PersonFilter>,
}
impl AnalysisPolicy {
    pub fn create(human_filter: HumanFilter) -> Result<Self> {
        human_filter.validate()?;
        let mut result = Self {
            contract_version: 1,
            policy_sha256: String::new(),
            model_manifest_sha256: HISTORICAL_MODEL_MANIFEST.into(),
            analyzer_version: HISTORICAL_ANALYZER_VERSION.into(),
            decision_policy_version: HISTORICAL_DECISION_POLICY_VERSION.into(),
            human_filter: Some(human_filter),
            person_filter: None,
        };
        result.policy_sha256 = result.digest()?;
        Ok(result)
    }
    pub fn create_person_only(person_filter: PersonFilter) -> Result<Self> {
        if person_filter.uncertain_threshold.is_some() {
            return Err(Error::invalid(
                "Person-only analysis has one confidence value.",
            ));
        }
        Self::create_person(2, DECISION_POLICY_VERSION, person_filter)
    }
    /// Policy 3: also save photos that are uncertain. Active only after the owner chose the
    /// lower value.
    pub fn create_with_uncertain(person_filter: PersonFilter) -> Result<Self> {
        if person_filter.uncertain_threshold.is_none() {
            return Err(Error::invalid("The lower confidence value is required."));
        }
        Self::create_person(3, UNCERTAIN_DECISION_POLICY_VERSION, person_filter)
    }
    fn create_person(
        contract_version: u32,
        decision_policy_version: &str,
        person_filter: PersonFilter,
    ) -> Result<Self> {
        person_filter.validate()?;
        let mut result = Self {
            contract_version,
            policy_sha256: String::new(),
            model_manifest_sha256: APPROVED_MODEL_MANIFEST.into(),
            analyzer_version: ANALYZER_VERSION.into(),
            decision_policy_version: decision_policy_version.into(),
            human_filter: None,
            person_filter: Some(person_filter),
        };
        result.policy_sha256 = result.digest()?;
        Ok(result)
    }
    /// The settings of a policy whose reports the server accepts.
    pub fn person_settings(&self) -> Result<&PersonFilter> {
        self.validate_supported()?;
        self.person_filter
            .as_ref()
            .ok_or_else(|| Error::invalid("Person-analysis settings are required."))
    }
    pub fn max_decode_pixels(&self) -> u64 {
        self.person_filter
            .as_ref()
            .map(|filter| filter.max_decode_pixels)
            .or_else(|| {
                self.human_filter
                    .as_ref()
                    .map(|filter| filter.max_decode_pixels)
            })
            .unwrap_or(0)
    }
    pub fn analysis_enabled(&self) -> bool {
        self.contract_version >= 2
            || self
                .human_filter
                .as_ref()
                .is_some_and(|filter| filter.enabled)
    }
    pub fn historical_uncertain_policy(&self) -> &str {
        self.human_filter
            .as_ref()
            .map(|filter| filter.uncertain_policy.as_str())
            .unwrap_or("filter")
    }
    fn digest(&self) -> Result<String> {
        let mut body = serde_json::to_value(self)
            .map_err(|_| Error::invalid("Policy is not serializable."))?;
        body.as_object_mut()
            .ok_or_else(|| Error::invalid("Invalid analysis policy."))?
            .remove("policy_sha256");
        canonical::sha256(&body)
    }
    pub fn validate(&self) -> Result<()> {
        match (
            self.contract_version,
            &self.human_filter,
            &self.person_filter,
        ) {
            (1, Some(filter), None) => filter.validate()?,
            (2, None, Some(filter)) if filter.uncertain_threshold.is_none() => {
                filter.validate()?;
            }
            (3, None, Some(filter)) if filter.uncertain_threshold.is_some() => {
                filter.validate()?;
            }
            _ => {
                return Err(Error::invalid(
                    "Analysis policy version and settings disagree.",
                ));
            }
        }
        if !digest(&self.policy_sha256, 64)
            || !digest(&self.model_manifest_sha256, 64)
            || !text(&self.analyzer_version, 256)
            || !text(&self.decision_policy_version, 256)
            || self.digest()? != self.policy_sha256
        {
            return Err(Error::invalid(
                "Analysis policy identity or digest is invalid.",
            ));
        }
        Ok(())
    }
    /// A policy that the shared detector carries out and whose reports the server takes. Which
    /// one is used is decided by the active configuration.
    pub fn validate_supported(&self) -> Result<()> {
        self.validate()?;
        if ![
            (2, DECISION_POLICY_VERSION),
            (3, UNCERTAIN_DECISION_POLICY_VERSION),
        ]
        .contains(&(self.contract_version, &self.decision_policy_version))
            || self.model_manifest_sha256 != APPROVED_MODEL_MANIFEST
            || self.analyzer_version != ANALYZER_VERSION
        {
            return Err(Error::conflict(
                "Analysis policy is unsupported by the approved client provider.",
            ));
        }
        Ok(())
    }
}

fn validate_evidence(value: &Value, depth: usize) -> Result<()> {
    if depth > 20 {
        return Err(Error::invalid(
            "JSON evidence nesting exceeds the contract limit.",
        ));
    }
    match value {
        Value::Object(values) => {
            if values.len() > 4096 {
                return Err(Error::invalid(
                    "JSON evidence object exceeds the contract limit.",
                ));
            }
            for (key, item) in values {
                if !text(key, 128) {
                    return Err(Error::invalid("Invalid JSON evidence key."));
                }
                let normalized = key.to_lowercase().replace('-', "_");
                if [
                    "password",
                    "cookie",
                    "cookies",
                    "authorization",
                    "access_token",
                    "refresh_token",
                    "token",
                    "source_url",
                    "signed_url",
                    "local_path",
                    "dsn",
                    "postgres_dsn",
                    "database_url",
                    "credentials",
                ]
                .contains(&normalized.as_str())
                {
                    return Err(Error::invalid("Secret-bearing evidence is forbidden."));
                }
                validate_evidence(item, depth + 1)?;
            }
        }
        Value::Array(values) => {
            if values.len() > 4096 {
                return Err(Error::invalid(
                    "JSON evidence array exceeds the contract limit.",
                ));
            }
            for item in values {
                validate_evidence(item, depth + 1)?;
            }
        }
        Value::String(value) if value.len() > MAX_EVIDENCE_BYTES => {
            return Err(Error::invalid(
                "JSON evidence text exceeds the contract limit.",
            ));
        }
        Value::Number(number) if number.as_f64().is_none_or(|v| !v.is_finite()) => {
            return Err(Error::invalid("JSON evidence number is not finite."));
        }
        _ => (),
    }
    Ok(())
}
fn evidence_object(value: &Value) -> Result<()> {
    if !value.is_object() {
        return Err(Error::invalid("Analysis evidence must be an object."));
    }
    crate::security::reject_sensitive_json(value)?;
    validate_evidence(value, 0)?;
    if canonical::to_string(value)?.len() > MAX_EVIDENCE_BYTES {
        return Err(Error::invalid("Analysis evidence exceeds its byte limit."));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisResult {
    pub decision: AnalysisDecision,
    pub had_error: bool,
    pub policy_sha256: String,
    pub model_manifest_sha256: String,
    pub analyzer_version: String,
    pub decision_policy_version: String,
    pub runtime_provider: String,
    pub runtime_versions: Value,
    pub evidence: Value,
}
impl AnalysisResult {
    pub fn validate(&self) -> Result<()> {
        if (self.had_error && self.decision == AnalysisDecision::NoHuman)
            || !digest(&self.policy_sha256, 64)
            || !digest(&self.model_manifest_sha256, 64)
            || !text(&self.analyzer_version, 256)
            || !text(&self.decision_policy_version, 256)
            || !text(&self.runtime_provider, 256)
        {
            return Err(Error::invalid("Analysis observation is invalid."));
        }
        evidence_object(&self.runtime_versions)?;
        evidence_object(&self.evidence)
    }
    pub fn validate_policy(&self, policy: &AnalysisPolicy) -> Result<()> {
        self.validate()?;
        policy.validate()?;
        if self.policy_sha256 != policy.policy_sha256
            || self.model_manifest_sha256 != policy.model_manifest_sha256
            || self.analyzer_version != policy.analyzer_version
            || self.decision_policy_version != policy.decision_policy_version
        {
            return Err(Error::conflict(
                "Analysis report does not match its pinned policy.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessingReport {
    pub report_id: String,
    pub byte_identity: ByteIdentity,
    pub metadata: ImageMetadata,
    pub analysis: AnalysisResult,
}
impl ProcessingReport {
    pub fn validate(&self) -> Result<()> {
        if !canonical_uuid(&self.report_id) {
            return Err(Error::invalid("Invalid report identifier."));
        }
        self.byte_identity.validate()?;
        self.metadata.validate()?;
        self.analysis.validate()
    }
    pub fn sha256(&self) -> Result<String> {
        self.validate()?;
        canonical::sha256(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetDescriptor {
    pub post_shortcode: String,
    pub slide_index: u32,
    pub stable_key: String,
    pub provider_media_id: Option<String>,
    pub kind: AssetKind,
    pub declared_byte_size: Option<u64>,
    pub declared_content_type: Option<String>,
    pub file_suffix: Option<String>,
    pub source_url_sha256: Option<String>,
    pub source_host: Option<String>,
    pub source_path: Option<String>,
    pub observed_at: String,
    pub carousel_complete: bool,
    pub expected_assets: Option<u32>,
}
impl AssetDescriptor {
    pub fn validate(&self) -> Result<()> {
        if self.post_shortcode.is_empty()
            || self.post_shortcode.len() > 64
            || !self
                .post_shortcode
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || !text(&self.stable_key, 512)
            || !self
                .stable_key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
            || !(1..=MAX_CAROUSEL_ASSETS).contains(&self.slide_index)
        {
            return Err(Error::invalid("Invalid media descriptor identity."));
        }
        if self
            .provider_media_id
            .as_ref()
            .is_some_and(|v| !text(v, 512))
        {
            return Err(Error::invalid("Invalid provider media identifier."));
        }
        match self.kind {
            AssetKind::Photo => {
                if self
                    .declared_byte_size
                    .is_none_or(|v| !(1..=MAX_IMAGE_BYTES).contains(&v))
                {
                    return Err(Error::invalid("Invalid declared photo byte size."));
                }
                let mime = self
                    .declared_content_type
                    .as_deref()
                    .ok_or_else(|| Error::invalid("Missing photo MIME type."))?;
                if !text(mime, 255)
                    || !mime.strip_prefix("image/").is_some_and(|suffix| {
                        !suffix.is_empty()
                            && suffix
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c))
                    })
                {
                    return Err(Error::invalid("Invalid photo MIME type."));
                }
            }
            AssetKind::Video
                if self.declared_byte_size.is_some() || self.declared_content_type.is_some() =>
            {
                return Err(Error::invalid("Video byte declaration must be null."));
            }
            AssetKind::Video => (),
        }
        if self.file_suffix.as_deref().is_some_and(|value| {
            !value.strip_prefix('.').is_some_and(|tail| {
                !tail.is_empty()
                    && tail.len() <= 16
                    && tail.bytes().all(|c| c.is_ascii_alphanumeric())
            })
        }) {
            return Err(Error::invalid("Invalid media file suffix."));
        }
        if self
            .source_url_sha256
            .as_ref()
            .is_some_and(|v| !digest(v, 64))
        {
            return Err(Error::invalid("Invalid source URL digest."));
        }
        if let Some(host) = &self.source_host
            && (!text(host, 255)
                || host.to_lowercase() != *host
                || host.contains(['/', '\\', '@', '?', '#'])
                || url::Url::parse(&format!("https://{host}"))
                    .ok()
                    .is_none_or(|u| u.host().is_none()))
        {
            return Err(Error::invalid("Invalid media source host."));
        }
        if self
            .source_path
            .as_deref()
            .is_some_and(|v| !text(v, 4096) || !v.starts_with('/') || v.contains(['?', '#']))
        {
            return Err(Error::invalid("Invalid media source path."));
        }
        if !text(&self.observed_at, 64) || DateTime::parse_from_rfc3339(&self.observed_at).is_err()
        {
            return Err(Error::invalid("Observation time must be timezone aware."));
        }
        if self.carousel_complete != self.expected_assets.is_some()
            || self
                .expected_assets
                .is_some_and(|v| !(1..=MAX_CAROUSEL_ASSETS).contains(&v) || self.slide_index > v)
        {
            return Err(Error::invalid(
                "Carousel closure and expected count disagree.",
            ));
        }
        Ok(())
    }
    pub fn normalized(mut self) -> Result<Self> {
        self.validate()?;
        let parsed = DateTime::parse_from_rfc3339(&self.observed_at)
            .map_err(|_| Error::invalid("Invalid observation timestamp."))?
            .with_timezone(&Utc);
        let truncated = parsed
            .with_nanosecond(parsed.timestamp_subsec_micros() * 1000)
            .ok_or_else(|| Error::invalid("Invalid observation timestamp."))?;
        self.observed_at = truncated.to_rfc3339_opts(
            if truncated.timestamp_subsec_micros() == 0 {
                SecondsFormat::Secs
            } else {
                SecondsFormat::Micros
            },
            true,
        );
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptState {
    AwaitingAnalysis,
    AwaitingUpload,
    VerifyingExisting,
    Publishing,
    Retained,
    Filtered,
    DeferredError,
    Quarantined,
}
impl ReceiptState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AwaitingAnalysis => "awaiting_analysis",
            Self::AwaitingUpload => "awaiting_upload",
            Self::VerifyingExisting => "verifying_existing",
            Self::Publishing => "publishing",
            Self::Retained => "retained",
            Self::Filtered => "filtered",
            Self::DeferredError => "deferred_error",
            Self::Quarantined => "quarantined",
        }
    }
    pub fn action(self) -> ReceiptAction {
        match self {
            Self::AwaitingAnalysis => ReceiptAction::Analyze,
            Self::AwaitingUpload => ReceiptAction::Upload,
            Self::Retained | Self::Filtered => ReceiptAction::Complete,
            _ => ReceiptAction::Wait,
        }
    }
    pub fn needs_report(self) -> bool {
        !matches!(
            self,
            Self::AwaitingAnalysis | Self::DeferredError | Self::Quarantined
        )
    }
}
impl TryFrom<&str> for ReceiptState {
    type Error = Error;
    fn try_from(value: &str) -> Result<Self> {
        match value {
            "awaiting_analysis" => Ok(Self::AwaitingAnalysis),
            "awaiting_upload" => Ok(Self::AwaitingUpload),
            "verifying_existing" => Ok(Self::VerifyingExisting),
            "publishing" => Ok(Self::Publishing),
            "retained" => Ok(Self::Retained),
            "filtered" => Ok(Self::Filtered),
            "deferred_error" => Ok(Self::DeferredError),
            "quarantined" => Ok(Self::Quarantined),
            _ => Err(Error::conflict("Stored receipt state is invalid.")),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptAction {
    Analyze,
    Upload,
    Wait,
    Complete,
}
impl ReceiptAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Analyze => "analyze",
            Self::Upload => "upload",
            Self::Wait => "wait",
            Self::Complete => "complete",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetReceiptSnapshot {
    pub contract_version: u32,
    pub receipt_id: String,
    pub job_id: String,
    pub asset_id: u64,
    pub state: ReceiptState,
    pub action: ReceiptAction,
    pub byte_identity: ByteIdentity,
    pub report_id: Option<String>,
    pub upload_id: Option<String>,
    pub verified_file_version_id: Option<u64>,
    pub verification_origin: Option<String>,
    pub replayed: bool,
}
impl AssetReceiptSnapshot {
    pub fn validate(&self) -> Result<()> {
        self.byte_identity.validate()?;
        if self.contract_version != 1
            || !canonical_uuid(&self.receipt_id)
            || !canonical_uuid(&self.job_id)
            || self.asset_id == 0
            || self.asset_id > i64::MAX as u64
            || self.action != self.state.action()
            || self
                .report_id
                .as_deref()
                .is_some_and(|v| !canonical_uuid(v))
            || self
                .upload_id
                .as_deref()
                .is_some_and(|v| !canonical_uuid(v))
            || self
                .verified_file_version_id
                .is_some_and(|v| v == 0 || v > i64::MAX as u64)
            || self
                .verification_origin
                .as_deref()
                .is_some_and(|v| !text(v, 128))
            || (self.state.needs_report() && self.report_id.is_none())
            || (self.state == ReceiptState::Retained
                && (self.verified_file_version_id.is_none() || self.verification_origin.is_none()))
        {
            return Err(Error::invalid(
                "Receipt state, action and immutable proof disagree.",
            ));
        }
        Ok(())
    }
}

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
    if policy.contract_version == 2 {
        if analysis.had_error || analysis.decision == AnalysisDecision::Uncertain {
            return Err(Error::conflict(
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
            (AnalysisDecision::Human, true) => Err(Error::conflict(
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
        return Err(Error::conflict(
            "Client report does not match the approved provider or byte identity.",
        ));
    }
    if u64::from(report.metadata.width) * u64::from(report.metadata.height)
        > policy.max_decode_pixels()
    {
        return Err(Error::conflict(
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
        return Err(Error::conflict(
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

/// Context pinned to one fenced worker attempt. Secret lease material has no Debug implementation.
#[derive(Clone)]
pub struct MediaWorkScope {
    pub task_id: Uuid,
    pub receipt_id: Uuid,
    pub job_id: Uuid,
    pub worker_id: Uuid,
    pub fence_generation: i64,
    pub lease_token: String,
    pub profile_id: i64,
    pub asset_id: i64,
    pub username: String,
    pub folder: String,
    pub shortcode: String,
    pub publication_calendar_date: Option<String>,
    pub slide_index: i32,
    pub stable_key: String,
    pub source_host: Option<String>,
    pub source_path: Option<String>,
    pub source_url_sha256: Option<String>,
    pub response_content_type: String,
    pub observed_at: String,
    pub byte_identity: ByteIdentity,
    pub resolved_config: Value,
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub accepted_client_report: ProcessingReport,
    pub analysis_policy: AnalysisPolicy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreparedResult {
    pub metadata: VerifiedImageMetadata,
    pub detection: Value,
    pub retained: bool,
    pub decision: AnalysisDecision,
    pub action: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPublication {
    pub filename: String,
    pub state: String,
}
#[derive(Clone)]
pub struct PublicationClaim {
    pub scope: MediaWorkScope,
    pub upload_id: Uuid,
    pub staging_object_key: String,
    pub prepared_result: Option<PreparedResult>,
    pub publication: Option<PreparedPublication>,
    pub pending_archive_proof: Option<PublishedFile>,
}
#[derive(Clone)]
pub struct ArchiveVerificationClaim {
    /// Verified-root catalog hints only. A pending proof always overrides discovery.
    pub alternative_folders: Vec<String>,
    pub scope: MediaWorkScope,
    pub pending_archive_proof: Option<PublishedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCandidate {
    pub filename: String,
    pub source: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedFile {
    pub filename: String,
    pub byte_size: u64,
    pub mtime_ns: i64,
    pub adopted: bool,
    pub adoption_source: Option<String>,
}
#[derive(Debug, Clone)]
pub struct StagedPayload {
    pub payload: Vec<u8>,
    pub identity: ByteIdentity,
    pub mtime_ns: i64,
}
pub struct PublicationRequest<'a> {
    pub archive_uuid: Uuid,
    pub folder: &'a str,
    pub filename: &'a str,
    pub payload: &'a [u8],
    pub identity: &'a ByteIdentity,
    pub candidates: &'a [ArchiveCandidate],
}
pub struct ArchiveVerificationRequest<'a> {
    pub archive_uuid: Uuid,
    pub folder: &'a str,
    pub identity: &'a ByteIdentity,
    pub candidates: &'a [ArchiveCandidate],
}

/// A live owned-descriptor proof, held through the fenced terminal settlement.
pub trait PublicationEvidence: Send {
    fn published(&self) -> &PublishedFile;
    fn verify(&mut self) -> Result<()>;
    fn read_payload(&mut self, maximum_bytes: u64) -> Result<Vec<u8>>;
    fn evidence(&self, verification_stage: &str) -> Value;
}
/// A recorded place of the collected bytes that has not ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPlace {
    pub id: i64,
    /// Empty for a photo that lies in the archive itself.
    pub folder: String,
    pub name: String,
}
/// Hashes that say only how similar two photos look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimilarityHashes {
    pub profile: String,
    pub phash: u64,
    pub dhash: u64,
    pub ahash: u64,
}
/// What the worker saw on the NAS just before it settles a slide.
#[derive(Debug, Clone, Default)]
pub struct ArchiveView {
    /// Recorded places whose file is certainly not there now.
    pub absent: Vec<KnownPlace>,
    /// The names in the folders where the photo can get another name.
    pub names: std::collections::BTreeMap<String, Vec<String>>,
    /// Other recorded places with a file of the right size.
    pub present: Vec<KnownPlace>,
    /// Of the collected photo, when it could be decoded for them.
    pub similarity: Option<SimilarityHashes>,
}
pub trait ArchiveStorage: Send + Sync {
    fn verify_archive(&self, archive_uuid: Uuid) -> Result<()>;
    fn read_staged(&self, object_key: &str, maximum_bytes: u64) -> Result<StagedPayload>;
    fn remove_staged(&self, object_key: &str) -> Result<()>;
    fn publish(&self, request: PublicationRequest<'_>) -> Result<Box<dyn PublicationEvidence>>;
    fn reopen_publication(
        &self,
        archive_uuid: Uuid,
        folder: &str,
        identity: &ByteIdentity,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>>;
    fn verify_existing(
        &self,
        request: ArchiveVerificationRequest<'_>,
    ) -> Result<Option<Box<dyn PublicationEvidence>>>;
    /// True only when the archive is there, the folder could be read and the name is not in
    /// it. Every other answer, also an error, says nothing about the file.
    fn confirms_absence(&self, _folder: &str, _name: &str, _byte_size: u64) -> bool {
        false
    }
    /// Whether a file of this size has the name. `None` when that is not certain.
    fn sees(&self, folder: &str, name: &str, byte_size: u64) -> Option<bool> {
        self.confirms_absence(folder, name, byte_size)
            .then_some(false)
    }
    /// Everything that the archive lists in a folder. Nothing for a missing folder.
    fn folder_names(&self, _folder: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}
pub trait ImageInspector: Send + Sync {
    fn validate_support(&self, accepted_mime_types: &[String]) -> Result<()>;
    fn inspect(
        &self,
        payload: &[u8],
        identity: &ByteIdentity,
        file_mtime_ns: i64,
        declared_mime_type: &str,
        accepted_mime_types: &[String],
        max_decode_pixels: u64,
    ) -> Result<VerifiedImageMetadata>;
    fn finds_similarity(&self) -> bool {
        false
    }
    /// Only for bytes that were inspected before.
    fn similarity(&self, _payload: &[u8]) -> Option<SimilarityHashes> {
        None
    }
}

#[async_trait::async_trait]
pub trait ArchiveCatalog: Send + Sync {
    async fn exact_file_candidates(&self, scope: &MediaWorkScope) -> Result<Vec<ArchiveCandidate>>;
}
#[async_trait::async_trait]
pub trait PublicationRepository: Send + Sync {
    async fn prepare_result(
        &self,
        claim: &PublicationClaim,
        metadata: &VerifiedImageMetadata,
        outcome: &RetentionOutcome,
        filename: &str,
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
    ) -> Result<PreparedResult>;
    async fn record_archive_proof(
        &self,
        claim: &PublicationClaim,
        published: &PublishedFile,
    ) -> Result<()>;
    /// The name for the photo in the folder of the profile, where `names` are in use now.
    async fn destination(
        &self,
        claim: &PublicationClaim,
        suffix: &str,
        _names: &[String],
    ) -> Result<String> {
        build_filename(&claim.scope, suffix)
    }
    async fn finalize(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
    ) -> Result<String>;
    /// Like [`Self::finalize`]. A file that was there already can get the standard name.
    async fn finalize_seen(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
        _view: &ArchiveView,
    ) -> Result<String> {
        self.finalize(claim, evidence).await
    }
    async fn compensate_integrity(
        &self,
        claim: &PublicationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()>;
    async fn finalize_bound_jobs(&self, claim: &PublicationClaim) -> Result<()>;
}
#[async_trait::async_trait]
pub trait ReceiptVerificationRepository: Send + Sync {
    async fn record_archive_proof(
        &self,
        claim: &ArchiveVerificationClaim,
        published: &PublishedFile,
    ) -> Result<()>;
    async fn complete_candidate_verification(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
    ) -> Result<ReceiptState>;
    /// The recorded places in the archive of this job where the bytes should be.
    async fn known_places(&self, _claim: &ArchiveVerificationClaim) -> Result<Vec<KnownPlace>> {
        Ok(Vec::new())
    }
    /// Like [`Self::complete_candidate_verification`], and records which known places are
    /// there. A photo that was found gets its standard name.
    async fn settle(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
        _view: &ArchiveView,
    ) -> Result<ReceiptState> {
        self.complete_candidate_verification(claim, metadata, evidence)
            .await
    }
    async fn compensate_integrity(
        &self,
        claim: &ArchiveVerificationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()>;
    async fn finalize_bound_jobs(&self, claim: &ArchiveVerificationClaim) -> Result<()>;
}

pub fn build_filename(scope: &MediaWorkScope, suffix: &str) -> Result<String> {
    let date = if let Some(value) = &scope.publication_calendar_date {
        chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| Error::conflict("Stored publication date is invalid."))?
            .to_string()
    } else {
        DateTime::parse_from_rfc3339(&scope.observed_at)
            .map_err(|_| Error::conflict("Stored observation time is invalid."))?
            .with_timezone(&Utc)
            .date_naive()
            .to_string()
    };
    let filename = format!(
        "{date}_{}_{}_{:02}{}",
        scope.username,
        scope.shortcode,
        scope.slide_index,
        suffix.to_lowercase()
    );
    crate::profiles::validate_new_folder_component(&filename)?;
    Ok(filename)
}

#[cfg(test)]
mod tests {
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
            retention_decision(&analysis(&policy, AnalysisDecision::Human, false), &policy)
                .unwrap(),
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
}

#[cfg(test)]
mod person_policy_tests {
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
}
