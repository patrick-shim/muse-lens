//! A photo of a post on its way into the archive, and how far it is.
use super::*;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
            _ => Err(Error::broken("Stored receipt state is invalid.")),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
        self.agrees()
            .map_err(|error| error.at_misfit("AssetReceiptSnapshot:together".into(), true))
    }
    fn agrees(&self) -> Result<()> {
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
