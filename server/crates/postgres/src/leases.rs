//! Same-transaction lease locking and ordered identity/fence/state checks.
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    security::{hash_token, verify_constant_time},
};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

pub(crate) struct LockedLease {
    pub(crate) job_id: Uuid,
    pub(crate) agent_id: Uuid,
    pub(crate) fence_generation: i64,
    pub(crate) state: String,
    pub(crate) lease_expires_at: DateTime<Utc>,
    pub(crate) cancel_requested: bool,
}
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
    let row = sqlx::query(include_str!("../sql/compact/jobs/leases_01.sql"))
        .bind(identity.run_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?
        .ok_or_else(|| Error::lease("lease_lost", "Job lease does not exist."))?;
    let lease = LockedLease {
        job_id: row.get("job_id"),
        agent_id: row.get("agent_id"),
        fence_generation: row.get("fence_generation"),
        state: row.get("state"),
        lease_expires_at: row.get("lease_expires_at"),
        cancel_requested: row.get("cancel_requested"),
    };
    if lease.job_id != identity.job_id {
        return Err(Error::lease(
            "lease_lost",
            "Job lease belongs to another job.",
        ));
    }
    if lease.agent_id != identity.agent_id {
        return Err(Error::lease(
            "wrong_lease_owner",
            "Job lease belongs to another client.",
        ));
    }
    if lease.fence_generation != identity.fence_generation {
        return Err(Error::lease("stale_fence", "Job lease fence is stale."));
    }
    if !verify_constant_time(
        &row.get::<Vec<u8>, _>("lease_token_sha256"),
        &hash_token(identity.lease_token),
    ) {
        return Err(Error::lease("stale_lease", "Job lease token is stale."));
    }
    if allow_terminal.contains(&lease.state.as_str()) {
        return Ok(lease);
    }
    if !["leased", "running"].contains(&lease.state.as_str()) {
        return Err(Error::lease("lease_lost", "Job lease is no longer active."));
    }
    if lease.lease_expires_at <= Utc::now() {
        return Err(Error::lease("expired_lease", "Job lease expired."));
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
        return Err(Error::lease(
            "cancelled_job",
            "The job was cancelled; fresh browser work is no longer accepted.",
        ));
    }
    Ok(lease)
}
