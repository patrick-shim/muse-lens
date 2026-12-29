//! Durable discovery generations, independent scan passes and trusted frontier proof.
use super::idempotency::{self, Mutation, MutationIdentity, ReplayDecoration};
use muselens_core::{
    Error, Result, canonical,
    contracts::{Validate, discovery::*},
    control::{Discovery, MutationReply},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

mod batch;
mod frontier;
mod opening;
mod resume;

use batch::{Batch, Sequence};
pub(crate) use resume::{DiscoveryReclaim, reclaim_checkpoint};

/// Whether the app of this run works on the verified posts of a list that it has not read to
/// the end. Nothing else about such a list changes: it stays open, covers no post and cannot
/// complete the job.
pub(crate) async fn open_list(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar(include_str!(
        "../sql/compact/discovery/open_list_contract.sql"
    ))
    .bind(job_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(connection)
    .await
    .map_err(super::database_error)
}

async fn reactivate_older_deferrals(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/discovery/discovery_2.sql"))
        .bind(job_id)
        .bind(run_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

pub(crate) async fn restore_retained_scan(
    transaction: &mut Transaction<'_, Postgres>,
    scan_id: i64,
) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/discovery/discovery_3.sql"))
        .bind(scan_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

#[derive(Clone)]
pub struct DiscoveryRepository {
    pool: PgPool,
}
impl DiscoveryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl Discovery for DiscoveryRepository {
    async fn discover_posts(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &DiscoveryRequest,
    ) -> Result<MutationReply<DiscoveryResponse>> {
        request.validate()?;
        let sequence = Sequence::of(request)?;
        let mut document = serde_json::to_value(request)
            .map_err(|_| Error::invalid("Discovery request cannot be encoded."))?;
        document["job_id"] = json!(job_id);
        let digest = canonical::request_digest("job.discoveries", &document)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.discoveries",
            request_sha256: &digest,
        };
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
        let batch = Batch::admit(&mut transaction, job_id, agent_id, request, sequence).await?;
        let (scan_id, retained) = batch.scan(&mut transaction).await?;
        batch.enter_pass(&mut transaction, scan_id).await?;
        let mut accepted = Vec::with_capacity(request.posts.len());
        for post in &request.posts {
            accepted.push(batch.accept(&mut transaction, scan_id, post).await?);
        }
        batch.remember_skips(&mut transaction, scan_id).await?;
        batch.advance(&mut transaction, scan_id).await?;
        let scan_state = if request.scan.final_batch {
            batch.close(&mut transaction, scan_id, retained).await?
        } else {
            DiscoveryResponseScanState::Accepting
        };
        sqlx::query(include_str!("../sql/compact/discovery/discovery_30.sql"))
            .bind(scan_id)
            .bind(scan_state == DiscoveryResponseScanState::Closed && request.scan.reached_end)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = DiscoveryResponse {
            accepted,
            scan_state,
            duplicate: false,
        };
        idempotency::accept(transaction, &mutation, response).await
    }
}
