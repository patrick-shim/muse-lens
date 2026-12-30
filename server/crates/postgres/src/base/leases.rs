//! Same-transaction lease locking and ordered identity/fence/state checks.
use muselens_core::{
    Error, Result,
    base::{
        refusals::Refusal,
        security::{hash_token, verify_constant_time},
    },
};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use super::idempotency::{self, Mutation, MutationIdentity, ReplayDecoration};

pub(crate) struct LockedLease {
    pub(crate) job_id: Uuid,
    pub(crate) agent_id: Uuid,
    pub(crate) fence_generation: i64,
    pub(crate) state: String,
    pub(crate) cancel_requested: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct LeaseIdentity<'a> {
    pub(crate) job_id: Uuid,
    pub(crate) agent_id: Uuid,
    pub(crate) run_id: Uuid,
    pub(crate) lease_token: &'a str,
    pub(crate) fence_generation: i64,
}
pub(crate) async fn lock(
    transaction: &mut Transaction<'_, Postgres>,
    identity: LeaseIdentity<'_>,
    allow_terminal: &[&str],
) -> Result<LockedLease> {
    let row = sqlx::query(include_str!("../../sql/compact/jobs/leases_01.sql"))
        .bind(identity.run_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| Error::refused(Refusal::LeaseLost, "Job lease does not exist."))?;
    let lease = LockedLease {
        job_id: row.get("job_id"),
        agent_id: row.get("agent_id"),
        fence_generation: row.get("fence_generation"),
        state: row.get("state"),
        cancel_requested: row.get("cancel_requested"),
    };
    if lease.job_id != identity.job_id {
        return Err(Error::refused(
            Refusal::LeaseLost,
            "Job lease belongs to another job.",
        ));
    }
    if lease.agent_id != identity.agent_id {
        return Err(Error::refused(
            Refusal::LeaseOfAnother,
            "Job lease belongs to another client.",
        ));
    }
    if lease.fence_generation != identity.fence_generation {
        return Err(Error::refused(
            Refusal::LeaseRenewed,
            "Job lease fence is stale.",
        ));
    }
    if !verify_constant_time(
        &row.get::<Vec<u8>, _>("lease_token_sha256"),
        &hash_token(identity.lease_token),
    ) {
        return Err(Error::refused(
            Refusal::LeaseTokenOld,
            "Job lease token is stale.",
        ));
    }
    if allow_terminal.contains(&lease.state.as_str()) {
        return Ok(lease);
    }
    if !["leased", "running"].contains(&lease.state.as_str()) {
        return Err(Error::refused(
            Refusal::LeaseLost,
            "Job lease is no longer active.",
        ));
    }
    // PostgreSQL gave the lease until a time on its clock, so its clock says when that is.
    if !row.get::<bool, _>("lease_live") {
        return Err(Error::refused(Refusal::LeaseExpired, "Job lease expired."));
    }
    Ok(lease)
}

/// Admit fresh browser work only while its lease is live and cancellation is absent.
/// Callers load exact idempotency replays first, then hold this job/run lock through
/// their mutation. Heartbeat and settlement deliberately use `lock` instead.
pub(crate) async fn lock_writable(
    transaction: &mut Transaction<'_, Postgres>,
    identity: LeaseIdentity<'_>,
    allow_terminal: &[&str],
) -> Result<LockedLease> {
    let lease = lock(transaction, identity, allow_terminal).await?;
    if lease.cancel_requested {
        return Err(Error::refused(
            Refusal::JobCancelled,
            "The job was cancelled; fresh browser work is no longer accepted.",
        ));
    }
    Ok(lease)
}

/// How a change that a computer makes under its lease starts: an answer given before comes back
/// as it was, and only a new request needs the lease, whose lock is held until the change ends.
pub(crate) async fn begin_writable(
    pool: &PgPool,
    mutation: &MutationIdentity<'_>,
    decoration: ReplayDecoration,
    lease: LeaseIdentity<'_>,
) -> Result<Mutation> {
    let mut begun = idempotency::begin(pool, mutation, decoration).await?;
    if let Mutation::Fresh(transaction) = &mut begun {
        lock_writable(transaction, lease, &[]).await?;
    }
    Ok(begun)
}
