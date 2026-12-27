//! Strict media contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate};
use crate::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UploadContentResponseState {
    #[serde(rename = "staged")]
    Staged,
}
impl UploadContentResponseState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Staged => "staged",
        }
    }
}
impl Default for UploadContentResponseState {
    fn default() -> Self {
        Self::Staged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UploadInitRequestKind {
    #[serde(rename = "photo")]
    Photo,
    #[serde(rename = "video")]
    Video,
}
impl UploadInitRequestKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UploadInitResponseDisposition {
    #[serde(rename = "upload_required")]
    UploadRequired,
    #[serde(rename = "already_staged")]
    AlreadyStaged,
    #[serde(rename = "already_terminal")]
    AlreadyTerminal,
    #[serde(rename = "video_skipped")]
    VideoSkipped,
}
impl UploadInitResponseDisposition {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::UploadRequired => "upload_required",
            Self::AlreadyStaged => "already_staged",
            Self::AlreadyTerminal => "already_terminal",
            Self::VideoSkipped => "video_skipped",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetAnalysisRequest {
    pub contract_version: i64,
    pub fence_generation: i64,
    pub lease_token: String,
    pub receipt_id: Uuid,
    pub report: serde_json::Value,
    pub run_id: Uuid,
}
impl Validate for AssetAnalysisRequest {
    const NAME: &'static str = "AssetAnalysisRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetPreflightRequest {
    pub byte_identity: serde_json::Value,
    pub contract_version: i64,
    pub descriptor: serde_json::Value,
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
}
impl Validate for AssetPreflightRequest {
    const NAME: &'static str = "AssetPreflightRequest";
}
fn default_uploadcontentresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadContentResponse {
    pub blake3: String,
    pub byte_size: i64,
    #[serde(default = "default_uploadcontentresponse_duplicate")]
    pub duplicate: bool,
    pub sha256: String,
    pub sha512: String,
    pub state: UploadContentResponseState,
    pub upload_id: Uuid,
}
impl Validate for UploadContentResponse {
    const NAME: &'static str = "UploadContentResponse";
}
fn default_uploadinitrequest_carousel_complete() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadInitRequest {
    #[serde(default = "default_uploadinitrequest_carousel_complete")]
    pub carousel_complete: bool,
    #[serde(default)]
    pub declared_byte_size: Option<i64>,
    #[serde(default)]
    pub declared_content_type: Option<String>,
    #[serde(default)]
    pub expected_assets: Option<i64>,
    pub fence_generation: i64,
    #[serde(default)]
    pub file_suffix: Option<String>,
    pub kind: UploadInitRequestKind,
    pub lease_token: String,
    pub observed_at: Timestamp,
    pub post_shortcode: String,
    #[serde(default)]
    pub provider_media_id: Option<String>,
    #[serde(default)]
    pub receipt_id: Option<Uuid>,
    #[serde(default)]
    pub report_id: Option<Uuid>,
    pub run_id: Uuid,
    pub slide_index: i64,
    #[serde(default)]
    pub source_host: Option<String>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub source_url_sha256: Option<String>,
    pub stable_key: String,
}
impl Validate for UploadInitRequest {
    const NAME: &'static str = "UploadInitRequest";
}
fn default_uploadinitresponse_max_bytes() -> i64 {
    52428800
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadInitResponse {
    pub asset_id: i64,
    pub descriptor_sha256: String,
    pub disposition: UploadInitResponseDisposition,
    #[serde(default = "default_uploadinitresponse_max_bytes")]
    pub max_bytes: i64,
    pub upload_id: Option<Uuid>,
    pub upload_url: Option<String>,
}
impl Validate for UploadInitResponse {
    const NAME: &'static str = "UploadInitResponse";
}

impl std::str::FromStr for UploadContentResponseState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "staged" => Ok(Self::Staged),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for UploadInitRequestKind {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "photo" => Ok(Self::Photo),
            "video" => Ok(Self::Video),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for UploadInitResponseDisposition {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "upload_required" => Ok(Self::UploadRequired),
            "already_staged" => Ok(Self::AlreadyStaged),
            "already_terminal" => Ok(Self::AlreadyTerminal),
            "video_skipped" => Ok(Self::VideoSkipped),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionClaimRequest {
    pub receipt_id: Uuid,
    pub version_id: i64,
    pub identity: crate::media::ByteIdentity,
    pub provider: String,
    pub model: String,
    pub prompt_revision: String,
}
impl Validate for CaptionClaimRequest {
    const NAME: &'static str = "CaptionClaimRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionClaimResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_caption_id: Option<i64>,
    pub attempt: Option<Uuid>,
    pub replayed: bool,
}
impl Validate for CaptionClaimResponse {
    const NAME: &'static str = "CaptionClaimResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionCompleteRequest {
    pub receipt_id: Uuid,
    pub version_id: i64,
    pub attempt: Uuid,
    pub caption: String,
}
impl Validate for CaptionCompleteRequest {
    const NAME: &'static str = "CaptionCompleteRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionCompleteResponse {
    pub caption_id: i64,
}
impl Validate for CaptionCompleteResponse {
    const NAME: &'static str = "CaptionCompleteResponse";
}
