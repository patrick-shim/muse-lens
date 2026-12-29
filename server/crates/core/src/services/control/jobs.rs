//! The work on one profile: handed out, held, ended, looked at and taken back.
use super::{AuthenticatedAgent, MutationReply, ReplayResponse};
use crate::Result;
use crate::contracts::jobs::{
    ClaimRequest, ClaimResponse, EventBatchRequest, EventBatchResponse, JobCompleteRequest,
    JobFailRequest, JobFinalStatusResponse, JobHeartbeatRequest, JobHeartbeatResponse,
    JobReleaseRequest, JobStatusResponse, JobWorklistRequest, JobWorklistResponse,
    ProcessingUpgradeRequest, ProcessingUpgradeResponse,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub enum ClaimOutcome {
    NoWork,
    Fresh(Box<ClaimResponse>),
    Replayed(ReplayResponse),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentJob {
    pub id: Uuid,
    pub job_type: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub username: String,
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
