//! Durable discovery generations, independent scan passes and trusted frontier proof.
use crate::base::{
    calls::job_call,
    idempotency::{Mutation, ReplayDecoration},
};
use muselens_core::{
    Result,
    contracts::{Validate, discovery::*},
    services::control::{Discovery, MutationReply},
};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

mod batch;
mod frontier;
mod opening;
mod resume;

use batch::{Batch, Sequence};
pub(crate) use resume::{DiscoveryReclaim, reclaim_checkpoint};

async fn reactivate_older_deferrals(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    sqlx::query(include_str!("../../sql/compact/discovery/discovery_2.sql"))
        .bind(job_id)
        .bind(run_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}

pub(crate) async fn restore_retained_scan(
    transaction: &mut Transaction<'_, Postgres>,
    scan_id: i64,
) -> Result<()> {
    sqlx::query(include_str!("../../sql/compact/discovery/discovery_3.sql"))
        .bind(scan_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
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
        let call = job_call("job.discoveries", (job_id, agent_id, request_id), request)?;
        let mut transaction = match call.open(&self.pool, ReplayDecoration::Duplicate).await? {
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
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_30.sql"))
            .bind(scan_id)
            .bind(scan_state == DiscoveryResponseScanState::Closed && request.scan.reached_end)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let response = DiscoveryResponse {
            accepted,
            scan_state,
            duplicate: false,
        };
        call.accept(transaction, response).await
    }
}
