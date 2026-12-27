//! What `GET /web/v1/progress` shows, and the fingerprints behind `/web/v1/events`. Reads
//! only, and nothing about a photo but counts.
use super::pace::waiting_computers;
use chrono::{DateTime, Utc};
use scrapper_core::{
    Error, Result,
    contracts::web::{
        Computer, ComputerWait, PaceReason, Problem, ProblemKind, Progress, RunningJob,
        TodayCounts, WaitingJob,
    },
    pace,
    web_views::{JobFacts, ProgressReader, WatchKind, Watermarks, waiting},
};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Jobs listed as waiting. `waiting_total` counts the rest.
const WAITING: i64 = 50;

#[derive(Clone)]
pub struct ProgressRepository {
    pool: PgPool,
}
impl ProgressRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// Midnight in Korea, as an instant.
pub(crate) const TODAY: &str =
    "(date_trunc('day',clock_timestamp() AT TIME ZONE 'Asia/Seoul') AT TIME ZONE 'Asia/Seoul')";

/// Receipts of one job that still count: a skipped post no longer does.
const JOB_PHOTOS: &str = "SELECT
 count(*) FILTER (WHERE r.state='retained') AS saved,
 count(*) FILTER (WHERE r.state='filtered') AS without_person,
 count(*) FILTER (WHERE r.state IN ('deferred_error','quarantined')) AS failed,
 count(*) FILTER (WHERE r.state NOT IN ('retained','filtered','deferred_error','quarantined')
   AND NOT EXISTS (SELECT 1 FROM library.job_posts s JOIN library.post_photos a ON a.post_id=s.post_id
     WHERE s.job_id=r.job_id AND a.id=r.asset_id AND s.job_state='acquisition_skipped')) AS pending
 FROM library.receipts r WHERE r.kind='asset' AND r.job_id=j.id";

/// Every open page asks for fingerprints again and again, so photos are counted only
/// for the jobs whose counts can move: not for the queue.
const COLLECTING: &str = " AND j.state IN ('leased','running','processing')";

/// Every unfinished job with its latest run. A run is alive while its lease has not ended.
const UNFINISHED: &str = "FROM library.jobs j
 JOIN library.profiles p ON p.id=j.profile_id
 LEFT JOIN library.campaigns g ON g.id=j.campaign_id
 LEFT JOIN library.storage_roots a ON a.location_key=j.storage_location_key
 LEFT JOIN LATERAL (SELECT r.id,r.state IN ('leased','running') AND r.lease_expires_at>clock_timestamp() AS alive,
   r.error_type,r.progress,r.started_at,c.name AS computer FROM library.job_runs r JOIN library.clients c ON c.id=r.agent_id
   WHERE r.job_id=j.id ORDER BY r.attempt_number DESC LIMIT 1) run ON true
 WHERE j.state IN ('queued','leased','running','processing','paused')";

pub(crate) fn count(row: &PgRow, column: &str) -> Result<u64> {
    u64::try_from(row.get::<i64, _>(column))
        .map_err(|_| Error::conflict("Stored work counts are invalid."))
}

/// The post a run is at, if the app said so in its heartbeat.
fn step(progress: Option<&serde_json::Value>, name: &str) -> Option<u32> {
    let progress = progress.filter(|value| value["phase"] == "posts")?;
    u32::try_from(progress[name].as_u64()?).ok()
}

async fn running(connection: &mut PgConnection) -> Result<Vec<RunningJob>> {
    let rows = sqlx::query(&format!(
        "SELECT j.id,j.profile_id,p.username,run.computer,run.started_at,run.progress,photos.*
         {} AND j.state IN ('leased','running') AND run.alive ORDER BY run.started_at,j.id",
        UNFINISHED.replace(
            " WHERE j.state",
            &format!(" LEFT JOIN LATERAL ({JOB_PHOTOS}) photos ON true WHERE j.state")
        )
    ))
    .fetch_all(connection)
    .await
    .map_err(super::database_error)?;
    rows.iter()
        .map(|row| {
            let progress: Option<serde_json::Value> = row.get("progress");
            Ok(RunningJob {
                job_id: row.get("id"),
                profile_id: row.get("profile_id"),
                username: row.get("username"),
                computer: row.get::<Option<String>, _>("computer").unwrap_or_default(),
                started_at: row.get::<DateTime<Utc>, _>("started_at").into(),
                post: step(progress.as_ref(), "post"),
                posts: step(progress.as_ref(), "total"),
                photos_saved: count(row, "saved")?,
                photos_left: count(row, "pending")?,
                photos_without_person: count(row, "without_person")?,
                photos_failed: count(row, "failed")?,
            })
        })
        .collect()
}

