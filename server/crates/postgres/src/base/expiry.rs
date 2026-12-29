//! An attempt whose app went silent ends here, and its job waits for the next one.
use muselens_core::Result;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

/// Whoever starts, moves or ends work of an app takes this lock first.
pub(crate) const BROWSER_LOCK: i64 = 1_144_711_904;

pub(crate) async fn interrupt_scan(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
    fence: i64,
    error_type: &str,
    message: &str,
) -> Result<()> {
    sqlx::query(include_str!("../../sql/compact/jobs/jobs_64.sql"))
        .bind(error_type)
        .bind(message)
        .bind(job_id)
        .bind(run_id)
        .bind(fence)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
pub(crate) async fn expire_leases(transaction: &mut Transaction<'_, Postgres>) -> Result<()> {
    let expired = sqlx::query(include_str!("../../sql/compact/jobs/jobs_65.sql"))
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    for row in expired {
        settle_expired_lease(
            transaction,
            row.get("job_id"),
            row.get("id"),
            row.get("fence_generation"),
        )
        .await?;
    }
    Ok(())
}

/// Settle only the expired attempt named by an authorized upgrade request.
/// The caller holds the browser scheduling lock and the owning campaign row.
pub(crate) async fn expire_upgrade_lease(
    transaction: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    let fence: Option<i64> = sqlx::query_scalar(include_str!("../../sql/compact/jobs/jobs_66.sql"))
        .bind(run_id)
        .bind(job_id)
        .bind(campaign_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if let Some(fence) = fence {
        settle_expired_lease(transaction, job_id, run_id, fence).await?;
    }
    Ok(())
}

async fn settle_expired_lease(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
    fence: i64,
) -> Result<()> {
    interrupt_scan(
        transaction,
        job_id,
        run_id,
        fence,
        "LeaseExpired",
        "Client lease expired.",
    )
    .await?;
    sqlx::query(include_str!("../../sql/compact/jobs/jobs_67.sql"))
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
