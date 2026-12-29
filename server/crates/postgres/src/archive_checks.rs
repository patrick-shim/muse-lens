//! The check of the NAS before a collection: the claim of a job asks for it and waits, and
//! the archive worker carries it out. It is a task of kind `archive_scan` of that job.
//! Which finished posts are opened again is decided in [`crate::reopened_posts`].
use crate::{
    audit::{AuditEvent, record},
    database_error,
    maintenance::standstill,
    reopened_posts::Reopened,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    contracts::web::{Problem, ProblemKind},
    limits::{CHECK_AGAIN, CHECK_FRESH, CHECK_LEASE},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

/// So many damaged files of a profile are named. All of them are in the log of the check.
const DAMAGED_SHOWN: usize = 5;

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
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    crate::bell::ring(db).await?;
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
    /// The NAS has this folder under another case or Unicode form. The profile, its waiting
    /// job and this check take over that spelling together. The profile can have it already from
    /// the check of another job.
    pub async fn respell(&self, pool: &PgPool, folder: String) -> Result<Self> {
        let mut db = pool.begin().await.map_err(database_error)?;
        sqlx::query(crate::directory_sql::LOCK)
            .execute(&mut *db)
            .await
            .map_err(database_error)?;
        let done: Option<i64> = sqlx::query_scalar(
            "WITH task AS (UPDATE library.processing_tasks SET details=details||jsonb_build_object('folder',$3::text)
              WHERE id=$1 AND kind='archive_scan' AND state='processing' AND fence_generation=$2 RETURNING job_id,profile_id),
             job AS (UPDATE library.jobs j SET profile_snapshot=j.profile_snapshot||jsonb_build_object('folder',$3::text)
              FROM task WHERE j.id=task.job_id AND j.state='queued' AND j.profile_snapshot->>'folder'=$4 RETURNING j.profile_id)
             UPDATE library.profiles p SET download_folder_name=$3,row_version=p.row_version+1,
              updated_by='archive-check',settings_updated_at=clock_timestamp()
             FROM job WHERE p.id=job.profile_id AND p.download_folder_name IN ($3,$4) RETURNING p.id",
        )
        .bind(self.id)
        .bind(self.fence)
        .bind(&folder)
        .bind(&self.folder)
        .fetch_optional(&mut *db)
        .await
        .map_err(database_error)?;
        let Some(profile) = done else {
            // The owner chose another folder in between, or the job is over.
            return Err(Error::unavailable("The folder changed during its check."));
        };
        record(
            &mut db,
            AuditEvent {
                actor_type: "server",
                actor_id: "archive-check",
                action: "profile.respell",
                target_type: "profile",
                target_id: Some(&profile.to_string()),
                detail: json!({"folder":folder,"previous_folder":self.folder}),
            },
        )
        .await?;
        db.commit().await.map_err(database_error)?;
        Ok(Self {
            folder,
            ..self.clone()
        })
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
        if standstill(&self.pool).await?.is_some() {
            return Ok(None);
        }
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
    /// The photos that the last check of each profile found damaged.
    pub async fn damaged(&self) -> Result<Vec<Problem>> {
        let rows = sqlx::query(
            "SELECT * FROM (SELECT DISTINCT ON (t.profile_id) p.username,t.finished_at,t.result->'damaged' AS damaged
              FROM library.processing_tasks t JOIN library.profiles p ON p.id=t.profile_id
              WHERE t.kind='archive_scan' AND t.state='done' AND p.deleted_at IS NULL
              ORDER BY t.profile_id,t.finished_at DESC) last
             WHERE jsonb_array_length(coalesce(damaged,'[]'))>0 ORDER BY finished_at DESC LIMIT 20",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(database_error)?;
        rows.iter()
            .map(|row| {
                let mut files: Vec<String> = serde_json::from_value(row.get("damaged"))
                    .map_err(|_| Error::internal("The stored check is invalid."))?;
                let count = files.len() as u64;
                files.truncate(DAMAGED_SHOWN);
                Ok(Problem {
                    kind: ProblemKind::DamagedPhotos,
                    username: row.get("username"),
                    count,
                    at: Some(row.get::<DateTime<Utc>, _>("finished_at").into()),
                    files,
                })
            })
            .collect()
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