/// The first waiting jobs and how many wait.
async fn waiting_jobs(connection: &mut PgConnection) -> Result<(Vec<WaitingJob>, u64)> {
    let idle = format!(
        "{UNFINISHED} AND NOT (j.state IN ('leased','running') AND coalesce(run.alive,false))"
    );
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {idle}"))
        .fetch_one(&mut *connection)
        .await
        .map_err(super::database_error)?;
    let rows = sqlx::query(&format!(
        "SELECT j.id,j.profile_id,p.username,j.state,j.not_before,run.computer,
         CASE WHEN run.id IS NULL THEN j.last_error_type ELSE run.error_type END AS last_error_type,
         p.enabled AND p.archived_at IS NULL AND p.deleted_at IS NULL AS profile_on,
         coalesce(a.enabled AND a.verification_status='healthy',false) AS archive_usable
         {idle} ORDER BY CASE j.state WHEN 'queued' THEN 1 ELSE 0 END,g.created_at,j.campaign_position,j.created_at,j.id
         LIMIT $1"
    ))
    .bind(WAITING)
    .fetch_all(connection)
    .await
    .map_err(super::database_error)?;
    let now = Utc::now();
    let jobs = rows
        .iter()
        .filter_map(|row| {
            let facts = JobFacts {
                state: row.get("state"),
                run_alive: false,
                not_before: row.get("not_before"),
                last_error_type: row.get("last_error_type"),
                profile_on: row.get("profile_on"),
                archive_usable: row.get("archive_usable"),
            };
            let (reason, until) = waiting(&facts, now)?;
            Some(WaitingJob {
                job_id: row.get("id"),
                profile_id: row.get("profile_id"),
                username: row.get("username"),
                reason,
                until: until.map(Into::into),
                computer: row.get("computer"),
            })
        })
        .collect();
    let total =
        u64::try_from(total).map_err(|_| Error::conflict("Stored work counts are invalid."))?;
    Ok((jobs, total))
}

async fn problems(connection: &mut PgConnection) -> Result<Vec<Problem>> {
    let rows = sqlx::query(
        "(SELECT 'archive' AS kind,NULL::text AS username,count(*) AS count,max(a.last_verified_at) AS at
           FROM library.storage_roots a
           WHERE (a.enabled AND a.verification_status IS DISTINCT FROM 'healthy')
              OR (NOT a.enabled AND EXISTS (SELECT 1 FROM library.jobs j WHERE j.storage_location_key=a.location_key
                    AND j.state IN ('queued','leased','running','processing','paused')))
           HAVING count(*)>0)
         UNION ALL
         (SELECT 'failed_job',p.username,count(*),max(j.finished_at) FROM library.jobs j
           JOIN library.profiles p ON p.id=j.profile_id
           WHERE j.state='failed' AND j.finished_at>clock_timestamp()-interval '7 days' AND p.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM library.jobs s WHERE s.profile_id=j.profile_id AND s.state='succeeded'
                 AND s.finished_at>j.finished_at)
           GROUP BY p.id ORDER BY max(j.finished_at) DESC LIMIT 20)
         UNION ALL
         (SELECT 'failed_photos',p.username,count(*),max(coalesce(r.terminal_at,r.updated_at)) FROM library.receipts r
           JOIN library.jobs j ON j.id=r.job_id JOIN library.profiles p ON p.id=j.profile_id
           WHERE r.kind='asset' AND r.state IN ('deferred_error','quarantined') AND p.deleted_at IS NULL
           AND coalesce(r.terminal_at,r.updated_at)>clock_timestamp()-interval '7 days'
           GROUP BY p.id ORDER BY max(coalesce(r.terminal_at,r.updated_at)) DESC LIMIT 20)",
    )
    .fetch_all(connection)
    .await
    .map_err(super::database_error)?;
    rows.iter()
        .map(|row| {
            Ok(Problem {
                kind: match row.get::<String, _>("kind").as_str() {
                    "archive" => ProblemKind::Archive,
                    "failed_job" => ProblemKind::FailedJob,
                    _ => ProblemKind::FailedPhotos,
                },
                username: row.get("username"),
                count: count(row, "count")?,
                at: row.get::<Option<DateTime<Utc>>, _>("at").map(Into::into),
            })
        })
        .collect()
}

