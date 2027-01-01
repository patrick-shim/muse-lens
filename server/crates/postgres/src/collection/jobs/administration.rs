//! The owner looks at the jobs and ends those that wait.
use crate::base::audit::{AuditEvent, record};
use crate::base::expiry::BROWSER_LOCK;
use muselens_core::{
    Error, Result,
    services::control::{
        AllEnabledSchedule, JobListCursor, JobListItem, JobListPage, JobListPosition, JobListQuery,
        JobListView, MAX_QUEUE_CANCEL_JOBS, QueueCancelPreview, QueueCancelTarget,
        validate_queue_cancel_job_ids,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

#[derive(Clone)]
pub struct JobAdministrationRepository {
    pool: PgPool,
}
impl JobAdministrationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::JobAdministration for JobAdministrationRepository {
    async fn list_jobs(&self, query: &JobListQuery) -> Result<JobListPage> {
        const PAGE_SIZE: usize = 50;
        let (cursor, ascending) = match query.position {
            JobListPosition::Newest => (None, false),
            JobListPosition::Older(cursor) => (Some(cursor), false),
            JobListPosition::Newer(cursor) => (Some(cursor), true),
        };
        let rows: Vec<Value> = sqlx::query_scalar(concat!(
            include_str!("../../../sql/compact/posts/left_to_next.sql"),
            include_str!("../../../sql/compact/jobs/jobs_03.sql")
        ))
        .bind(query.view == JobListView::Active)
        .bind(query.pinned_username.as_deref())
        .bind(cursor.map(|cursor| cursor.created_at))
        .bind(cursor.map(|cursor| cursor.id))
        .bind(ascending)
        .bind(PAGE_SIZE as i64 + 1)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let has_more = rows.len() > PAGE_SIZE;
        let mut jobs: Vec<JobListItem> = rows
            .into_iter()
            .take(PAGE_SIZE)
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored job summary is invalid."))
            })
            .collect::<Result<_>>()?;
        if ascending {
            jobs.reverse();
        }
        let key = |job: &JobListItem| JobListCursor {
            created_at: job.created_at,
            id: job.id,
        };
        let older = if (ascending && cursor.is_some()) || (!ascending && has_more) {
            jobs.last().map(key)
        } else {
            None
        };
        let newer = if (ascending && has_more) || (!ascending && cursor.is_some()) {
            jobs.first().map(key)
        } else {
            None
        };
        let all_enabled_schedule = if query.view == JobListView::Active
            && query.pinned_username.is_none()
            && cursor.is_none()
        {
            let outcome: Option<Value> =
                sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_04.sql"))
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(crate::database_error)?;
            outcome
                .map(|value| {
                    serde_json::from_value::<AllEnabledSchedule>(value).map_err(|_| {
                        Error::conflict("Stored All enabled scheduling result is invalid.")
                    })
                })
                .transpose()?
        } else {
            None
        };
        Ok(JobListPage {
            jobs,
            all_enabled_schedule,
            newer,
            older,
        })
    }
    async fn cancel_job(&self, job_id: Uuid, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        let count = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_05.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if count == 0 {
            return Err(Error::not_found("Active job does not exist."));
        }
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: actor,
                action: "job.cancel_request",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail: json!({}),
            },
        )
        .await?;
        transaction.commit().await.map_err(crate::database_error)
    }
    async fn preview_queue_cancel(&self, job_ids: &[Uuid]) -> Result<Vec<QueueCancelPreview>> {
        validate_queue_cancel_job_ids(job_ids)?;
        let mut connection = self.pool.acquire().await.map_err(crate::database_error)?;
        idle_queue_jobs(&mut connection, job_ids).await
    }
    async fn cancel_queue_jobs(
        &self,
        selection: &[QueueCancelTarget],
        actor: &str,
    ) -> Result<usize> {
        let mut expected: Vec<_> = selection
            .iter()
            .copied()
            .take(MAX_QUEUE_CANCEL_JOBS + 1)
            .collect();
        expected.sort_unstable_by_key(|target| target.job_id);
        let ids: Vec<_> = expected.iter().map(|target| target.job_id).collect();
        validate_queue_cancel_job_ids(&ids)?;
        if expected.iter().any(|target| {
            target.configuration_revision_id < 1
                || target.latest_run_id.is_some_and(|id| id.is_nil())
        }) {
            return Err(Error::invalid("Invalid reviewed queue job identity."));
        }

        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let locked: Vec<Uuid> =
            sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_06.sql"))
                .bind(&ids)
                .fetch_all(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
        if locked != ids {
            return Err(queue_cancel_conflict());
        }
        // Check after taking the locks so an intervening claim and release cannot
        // make an old review current just because the job is queued again.
        let current = idle_queue_jobs(&mut transaction, &ids).await?;
        if current
            .iter()
            .map(|item| item.target)
            .ne(expected.iter().copied())
        {
            return Err(queue_cancel_conflict());
        }
        let changed = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_07.sql"))
            .bind(&ids)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != ids.len() as u64 {
            return Err(queue_cancel_conflict());
        }
        for target in expected {
            record(
                &mut transaction,
                AuditEvent {
                    actor_type: "admin",
                    actor_id: actor,
                    action: "job.cancel_request",
                    target_type: "job",
                    target_id: Some(&target.job_id.to_string()),
                    detail: json!({"queue_cleanup": true, "reviewed": target}),
                },
            )
            .await?;
        }
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(ids.len())
    }
}

fn queue_cancel_conflict() -> Error {
    Error::conflict(
        "Selected queue jobs changed or have unsettled work. Refresh Jobs and review again.",
    )
}

async fn idle_queue_jobs(
    connection: &mut PgConnection,
    job_ids: &[Uuid],
) -> Result<Vec<QueueCancelPreview>> {
    let rows: Vec<Value> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_08.sql"))
            .bind(job_ids)
            .fetch_all(connection)
            .await
            .map_err(crate::database_error)?;
    if rows.len() != job_ids.len() {
        return Err(queue_cancel_conflict());
    }
    rows.into_iter()
        .map(|row| serde_json::from_value(row).map_err(|_| queue_cancel_conflict()))
        .collect()
}
