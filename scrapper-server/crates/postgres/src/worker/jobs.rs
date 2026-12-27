//! Sealed browser scope is completed only after all current receipts and tasks terminate.
use super::queries;
use crate::database_error;
use chrono::Utc;
use scrapper_core::{Error, Result};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct JobFinalizer {
    pool: PgPool,
}
impl JobFinalizer {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub(super) async fn close_bound_jobs(
        connection: &mut PgConnection,
        upload_id: Uuid,
    ) -> Result<()> {
        let rows = sqlx::query(queries::JOBS_BOUND_JOBS)
            .bind(upload_id)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        for row in rows {
            Self::close_completed_history(
                connection,
                row.try_get("job_id").map_err(database_error)?,
            )
            .await?;
        }
        Ok(())
    }
    pub(super) async fn close_completed_history(
        connection: &mut PgConnection,
        job_id: Uuid,
    ) -> Result<()> {
        let context = sqlx::query(queries::JOBS_SEALED_JOB)
            .bind(job_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?;
        let Some(context) = context else {
            return Ok(());
        };
        let sealed: Option<chrono::DateTime<Utc>> = context
            .try_get("browser_sealed_at")
            .map_err(database_error)?;
        let state: String = context.try_get("job_state").map_err(database_error)?;
        if sealed.is_none() || state != "processing" {
            return Ok(());
        }
        let tasks = sqlx::query(queries::JOBS_PUBLICATION_COUNTS)
            .bind(job_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let receipts = sqlx::query(queries::JOBS_RECEIPT_COUNTS)
            .bind(job_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let tasks_pending: i64 = tasks.try_get("pending").map_err(database_error)?;
        let receipts_pending: i64 = receipts.try_get("pending").map_err(database_error)?;
        if tasks_pending > 0 || receipts_pending > 0 {
            return Ok(());
        }
        let posts = sqlx::query(queries::JOBS_PENDING_POSTS)
            .bind(job_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let failed: i64 = tasks.try_get("failed").map_err(database_error)?;
        let failed_receipts: i64 = receipts.try_get("failed").map_err(database_error)?;
        let open: i64 = posts.try_get("count").map_err(database_error)?;
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        let scan_id: i64 = context.try_get("scan_id").map_err(database_error)?;
        if failed > 0 || failed_receipts > 0 || open > 0 {
            sqlx::query(queries::JOBS_FAIL_JOB)
                .bind(job_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::JOBS_FAIL_SCAN)
                .bind(&now)
                .bind(scan_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            return Ok(());
        }
        let profile_id: i64 = context.try_get("profile_id").map_err(database_error)?;
        let reached: bool = context.try_get("reached_end").map_err(database_error)?;
        sqlx::query(queries::JOBS_COMPLETE_POSTS)
            .bind(&now)
            .bind(&now)
            .bind(job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::JOBS_COMPLETE_SCAN)
            .bind(&now)
            .bind(reached)
            .bind(scan_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::JOBS_COMMIT_FRONTIER)
            .bind(profile_id)
            .bind(if reached { "ready" } else { "partial" })
            .bind(scan_id)
            .bind(&now)
            .bind(&now)
            .bind(&now)
            .bind(reached)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::JOBS_COMPLETE_PROFILE)
            .bind(&now)
            .bind(&now)
            .bind(profile_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::JOBS_SUCCEED_JOB)
            .bind(job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        Ok(())
    }
    pub async fn finalize_sealed_jobs(&self) -> Result<u64> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let rows = sqlx::query(queries::JOBS_SEALED_JOBS)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        for row in &rows {
            Self::close_completed_history(
                transaction.as_mut(),
                row.try_get("id").map_err(database_error)?,
            )
            .await?;
        }
        let count = u64::try_from(rows.len())
            .map_err(|_| Error::internal("Job count exceeds the supported range."))?;
        transaction.commit().await.map_err(database_error)?;
        Ok(count)
    }
}
