//! Replaceable server capabilities and immutable transport-independent operation objects.
//! Implementations own each mutation transaction and preserve exact replay bodies.
use crate::{
    Result,
    chosen::Leaves,
    configuration::ValidatedConfiguration,
    contracts::{agents::*, discovery::*, jobs::*, media::*, pace::*},
    media::{AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, ProcessingReport},
    processing::LeaseContext,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

pub struct ReplayResponse {
    pub body: Value,
    pub status: u16,
}
pub enum MutationReply<T> {
    Fresh(T),
    Replayed(ReplayResponse),
}
pub enum ClaimOutcome {
    NoWork,
    Fresh(Box<ClaimResponse>),
    Replayed(ReplayResponse),
}
#[derive(Clone, Copy)]
pub enum AuthenticationMode {
    ReadOnly,
    RecordUse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminSession {
    pub username: String,
    pub expires_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigurationRevision {
    pub id: i64,
    pub revision_no: i64,
    pub schema_version: i32,
    pub document: Value,
    pub document_sha256: String,
    pub created_by: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub active: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub id: i64,
    pub username: String,
    pub folder: Option<String>,
    pub enabled: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub display_order: Option<i64>,
    pub selection_weight: Option<i64>,
    pub overrides: Option<Value>,
    pub row_version: Option<i64>,
    pub created_at: String,
}
pub struct NewProfile<'a> {
    pub username: &'a str,
    pub folder: &'a str,
    pub enabled: bool,
    pub selection_weight: i64,
}
pub struct ProfileSettings<'a> {
    pub username: &'a str,
    pub folder: &'a str,
    pub enabled: bool,
    pub display_order: i64,
    pub selection_weight: i64,
    pub overrides: &'a Value,
    pub row_version: i64,
}
/// Optimistic identity for an explicitly selected managed registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSelection {
    pub id: i64,
    pub row_version: i64,
}
pub fn validate_profile_selection(selection: &[ProfileSelection]) -> Result<()> {
    if selection.is_empty() || selection.len() > 1000 {
        return Err(crate::Error::invalid(
            "Select between 1 and 1000 managed profiles.",
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for profile in selection {
        if profile.id < 1 || profile.row_version < 1 || !ids.insert(profile.id) {
            return Err(crate::Error::invalid(
                "Profile selection identities must be positive and unique.",
            ));
        }
    }
    Ok(())
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileDeletionCandidate {
    pub id: i64,
    pub username: String,
    pub row_version: i64,
    pub unfinished_jobs: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileDeletionPlan {
    pub profiles: Vec<ProfileDeletionCandidate>,
}
impl ProfileDeletionPlan {
    pub fn can_delete(&self) -> bool {
        !self.profiles.is_empty()
            && self
                .profiles
                .iter()
                .all(|profile| profile.unfinished_jobs == 0)
    }
}
#[derive(Clone)]
pub struct AuthenticatedAgent {
    pub id: Uuid,
    pub name: String,
    pub os_name: String,
    pub protocol_version: i64,
    pub capabilities: Value,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct AgentRecord {
    pub id: Uuid,
    pub name: String,
    pub os_name: String,
    pub app_version: String,
    pub protocol_version: i64,
    pub capabilities: Value,
    pub enabled: bool,
    pub enrolled_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub disabled_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveRecord {
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    pub scanner_source_id: Option<Uuid>,
    pub scanner_relative_prefix: Option<String>,
    pub verification_status: String,
    #[serde(default)]
    pub last_verified_at: Option<DateTime<Utc>>,
    pub updated_by: String,
    pub updated_at: DateTime<Utc>,
    pub location_name: Option<String>,
    pub location_kind: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageDiagnostics {
    pub encrypted_connection: bool,
    pub control_version: i32,
    pub last_worker_contact: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageLocation {
    pub location_key: String,
    pub display_name: String,
    pub location_kind: String,
}
pub struct ArchiveRegistration<'a> {
    pub location_key: &'a str,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    pub scanner_source_id: Option<Uuid>,
    pub scanner_relative_prefix: Option<&'a str>,
    pub clear_scanner_binding: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentJob {
    pub id: Uuid,
    pub job_type: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub username: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dashboard {
    pub enabled_profiles: i64,
    pub enabled_agents: i64,
    pub online_agents: i64,
    pub active_jobs: i64,
    pub expired_leases: i64,
    pub recent_jobs: Vec<RecentJob>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: String,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}
#[derive(Serialize, Deserialize)]
pub struct JobListItem {
    pub id: Uuid,
    pub job_type: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub pinned_username: Option<String>,
    pub configuration_revision_id: i64,
    pub configuration_revision_number: i64,
    pub phase: String,
    pub wait_reason: Option<String>,
    pub retry_at: Option<DateTime<Utc>>,
    pub latest_run_id: Option<Uuid>,
    pub run_state: Option<String>,
    pub upload_request_id: Option<Uuid>,
    pub can_cancel: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_cancel_blocker: Option<QueueCancelBlocker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueCancelBlocker {
    BrowserReserved,
    AwaitingUpload,
    UnsettledAssets,
    UnsettledProcessing,
    StateChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobListView {
    Active,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobListCursor {
    pub created_at: DateTime<Utc>,
    pub id: Uuid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobListPosition {
    Newest,
    Older(JobListCursor),
    Newer(JobListCursor),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobListQuery {
    pub view: JobListView,
    pub pinned_username: Option<String>,
    pub position: JobListPosition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllEnabledSchedule {
    pub campaign_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub scheduled_count: usize,
    pub skipped_profiles: Vec<String>,
}

pub struct JobListPage {
    pub jobs: Vec<JobListItem>,
    pub all_enabled_schedule: Option<AllEnabledSchedule>,
    pub older: Option<JobListCursor>,
    pub newer: Option<JobListCursor>,
}

pub const MAX_QUEUE_CANCEL_JOBS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueCancelState {
    Queued,
    Paused,
}

/// Exact idle job state reviewed by the administrator before cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueCancelTarget {
    pub job_id: Uuid,
    pub state: QueueCancelState,
    #[serde(deserialize_with = "Option::deserialize")]
    pub latest_run_id: Option<Uuid>,
    pub configuration_revision_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueCancelPreview {
    pub target: QueueCancelTarget,
    pub pinned_username: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub fn validate_queue_cancel_job_ids(job_ids: &[Uuid]) -> Result<()> {
    if job_ids.is_empty() || job_ids.len() > MAX_QUEUE_CANCEL_JOBS {
        return Err(crate::Error::invalid("Select between 1 and 50 queue jobs."));
    }
    let mut unique = std::collections::BTreeSet::new();
    if job_ids.iter().any(|id| id.is_nil() || !unique.insert(*id)) {
        return Err(crate::Error::invalid(
            "Selected queue job IDs must be nonempty and unique.",
        ));
    }
    Ok(())
}

#[async_trait]
pub trait AdminSessions: Send + Sync {
    async fn create_admin_session(
        &self,
        username: &str,
        token: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()>;
    async fn admin_session(&self, token: &str) -> Result<Option<AdminSession>>;
    async fn revoke_admin_session(&self, token: &str) -> Result<()>;
}
#[async_trait]
pub trait Configurations: Send + Sync {
    async fn list_config_revisions(&self) -> Result<Vec<ConfigurationRevision>>;
    async fn create_config_revision(
        &self,
        document: &ValidatedConfiguration,
        actor: &str,
        note: Option<&str>,
    ) -> Result<ConfigurationRevision>;
    async fn activate_config(&self, revision_id: i64, actor: &str) -> Result<()>;
}
#[async_trait]
pub trait Profiles: Send + Sync {
    async fn list_agent_profiles(
        &self,
        agent_id: Uuid,
        query: &AgentProfilesQuery,
    ) -> Result<AgentProfilesResponse>;
    async fn list_profiles(&self) -> Result<Vec<ProfileRecord>>;
    async fn create_profile(&self, input: NewProfile<'_>, actor: &str) -> Result<i64>;
    async fn update_profile_settings(
        &self,
        profile_id: i64,
        input: ProfileSettings<'_>,
        actor: &str,
    ) -> Result<()>;
    async fn archive_profile(&self, profile_id: i64, actor: &str) -> Result<()>;
    async fn plan_profile_deletion(
        &self,
        selection: &[ProfileSelection],
    ) -> Result<ProfileDeletionPlan>;
    async fn delete_profiles(&self, selection: &[ProfileSelection], actor: &str) -> Result<u64>;
}
#[async_trait]
pub trait AgentAdministration: Send + Sync {
    async fn list_agents(&self) -> Result<Vec<AgentRecord>>;
    async fn create_enrollment_code(
        &self,
        actor: &str,
        label: Option<&str>,
        lifetime_minutes: i64,
    ) -> Result<String>;
    /// All or nothing: with sets that cannot go where they should it stays connected.
    async fn revoke_agent(&self, agent_id: Uuid, sets: Leaves, actor: &str) -> Result<()>;
}
#[async_trait]
pub trait Agents: Send + Sync {
    async fn enroll_agent(
        &self,
        request: &EnrollmentRequest,
        request_id: Uuid,
    ) -> Result<EnrollmentResponse>;
    async fn authenticate_agent(
        &self,
        agent_id: Uuid,
        token: &str,
        mode: AuthenticationMode,
    ) -> Result<AuthenticatedAgent>;
    async fn heartbeat_agent(
        &self,
        agent_id: Uuid,
        request: &AgentHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>>;
    async fn reconcile_idempotency(
        &self,
        agent_id: Uuid,
        request: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse>;
}
#[async_trait]
pub trait Archives: Send + Sync {
    async fn diagnostics(&self) -> Result<StorageDiagnostics>;
    async fn list_server_archives(&self) -> Result<Vec<ArchiveRecord>>;
    async fn storage_locations(&self) -> Result<Vec<StorageLocation>>;
    async fn register_server_archive(
        &self,
        input: ArchiveRegistration<'_>,
        actor: &str,
    ) -> Result<()>;
}
#[async_trait]
pub trait Administration: Send + Sync {
    async fn dashboard(&self) -> Result<Dashboard>;
    async fn recent_audit(&self, limit: i64) -> Result<Vec<AuditRecord>>;
}
#[async_trait]
pub trait JobAdministration: Send + Sync {
    async fn list_jobs(&self, query: &JobListQuery) -> Result<JobListPage>;
    /// Request cancellation of a leased or running browser attempt.
    async fn cancel_job(&self, job_id: Uuid, actor: &str) -> Result<()>;
    async fn preview_queue_cancel(&self, job_ids: &[Uuid]) -> Result<Vec<QueueCancelPreview>>;
    async fn cancel_queue_jobs(
        &self,
        selection: &[QueueCancelTarget],
        actor: &str,
    ) -> Result<usize>;
}
/// The shared pace of the Instagram logins. The rules are in [`crate::pace`].
#[async_trait]
pub trait Pace: Send + Sync {
    async fn ask(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceAskRequest,
    ) -> Result<PaceAnswer>;
    async fn slow_down(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceSlowDownRequest,
    ) -> Result<PaceAnswer>;
    async fn go_on(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceGoOnRequest,
    ) -> Result<PaceAnswer>;
}
/// The numbers that stand in the log for what the apps call by name.
#[derive(Debug, Clone, Default)]
pub struct LogNames {
    pub profiles: Vec<LogProfile>,
    /// By the name of the profile and the code of the post.
    pub posts: HashMap<(String, String), i64>,
    /// The last job of a photo. The caption program knows its photo and not the job.
    pub jobs: HashMap<i64, Uuid>,
}
#[derive(Debug, Clone)]
pub struct LogProfile {
    pub id: i64,
    pub username: String,
    pub folder: Option<String>,
}
#[async_trait]
pub trait LogNaming: Send + Sync {
    /// Every profile, and those of these posts and of the jobs of these photos that are known.
    async fn log_names(&self, posts: &[(String, String)], photos: &[i64]) -> Result<LogNames>;
}
#[async_trait]
pub trait Jobs: Send + Sync {
    async fn upgrade_processing(
        &self,
        job_id: Uuid,
        agent: &AuthenticatedAgent,
        request: &ProcessingUpgradeRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<ProcessingUpgradeResponse>>;
    async fn claim_job(
        &self,
        agent: &AuthenticatedAgent,
        request: &ClaimRequest,
        request_id: Uuid,
    ) -> Result<ClaimOutcome>;
    async fn job_status(&self, job_id: Uuid, agent_id: Uuid) -> Result<JobFinalStatusResponse>;
    async fn job_worklist(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobWorklistRequest,
    ) -> Result<JobWorklistResponse>;
    async fn heartbeat_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobHeartbeatResponse>>;
    async fn complete_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobCompleteRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>>;
    async fn fail_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobFailRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>>;
    async fn release_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobReleaseRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>>;
    async fn ingest_events(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &EventBatchRequest,
    ) -> Result<MutationReply<EventBatchResponse>>;
}
#[async_trait]
pub trait Discovery: Send + Sync {
    async fn discover_posts(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &DiscoveryRequest,
    ) -> Result<MutationReply<DiscoveryResponse>>;
}
#[async_trait]
pub trait Posts: Send + Sync {
    async fn skip_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSkipRequest,
    ) -> Result<MutationReply<PostSkipResponse>>;
    async fn inspect_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostInspectionRequest,
    ) -> Result<MutationReply<PostInspectionResponse>>;
    async fn resume_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostResumeRequest,
    ) -> Result<MutationReply<PostResumeResponse>>;
    async fn seal_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSealRequest,
    ) -> Result<MutationReply<PostSealResponse>>;
    async fn defer_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostDeferRequest,
    ) -> Result<MutationReply<PostDeferResponse>>;
}
pub struct UploadContentRequest {
    pub upload_id: Uuid,
    pub job_id: Uuid,
    pub run_id: Uuid,
    pub agent_id: Uuid,
    pub lease_token: String,
    pub fence_generation: i64,
    pub request_id: Uuid,
    pub content_length: i64,
    pub content_type: String,
    pub client_sha256: String,
}
pub enum UploadReservation {
    Replayed(ReplayResponse),
    Pending {
        upload_id: Uuid,
        staging_object_key: String,
        declared_byte_size: i64,
    },
}
#[async_trait]
pub trait Uploads: Send + Sync {
    async fn initialize_upload(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &UploadInitRequest,
        maximum_bytes: i64,
    ) -> Result<MutationReply<UploadInitResponse>>;
    async fn reserve_content(&self, request: &UploadContentRequest) -> Result<UploadReservation>;
    async fn commit_staged(
        &self,
        request: &UploadContentRequest,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<UploadContentResponse>>;
}
#[async_trait]
pub trait AnalysisReceipts: Send + Sync {
    async fn preflight(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        descriptor: &AssetDescriptor,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<AssetReceiptSnapshot>>;
    async fn submit_analysis(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        asset_id: i64,
        receipt_id: Uuid,
        report: &ProcessingReport,
    ) -> Result<MutationReply<AssetReceiptSnapshot>>;
    async fn status(
        &self,
        agent_id: Uuid,
        job_id: Uuid,
        receipt_id: Uuid,
    ) -> Result<AssetReceiptSnapshot>;
}

/// Readiness proves the pinned current schema using a read-only transaction.
#[async_trait]
pub trait Readiness: Send + Sync {
    async fn ready(&self) -> Result<()>;
}

#[cfg(test)]
mod profile_selection_tests {
    use super::*;

    #[test]
    fn managed_profile_deletion_selection_is_bounded_strict_and_unique() {
        let selected = ProfileSelection {
            id: 1,
            row_version: 2,
        };
        validate_profile_selection(&[selected]).unwrap();
        assert!(validate_profile_selection(&[]).is_err());
        assert!(validate_profile_selection(&[selected, selected]).is_err());
        assert!(validate_profile_selection(&[ProfileSelection { id: 0, ..selected }]).is_err());
        assert!(
            validate_profile_selection(&[ProfileSelection {
                row_version: 0,
                ..selected
            }])
            .is_err()
        );
        let maximum: Vec<_> = (1..=1000)
            .map(|id| ProfileSelection { id, row_version: 1 })
            .collect();
        validate_profile_selection(&maximum).unwrap();
        let mut overflow = maximum;
        overflow.push(ProfileSelection {
            id: 1001,
            row_version: 1,
        });
        assert!(validate_profile_selection(&overflow).is_err());
        assert!(
            serde_json::from_value::<ProfileSelection>(
                serde_json::json!({"id":1,"row_version":1,"can_delete":true})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<ProfileSelection>(
                serde_json::json!({"id":1.5,"row_version":1})
            )
            .is_err()
        );
        let mut plan = ProfileDeletionPlan {
            profiles: vec![ProfileDeletionCandidate {
                id: 1,
                username: "fixture".into(),
                row_version: 1,
                unfinished_jobs: 0,
            }],
        };
        assert!(plan.can_delete());
        plan.profiles[0].unfinished_jobs = 1;
        assert!(!plan.can_delete());
        assert!(!ProfileDeletionPlan { profiles: vec![] }.can_delete());
    }
}
