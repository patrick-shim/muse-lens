//! Wire types of what the owner looks up and rules over: the collections of all computers, the
//! rules of collecting, where photos are kept, and who changed what. Under `/web/v1`.
use super::Timestamp;
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

// ---- The collections ----
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct JobListItem {
    pub id: Uuid,
    pub job_type: String,
    pub state: String,
    #[schemars(with = "Timestamp")]
    pub created_at: DateTime<Utc>,
    pub pinned_username: Option<String>,
    pub configuration_revision_id: i64,
    pub configuration_revision_number: i64,
    pub phase: String,
    pub wait_reason: Option<String>,
    #[schemars(with = "Option<Timestamp>")]
    pub retry_at: Option<DateTime<Utc>>,
    pub latest_run_id: Option<Uuid>,
    pub run_state: Option<String>,
    pub upload_request_id: Option<Uuid>,
    pub can_cancel: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_cancel_blocker: Option<QueueCancelBlocker>,
    /// So many posts did it leave to the next collection of the profile. Nothing: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts_left: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueCancelBlocker {
    BrowserReserved,
    AwaitingUpload,
    UnsettledAssets,
    UnsettledProcessing,
    StateChanged,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AllEnabledSchedule {
    pub campaign_id: Uuid,
    #[schemars(with = "Timestamp")]
    pub created_at: DateTime<Utc>,
    pub scheduled_count: usize,
    pub skipped_profiles: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueCancelState {
    Queued,
    Paused,
}
/// Exact idle job state reviewed by the administrator before cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueueCancelTarget {
    pub job_id: Uuid,
    pub state: QueueCancelState,
    pub latest_run_id: Option<Uuid>,
    pub configuration_revision_id: i64,
}
/// `GET /web/v1/jobs?view=history&profile=&older=`.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct JobPage {
    pub jobs: Vec<JobListItem>,
    /// Which profiles the last collection of all of them left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_enabled_schedule: Option<AllEnabledSchedule>,
    /// Asks for the page after this one.
    pub older: Option<String>,
}
/// `POST /web/v1/jobs/{job_id}/cancel`: a computer works on it and is told to end it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelJob {
    pub request_id: Uuid,
}
/// `POST /web/v1/jobs/cancel`: jobs that wait, as the owner saw them. All of them end, or none.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelWaiting {
    pub request_id: Uuid,
    pub jobs: Vec<QueueCancelTarget>,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Cancelled {
    pub cancelled: usize,
}

// ---- The rules of collecting ----
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConfigurationRevision {
    pub id: i64,
    pub revision_no: i64,
    pub schema_version: i32,
    pub document: Value,
    pub document_sha256: String,
    pub created_by: String,
    pub note: Option<String>,
    #[schemars(with = "Timestamp")]
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub active: bool,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Configuration {
    /// The rules in use, or those that the server begins with.
    pub document: Value,
    pub revisions: Vec<ConfigurationRevision>,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewConfiguration {
    pub request_id: Uuid,
    pub document: Value,
    #[serde(default)]
    pub note: String,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfiguration {
    pub request_id: Uuid,
}

// ---- Where photos are kept ----
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveRecord {
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    pub scanner_source_id: Option<Uuid>,
    pub scanner_relative_prefix: Option<String>,
    pub verification_status: String,
    #[serde(default)]
    #[schemars(with = "Option<Timestamp>")]
    pub last_verified_at: Option<DateTime<Utc>>,
    pub updated_by: String,
    #[schemars(with = "Timestamp")]
    pub updated_at: DateTime<Utc>,
    pub location_name: Option<String>,
    pub location_kind: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StorageDiagnostics {
    pub encrypted_connection: bool,
    pub control_version: i32,
    #[schemars(with = "Option<Timestamp>")]
    pub last_worker_contact: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StorageLocation {
    pub location_key: String,
    pub display_name: String,
    pub location_kind: String,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Storage {
    pub archives: Vec<ArchiveRecord>,
    pub locations: Vec<StorageLocation>,
    pub diagnostics: StorageDiagnostics,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegisterStorage {
    pub request_id: Uuid,
    pub location_key: String,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    #[serde(default)]
    pub scanner_source_id: Option<Uuid>,
    #[serde(default)]
    pub scanner_relative_prefix: Option<String>,
    #[serde(default)]
    pub clear_scanner_binding: bool,
}

// ---- Who changed what ----
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AuditRecord {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: String,
    /// Of the computer that changed it. Nobody else has one.
    #[serde(default)]
    pub actor_name: Option<String>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    /// Of the profile or the computer that was changed.
    #[serde(default)]
    pub target_name: Option<String>,
    pub detail: Value,
    #[schemars(with = "Timestamp")]
    pub created_at: DateTime<Utc>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Audit {
    pub events: Vec<AuditRecord>,
}

// ---- Profiles that leave with their records ----
/// Optimistic identity for an explicitly selected managed registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileSelection {
    pub id: i64,
    pub row_version: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProfileDeletionCandidate {
    pub id: i64,
    pub username: String,
    pub row_version: i64,
    pub unfinished_jobs: u64,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenProfiles {
    pub request_id: Uuid,
    pub profiles: Vec<ProfileSelection>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ProfileDeletion {
    pub profiles: Vec<ProfileDeletionCandidate>,
    /// Nobody works on any of them.
    pub can_delete: bool,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ProfilesDeleted {
    pub deleted: u64,
}
