//! The check of the NAS before a collection: the claim of a job asks for it and waits, and
//! the archive worker carries it out. It is a task of kind `archive_scan` of that job.
//! Which finished posts are opened again is decided in [`crate::reopened_posts`].
use crate::{database_error, reopened_posts::Reopened};
use muselens_core::{
    Error, Result,
    limits::{CHECK_AGAIN, CHECK_FRESH, CHECK_LEASE},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

/// Whether the collection of a job may start. A check counts only for the folder and the
/// kind of job that it was made for, because a waiting job takes over changed settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    Open,
    /// The check runs or was asked for now.
    Wait,
    /// The NAS could not be read a moment ago.
    Failed,
}
pub(crate) async fn gate(db: &mut PgConnection, job: Uuid, profile: i64) -> Result<Gate> {
    let last: Option<(String, Option<f64>)> = sqlx::query_as(
        "SELECT state,extract(epoch FROM clock_timestamp()-finished_at)::float8 FROM library.processing_tasks
         WHERE kind='archive_scan' AND job_id=$1 AND details=(SELECT jsonb_build_object('folder',
          profile_snapshot->'folder','job_type',job_type) FROM library.jobs WHERE id=$1)
         ORDER BY created_at DESC,id LIMIT 1",
    )
    .bind(job)
    .fetch_optional(&mut *db)
    .await
    .map_err(database_error)?;
    if let Some((state, age)) = last {
        let within = |limit: std::time::Duration| age.is_some_and(|age| age < limit.as_secs_f64());
        match state.as_str() {
            "waiting" | "processing" => return Ok(Gate::Wait),
            "done" if within(CHECK_FRESH) => return Ok(Gate::Open),
            "failed" if within(CHECK_AGAIN) => return Ok(Gate::Failed),
            _ => (),
        }
    }
    sqlx::query(
        "INSERT INTO library.processing_tasks(kind,state,job_id,profile_id,details)
         SELECT 'archive_scan','waiting',$1,$2,jsonb_build_object('folder',profile_snapshot->'folder','job_type',job_type)
         FROM library.jobs WHERE id=$1",
    )
    .bind(job)
    .bind(profile)
    .execute(db)
    .await
    .map_err(database_error)?;
    Ok(Gate::Wait)
}
/// The posts that the last check of this job wants to open again.
pub(crate) async fn reopened(db: &mut PgConnection, job: Uuid) -> Result<Vec<i64>> {
    let posts: Option<Value> = sqlx::query_scalar(
        "SELECT coalesce(result->'reopened','[]') FROM library.processing_tasks
         WHERE kind='archive_scan' AND job_id=$1 AND state='done' AND details=(SELECT jsonb_build_object('folder',
          profile_snapshot->'folder','job_type',job_type) FROM library.jobs WHERE id=$1)
         ORDER BY created_at DESC,id LIMIT 1",
    )
    .bind(job)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    serde_json::from_value(posts.unwrap_or_else(|| json!([])))
        .map_err(|_| Error::conflict("The stored check is invalid."))
}

/// The check that this program carries out until the lease ends.
#[derive(Clone, Debug)]
pub struct ClaimedCheck {
    pub id: Uuid,
    pub fence: i64,
    pub profile: i64,
    /// The profile's folder below the archive.
    pub folder: String,
    pub root: String,
    /// The owner started a full pass.
    pub full_pass: bool,
}
impl ClaimedCheck {
    pub fn reopened(&self) -> Reopened {
        Reopened {
            profile: self.profile,
            full_pass: self.full_pass,
        }
    }
}
#[derive(Clone)]
pub struct ArchiveChecks {
    pool: PgPool,
}
impl ArchiveChecks {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub async fn claim(&self, worker: Uuid, archive: Uuid) -> Result<Option<ClaimedCheck>> {
        let row = sqlx::query(
            "WITH next AS (SELECT t.id,t.details->>'folder' AS folder,j.storage_location_key,t.details->>'job_type' AS job_type
              FROM library.processing_tasks t JOIN library.jobs j ON j.id=t.job_id
              JOIN library.storage_roots r ON r.location_key=j.storage_location_key AND r.archive_uuid=$2
              WHERE t.kind='archive_scan' AND j.state='queued' AND NOT j.cancel_requested
               AND t.details=jsonb_build_object('folder',j.profile_snapshot->'folder','job_type',j.job_type) AND (t.state='waiting' OR (t.state='processing' AND t.lease_expires_at<clock_timestamp()))
              ORDER BY t.created_at,t.id LIMIT 1 FOR UPDATE OF t SKIP LOCKED)
             UPDATE library.processing_tasks t SET state='processing',worker_id=$1,attempt_number=coalesce(attempt_number,0)+1,
              fence_generation=coalesce(fence_generation,0)+1,lease_expires_at=clock_timestamp()+make_interval(secs=>$3),
              last_heartbeat_at=clock_timestamp(),started_at=coalesce(started_at,clock_timestamp())
             FROM next WHERE t.id=next.id RETURNING t.id,t.fence_generation,t.profile_id,next.folder,next.storage_location_key,next.job_type",
        )
        .bind(worker)
        .bind(archive)
        .bind(CHECK_LEASE.as_secs_f64())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_error)?;
        Ok(row.map(|row| ClaimedCheck {
            id: row.get("id"),
            fence: row.get("fence_generation"),
            profile: row.get("profile_id"),
            folder: row.get("folder"),
            root: row.get("storage_location_key"),
            full_pass: row.get::<String, _>("job_type") == "scan",
        }))
    }
    /// False: another program continues this check.
    pub async fn heartbeat(&self, check: &ClaimedCheck) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE library.processing_tasks SET last_heartbeat_at=clock_timestamp(),
              lease_expires_at=clock_timestamp()+make_interval(secs=>$3)
             WHERE id=$1 AND kind='archive_scan' AND state='processing' AND fence_generation=$2",
        )
        .bind(check.id)
        .bind(check.fence)
        .bind(CHECK_LEASE.as_secs_f64())
        .execute(&self.pool)
        .await
        .map_err(database_error)?;
        Ok(done.rows_affected() == 1)
    }
    pub async fn finish(&self, check: &ClaimedCheck, result: Result<Value>) -> Result<bool> {
        let (state, result, error) = match result {
            Ok(result) => ("done", Some(result), None),
            Err(error) => ("failed", None, Some(error)),
        };
        let done = sqlx::query(
            "UPDATE library.processing_tasks SET state=$3,result=$4,error_type=$5,error_message=$6,
              finished_at=clock_timestamp(),lease_expires_at=NULL
             WHERE id=$1 AND kind='archive_scan' AND state='processing' AND fence_generation=$2",
        )
        .bind(check.id)
        .bind(check.fence)
        .bind(state)
        .bind(result)
        .bind(error.as_ref().map(|error| error.code.as_str()))
        .bind(error.as_ref().map(|error| error.message.as_str()))
        .execute(&self.pool)
        .await
        .map_err(database_error)?;
        Ok(done.rows_affected() == 1)
    }
}