async fn today(connection: &mut PgConnection) -> Result<TodayCounts> {
    let row = sqlx::query(&format!(
        "SELECT
         (SELECT count(*) FROM library.photos WHERE added_at>={TODAY} AND added_via='collected') AS saved,
         (SELECT count(*) FROM library.receipts WHERE kind='asset' AND state='filtered'
            AND terminal_at>={TODAY}) AS without_person,
         (SELECT count(*) FROM library.receipts WHERE kind='asset' AND state IN ('deferred_error','quarantined')
            AND coalesce(terminal_at,updated_at)>={TODAY}) AS failed,
         (SELECT count(DISTINCT profile_id) FROM library.jobs WHERE state='succeeded'
            AND finished_at>={TODAY}) AS finished"
    ))
    .fetch_one(connection)
    .await
    .map_err(super::database_error)?;
    Ok(TodayCounts {
        photos_saved: count(&row, "saved")?,
        photos_without_person: count(&row, "without_person")?,
        photos_failed: count(&row, "failed")?,
        profiles_finished: count(&row, "finished")?,
    })
}

async fn pace_waits(pool: &PgPool) -> Result<BTreeMap<Uuid, pace::Wait>> {
    Ok(waiting_computers(pool).await?.into_iter().collect())
}

fn computer_wait(wait: &pace::Wait) -> ComputerWait {
    ComputerWait {
        reason: match wait.reason {
            pace::WaitReason::Limit => PaceReason::Limit,
            pace::WaitReason::Rest => PaceReason::Rest,
            pace::WaitReason::SlowDown => PaceReason::SlowDown,
            pace::WaitReason::Stopped => PaceReason::Stopped,
        },
        until: wait
            .until
            .and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0))
            .map(Into::into),
    }
}

async fn computers(
    connection: &mut PgConnection,
    waits: &BTreeMap<Uuid, pace::Wait>,
) -> Result<Vec<Computer>> {
    let rows = sqlx::query(
        "SELECT id,name,last_seen_at,coalesce(last_seen_at>clock_timestamp()-interval '2 minutes',false) AS online
         FROM library.clients WHERE kind='desktop' AND enabled AND revoked_at IS NULL ORDER BY lower(name),id",
    )
    .fetch_all(connection)
    .await
    .map_err(super::database_error)?;
    Ok(rows
        .iter()
        .map(|row| Computer {
            waiting: waits.get(&row.get::<Uuid, _>("id")).map(computer_wait),
            name: row.get("name"),
            online: row.get("online"),
            last_seen: row
                .get::<Option<DateTime<Utc>>, _>("last_seen_at")
                .map(Into::into),
        })
        .collect())
}

#[async_trait::async_trait]
impl ProgressReader for ProgressRepository {
    async fn progress(&self) -> Result<Progress> {
        let waits = pace_waits(&self.pool).await?;
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let running = running(&mut transaction).await?;
        let (waiting, waiting_total) = waiting_jobs(&mut transaction).await?;
        let progress = Progress {
            running,
            waiting,
            waiting_total,
            problems: problems(&mut transaction).await?,
            today: today(&mut transaction).await?,
            computers: computers(&mut transaction, &waits).await?,
        };
        transaction.commit().await.map_err(super::database_error)?;
        Ok(progress)
    }

    async fn watermarks(&self) -> Result<Watermarks> {
        // A heartbeat time alone is no change. A lease or a wait that ends is one.
        let rows = sqlx::query(&format!(
            "SELECT 'profile' AS kind,id::text AS id,
               concat_ws('|',row_version,deleted_at IS NOT NULL) AS mark
             FROM library.profiles WHERE settings_updated_at IS NOT NULL
             UNION ALL
             SELECT 'progress',j.id::text,concat_ws('|',j.state,j.not_before<=clock_timestamp(),j.last_error_type,
               run.id,run.alive,run.progress::text,photos.saved,photos.without_person,photos.failed,photos.pending)
             {}
             UNION ALL
             SELECT 'progress','archive',coalesce(string_agg(concat_ws(':',location_key,enabled,verification_status),
               '|' ORDER BY location_key),'') FROM library.storage_roots
             UNION ALL
             SELECT 'progress','computers',coalesce(string_agg(concat_ws(':',id,
               coalesce(last_seen_at>clock_timestamp()-interval '2 minutes',false)),'|' ORDER BY id),'')
             FROM library.clients WHERE kind='desktop' AND enabled AND revoked_at IS NULL",
            UNFINISHED.replace(
                " WHERE j.state",
                &format!(" LEFT JOIN LATERAL ({JOB_PHOTOS}{COLLECTING}) photos ON true WHERE j.state")
            )
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(super::database_error)?;
        let waits = pace_waits(&self.pool).await?;
        let pace = (
            (WatchKind::Progress, "pace".to_owned()),
            format!("{waits:?}"),
        );
        Ok(rows
            .iter()
            .map(|row| {
                let kind = if row.get::<String, _>("kind") == "profile" {
                    WatchKind::Profile
                } else {
                    WatchKind::Progress
                };
                ((kind, row.get("id")), row.get("mark"))
            })
            .chain([pace])
            .collect())
    }
}
