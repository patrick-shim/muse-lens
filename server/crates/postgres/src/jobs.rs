//! Finite campaigns, fenced browser attempts and durable completion state.
use super::audit::{AuditEvent, record};
use muselens_core::{
    Error, Result,
    contracts::jobs::*,
    control::{AuthenticatedAgent, ClaimOutcome, MutationReply},
};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

mod administration;
mod attempt;
mod campaign;
mod chosen_ones;
mod claim;
mod conflicts;
mod expiry;
mod of_others;
mod worklist;

pub use administration::JobAdministrationRepository;
pub(crate) use expiry::{expire_leases, expire_upgrade_lease};

pub(crate) const BROWSER_LOCK: i64 = 1_144_711_904;

pub(crate) async fn post_skip_enabled(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    Ok(post_skip_contract(transaction, job_id, run_id)
        .await?
        .is_some())
}

pub(crate) async fn post_skip_contract(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<Option<i64>> {
    sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_01.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(super::database_error)
}

pub(crate) async fn ownership_skip_enabled(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_02.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(super::database_error)
}

#[derive(Clone)]
pub struct JobRepository {
    capacity: super::schema::BrowserCapacity,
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
    pub fn with_capacity(mut self, capacity: super::schema::BrowserCapacity) -> Self {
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
            capacity: super::schema::BrowserCapacity::Shared,
            archive_check: false,
        })
    }
}
#[async_trait::async_trait]
impl muselens_core::control::Jobs for JobRepository {
    async fn upgrade_processing(
        &self,
        job_id: Uuid,
        agent: &AuthenticatedAgent,
        request: &ProcessingUpgradeRequest,
        key: Uuid,
    ) -> Result<MutationReply<ProcessingUpgradeResponse>> {
        super::processing_upgrade::upgrade(&self.pool, job_id, agent, request, key).await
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

/// What an app did with a job.
pub(crate) async fn record_job(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    action: &str,
    job_id: Uuid,
    detail: Value,
) -> Result<()> {
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &agent_id.to_string(),
            action,
            target_type: "job",
            target_id: Some(&job_id.to_string()),
            detail,
        },
    )
    .await
}
