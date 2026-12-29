//! Finite campaigns, fenced browser attempts and durable completion state.
use muselens_core::{
    Error, Result,
    contracts::jobs::*,
    services::control::{AuthenticatedAgent, ClaimOutcome, MutationReply},
};
use sqlx::PgPool;
use uuid::Uuid;

mod administration;
mod attempt;
mod campaign;
mod chosen_ones;
mod claim;
mod conflicts;
mod of_others;
mod worklist;

pub use administration::JobAdministrationRepository;
#[derive(Clone)]
pub struct JobRepository {
    capacity: crate::base::schema::BrowserCapacity,
    pool: PgPool,
    lease_seconds: i64,
    token_key: Vec<u8>,
    archive_check: bool,
}
impl JobRepository {
    /// A job starts only after the archive worker compared the profile's folder with the
    /// database.
    pub fn with_archive_check(mut self) -> Self {
        self.archive_check = true;
        self
    }
    pub fn with_capacity(mut self, capacity: crate::base::schema::BrowserCapacity) -> Self {
        self.capacity = capacity;
        self
    }

    pub fn new(pool: PgPool, lease_seconds: i64, token_key: Vec<u8>) -> Result<Self> {
        if token_key.len() < 32 || !(30..=900).contains(&lease_seconds) {
            return Err(Error::invalid(
                "Browser lease and signing configuration are invalid.",
            ));
        }
        Ok(Self {
            pool,
            lease_seconds,
            token_key,
            capacity: crate::base::schema::BrowserCapacity::Shared,
            archive_check: false,
        })
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::Jobs for JobRepository {
    async fn upgrade_processing(
        &self,
        job_id: Uuid,
        agent: &AuthenticatedAgent,
        request: &ProcessingUpgradeRequest,
        key: Uuid,
    ) -> Result<MutationReply<ProcessingUpgradeResponse>> {
        crate::collection::processing_upgrade::upgrade(&self.pool, job_id, agent, request, key)
            .await
    }
    async fn claim_job(
        &self,
        agent: &AuthenticatedAgent,
        request: &ClaimRequest,
        request_id: Uuid,
    ) -> Result<ClaimOutcome> {
        claim::claim_job(self, agent, request, request_id).await
    }
    async fn job_status(&self, job_id: Uuid, agent_id: Uuid) -> Result<JobFinalStatusResponse> {
        worklist::job_status(self, job_id, agent_id).await
    }
    async fn job_worklist(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobWorklistRequest,
    ) -> Result<JobWorklistResponse> {
        worklist::job_worklist(self, job_id, agent_id, request).await
    }
    async fn heartbeat_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobHeartbeatResponse>> {
        attempt::heartbeat_job(self, job_id, agent_id, request, request_id).await
    }
    async fn complete_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobCompleteRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        attempt::complete_job(self, job_id, agent_id, request, request_id).await
    }
    async fn fail_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobFailRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        attempt::fail_job(self, job_id, agent_id, request, request_id).await
    }
    async fn release_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobReleaseRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        attempt::release_job(self, job_id, agent_id, request, request_id).await
    }
    async fn ingest_events(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &EventBatchRequest,
    ) -> Result<MutationReply<EventBatchResponse>> {
        attempt::ingest_events(self, job_id, agent_id, request).await
    }
}
