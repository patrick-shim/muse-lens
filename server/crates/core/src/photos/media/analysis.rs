//! What a computer reports about a photo that it looked at.
use super::*;
use crate::base::refusals::Refusal;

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
    crate::base::security::reject_sensitive_json(value)?;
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
    /// The owner chose this photo by hand, so it is saved whatever `decision` says. Only the
    /// server sets it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wanted: bool,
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
            return Err(Error::refused(
                Refusal::ReportDiffers,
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
