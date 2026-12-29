//! Strict jobs contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate, discovery::DiscoveryScanMode};
use crate::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProcessingUpgradeRequest {
    pub campaign_id: Uuid,
    pub previous_run_id: Uuid,
    pub previous_model_manifest_sha256: String,
    pub model_manifest_sha256: String,
    pub capabilities: serde_json::Value,
}
impl Validate for ProcessingUpgradeRequest {
    const NAME: &'static str = "ProcessingUpgradeRequest";
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProcessingUpgradeResponse {
    pub campaign_id: Uuid,
    pub job_id: Uuid,
    pub previous_run_id: Uuid,
    pub previous_configuration_sha256: String,
    pub configuration_sha256: String,
    pub previous_policy_sha256: String,
    pub policy: crate::media::AnalysisPolicy,
    pub previous_model_manifest_sha256: String,
    pub model_manifest_sha256: String,
    pub configuration_revision_id: i64,
    pub upgraded_job_count: i64,
}
impl Validate for ProcessingUpgradeResponse {
    const NAME: &'static str = "ProcessingUpgradeResponse";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimRequestBrowserPreference {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "webkit")]
    Webkit,
    #[serde(rename = "edge")]
    Edge,
    #[serde(rename = "chrome")]
    Chrome,
}
impl ClaimRequestBrowserPreference {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Webkit => "webkit",
            Self::Edge => "edge",
            Self::Chrome => "chrome",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimResponseBrowser {
    #[serde(rename = "webkit")]
    Webkit,
    #[serde(rename = "edge")]
    Edge,
    #[serde(rename = "chrome")]
    Chrome,
}
impl ClaimResponseBrowser {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Webkit => "webkit",
            Self::Edge => "edge",
            Self::Chrome => "chrome",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimResponseExecutionContract {
    #[serde(rename = "client_analysis_v1")]
    ClientAnalysisV1,
}
impl ClaimResponseExecutionContract {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ClientAnalysisV1 => "client_analysis_v1",
        }
    }
}
impl Default for ClaimResponseExecutionContract {
    fn default() -> Self {
        Self::ClientAnalysisV1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimResponseJobType {
    #[serde(rename = "sync")]
    Sync,
    #[serde(rename = "scan")]
    Scan,
}
impl ClaimResponseJobType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::Scan => "scan",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigurationSnapshotSchema {
    #[serde(rename = "instagram-agent-config")]
    InstagramAgentConfig,
}
impl ConfigurationSnapshotSchema {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InstagramAgentConfig => "instagram-agent-config",
        }
    }
}
impl Default for ConfigurationSnapshotSchema {
    fn default() -> Self {
        Self::InstagramAgentConfig
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrontierAnchorPinState {
    #[serde(rename = "pinned")]
    Pinned,
    #[serde(rename = "unpinned")]
    Unpinned,
    #[serde(rename = "unknown")]
    Unknown,
}
impl FrontierAnchorPinState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeadSyncSnapshotBootstrapStatus {
    #[serde(rename = "anchor_missing")]
    AnchorMissing,
    #[serde(rename = "partial")]
    Partial,
    #[serde(rename = "ready")]
    Ready,
}
impl HeadSyncSnapshotBootstrapStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AnchorMissing => "anchor_missing",
            Self::Partial => "partial",
            Self::Ready => "ready",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobFinalStatusResponseState {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "leased")]
    Leased,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "processing")]
    Processing,
    #[serde(rename = "succeeded")]
    Succeeded,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "paused")]
    Paused,
}
impl JobFinalStatusResponseState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Leased => "leased",
            Self::Running => "running",
            Self::Processing => "processing",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Paused => "paused",
        }
    }
}
fn default_claimrequest_browser_preference() -> ClaimRequestBrowserPreference {
    ClaimRequestBrowserPreference::Auto
}
fn default_claimrequest_human_analysis_enabled() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimRequest {
    #[serde(default = "default_claimrequest_browser_preference")]
    pub browser_preference: ClaimRequestBrowserPreference,
    pub campaign_id: Uuid,
    pub capabilities: serde_json::Value,
    #[serde(default = "default_claimrequest_human_analysis_enabled")]
    pub human_analysis_enabled: bool,
    #[serde(default)]
    pub profile_username: Option<String>,
}
impl ClaimRequest {
    /// Whether the app knows this version of an addition to the contract.
    pub fn speaks(&self, addition: &str, version: u64) -> bool {
        self.capabilities[addition]
            .as_array()
            .is_some_and(|known| known.iter().any(|known| known.as_u64() == Some(version)))
    }
}
impl Validate for ClaimRequest {
    const NAME: &'static str = "ClaimRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimResponse {
    pub browser: ClaimResponseBrowser,
    pub campaign_id: Uuid,
    pub configuration: ConfigurationSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered_posts: Option<Vec<String>>,
    pub execution_contract: ClaimResponseExecutionContract,
    pub fence_generation: i64,
    pub head_sync: HeadSyncSnapshot,
    pub job_id: Uuid,
    pub job_type: ClaimResponseJobType,
    /// Posts that belong to this profile, only to see that its name still does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_posts: Option<Vec<String>>,
    pub lease_expires_at: Timestamp,
    pub lease_token: String,
    pub profile: ProfileSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skip_contract: Option<i64>,
    /// The app may work on the posts of a list that it has not read to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_list_contract: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_skip_contract: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_discovery: Option<ResumeDiscovery>,
    pub run_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<ScopeSnapshot>,
}
impl Validate for ClaimResponse {
    const NAME: &'static str = "ClaimResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeDiscovery {
    pub mode: DiscoveryScanMode,
    pub reached_end: bool,
    pub state: ResumeDiscoveryMode,
    pub passes: Vec<ResumeDiscoveryPass>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResumeDiscoveryMode {
    Closed,
    Finalize,
    Refresh,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeDiscoveryPass {
    pub pass_number: i64,
    pub next_batch_sequence: i64,
    pub reload_id: Option<Uuid>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeSnapshot {
    pub version: i64,
    pub published_at_or_before: Timestamp,
}
impl Validate for ScopeSnapshot {
    const NAME: &'static str = "ScopeSnapshot";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationSnapshot {
    pub document: serde_json::Value,
    pub revision_id: i64,
    pub schema: ConfigurationSnapshotSchema,
    pub sha256: String,
    pub version: i64,
}
impl Validate for ConfigurationSnapshot {
    const NAME: &'static str = "ConfigurationSnapshot";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventBatchRequest {
    pub events: Vec<EventDocument>,
    pub fence_generation: i64,
    pub lease_token: String,
    pub request_id: Uuid,
    pub run_id: Uuid,
}
impl Validate for EventBatchRequest {
    const NAME: &'static str = "EventBatchRequest";
}
fn default_eventbatchresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventBatchResponse {
    pub accepted_through: i64,
    #[serde(default = "default_eventbatchresponse_duplicate")]
    pub duplicate: bool,
}
impl Validate for EventBatchResponse {
    const NAME: &'static str = "EventBatchResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventDocument {
    pub event_id: Uuid,
    pub event_type: String,
    pub occurred_at: Timestamp,
    pub payload: serde_json::Value,
    pub sequence: i64,
}
impl Validate for EventDocument {
    const NAME: &'static str = "EventDocument";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontierAnchor {
    pub pin_state: FrontierAnchorPinState,
    pub position: i64,
    pub shortcode: String,
}
impl Validate for FrontierAnchor {
    const NAME: &'static str = "FrontierAnchor";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadSyncSnapshot {
    pub anchors: Vec<FrontierAnchor>,
    pub bootstrap_status: HeadSyncSnapshotBootstrapStatus,
    pub generation: i64,
}
impl Validate for HeadSyncSnapshot {
    const NAME: &'static str = "HeadSyncSnapshot";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobCompleteRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
    #[serde(default = "super::empty_object")]
    pub summary: serde_json::Value,
}
impl Validate for JobCompleteRequest {
    const NAME: &'static str = "JobCompleteRequest";
}
fn default_jobfailrequest_retryable() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobFailRequest {
    pub error_message: String,
    pub error_type: String,
    pub fence_generation: i64,
    pub lease_token: String,
    #[serde(default = "default_jobfailrequest_retryable")]
    pub retryable: bool,
    pub run_id: Uuid,
}
impl Validate for JobFailRequest {
    const NAME: &'static str = "JobFailRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobFinalStatusResponse {
    pub browser_sealed: bool,
    pub campaign_id: Uuid,
    pub job_id: Uuid,
    pub processing: ProcessingCounts,
    pub state: JobFinalStatusResponseState,
    pub terminal: bool,
}
impl JobFinalStatusResponse {
    /// The work failed for good and nothing of it is still on its way, so the app may begin the
    /// same profile again. The app and the tests of the server ask the same question here.
    pub fn may_begin_again(&self) -> bool {
        self.terminal && self.state.as_str() == "failed" && self.processing.pending == 0
    }
}
impl Validate for JobFinalStatusResponse {
    const NAME: &'static str = "JobFinalStatusResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobHeartbeatRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    #[serde(default = "super::empty_object")]
    pub progress: serde_json::Value,
    pub run_id: Uuid,
}
impl Validate for JobHeartbeatRequest {
    const NAME: &'static str = "JobHeartbeatRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobHeartbeatResponse {
    pub cancel_requested: bool,
    pub lease_expires_at: Timestamp,
}
impl Validate for JobHeartbeatResponse {
    const NAME: &'static str = "JobHeartbeatResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobReleaseRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub reason: String,
    pub run_id: Uuid,
}
impl Validate for JobReleaseRequest {
    const NAME: &'static str = "JobReleaseRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobStatusResponse {
    pub status: String,
}
impl Validate for JobStatusResponse {
    const NAME: &'static str = "JobStatusResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobWorklistPost {
    pub canonical_url: String,
    pub discovery_position: i64,
    pub post_id: i64,
    pub shortcode: String,
    pub membership_state: super::discovery::MembershipState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skipped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skip_eligible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acquisition_skipped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_stage: Option<super::discovery::PostDeferRequestStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<super::discovery::PostDeferRequestReason>,
}
impl Validate for JobWorklistPost {
    const NAME: &'static str = "JobWorklistPost";
}
fn default_jobworklistrequest_after_post_id() -> i64 {
    0
}
fn default_jobworklistrequest_limit() -> i64 {
    200
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobWorklistRequest {
    #[serde(default = "default_jobworklistrequest_after_post_id")]
    pub after_post_id: i64,
    pub fence_generation: i64,
    pub lease_token: String,
    #[serde(default = "default_jobworklistrequest_limit")]
    pub limit: i64,
    pub run_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skips: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_skips: Option<bool>,
}
impl Validate for JobWorklistRequest {
    const NAME: &'static str = "JobWorklistRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobWorklistResponse {
    pub fence_generation: i64,
    pub history_terminal_count: i64,
    pub job_id: Uuid,
    #[serde(default)]
    pub next_after_post_id: Option<i64>,
    pub posts: Vec<JobWorklistPost>,
    pub run_id: Uuid,
    pub scope_total: i64,
    pub coverage_closed: bool,
    pub unresolved_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skipped_count: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acquisition_skipped_count: Option<i64>,
}
impl Validate for JobWorklistResponse {
    const NAME: &'static str = "JobWorklistResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessingCounts {
    pub failed: i64,
    pub filtered: i64,
    pub pending: i64,
    pub succeeded: i64,
    pub total: i64,
}
impl Validate for ProcessingCounts {
    const NAME: &'static str = "ProcessingCounts";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSnapshot {
    pub folder: String,
    pub id: i64,
    pub username: String,
}
impl Validate for ProfileSnapshot {
    const NAME: &'static str = "ProfileSnapshot";
}

impl std::str::FromStr for ClaimRequestBrowserPreference {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "webkit" => Ok(Self::Webkit),
            "edge" => Ok(Self::Edge),
            "chrome" => Ok(Self::Chrome),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ClaimResponseBrowser {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "webkit" => Ok(Self::Webkit),
            "edge" => Ok(Self::Edge),
            "chrome" => Ok(Self::Chrome),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ClaimResponseExecutionContract {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "client_analysis_v1" => Ok(Self::ClientAnalysisV1),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ClaimResponseJobType {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "sync" => Ok(Self::Sync),
            "scan" => Ok(Self::Scan),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ConfigurationSnapshotSchema {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "instagram-agent-config" => Ok(Self::InstagramAgentConfig),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for FrontierAnchorPinState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "pinned" => Ok(Self::Pinned),
            "unpinned" => Ok(Self::Unpinned),
            "unknown" => Ok(Self::Unknown),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for HeadSyncSnapshotBootstrapStatus {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "anchor_missing" => Ok(Self::AnchorMissing),
            "partial" => Ok(Self::Partial),
            "ready" => Ok(Self::Ready),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for JobFinalStatusResponseState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "queued" => Ok(Self::Queued),
            "leased" => Ok(Self::Leased),
            "running" => Ok(Self::Running),
            "processing" => Ok(Self::Processing),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            "paused" => Ok(Self::Paused),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}
