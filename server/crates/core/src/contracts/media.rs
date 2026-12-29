//! Strict media contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate, words};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

words! {
    pub enum UploadContentResponseState {
        Staged = "staged",
    }
}
impl Default for UploadContentResponseState {
    fn default() -> Self {
        Self::Staged
    }
}

words! {
    pub enum UploadInitRequestKind {
        Photo = "photo",
        Video = "video",
    }
    pub enum UploadInitResponseDisposition {
        UploadRequired = "upload_required",
        AlreadyStaged = "already_staged",
        AlreadyTerminal = "already_terminal",
        VideoSkipped = "video_skipped",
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadContentResponse {
    pub blake3: String,
    pub byte_size: i64,
    #[serde(default)]
    pub duplicate: bool,
    pub sha256: String,
    pub sha512: String,
    pub state: UploadContentResponseState,
    pub upload_id: Uuid,
}
impl Validate for UploadContentResponse {
    const NAME: &'static str = "UploadContentResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadInitRequest {
    #[serde(default)]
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
