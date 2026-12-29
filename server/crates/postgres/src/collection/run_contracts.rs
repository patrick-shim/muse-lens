//! What the app of a run said that it can do with skipped posts and with a list it has not read
//! to the end.
use muselens_core::Result;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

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
    sqlx::query_scalar(include_str!("../../sql/compact/jobs/jobs_01.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)
}

pub(crate) async fn ownership_skip_enabled(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar(include_str!("../../sql/compact/jobs/jobs_02.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)
}

/// Whether the app of this run works on the verified posts of a list that it has not read to
/// the end. Nothing else about such a list changes: it stays open, covers no post and cannot
/// complete the job.
pub(crate) async fn open_list(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar(include_str!(
        "../../sql/compact/discovery/open_list_contract.sql"
    ))
    .bind(job_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(connection)
    .await
    .map_err(crate::database_error)
}
