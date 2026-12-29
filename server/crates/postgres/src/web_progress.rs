//! What `GET /web/v1/progress` shows, and the fingerprints behind `/web/v1/events`. Reads
//! only, and nothing about a photo but counts.
use super::pace::waiting_computers;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    contracts::web::{
        Computer, ComputerWait, Problem, ProblemKind, Progress, RunningJob, TodayCounts, WaitingJob,
    },
    pace,
    web_views::{JobFacts, ProgressReader, WatchKind, Watermarks, waiting},
};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use std::{collections::BTreeMap, time::Duration};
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
    /// The problems that the database knows of.
    pub async fn problems(&self) -> Result<Vec<Problem>> {
        let mut connection = self.pool.acquire().await.map_err(super::database_error)?;
        problems(&mut connection).await
    }
    /// How many photos that this server has in hand wait to be saved, and since when. A queue
    /// that moves is none of them for a day. An archive that is away has its own problem.
    /// How many photos of the last half hour were stored at the first try, and how long half of
    /// them took at most. One that waited for a try more says nothing about the archive.
    pub async fn storing(&self) -> Result<(u64, Duration)> {
        let row = sqlx::query(
            "SELECT count(*) AS count,coalesce(extract(epoch FROM percentile_cont(0.5)
              WITHIN GROUP (ORDER BY t.finished_at-t.started_at)),0)::float8 AS seconds
             FROM library.photos p JOIN library.post_photos s ON s.file_id=p.id
             JOIN library.processing_tasks u ON u.asset_id=s.id AND u.kind='upload'
             JOIN library.processing_tasks t ON t.upload_id=u.id AND t.kind='publish'
             WHERE p.added_at>statement_timestamp()-interval '30 minutes' AND p.added_via='collected'
              AND t.state='succeeded' AND t.fence_generation=1
              AND t.finished_at>statement_timestamp()-interval '30 minutes'",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(super::database_error)?;
        let took = Duration::try_from_secs_f64(row.get("seconds")).unwrap_or_default();
        Ok((count(&row, "count")?, took))
    }
    pub async fn stuck_photos(&self) -> Result<Option<(u64, DateTime<Utc>)>> {
        let row = sqlx::query(
            "SELECT count(*) AS count,min(r.updated_at) AS since FROM library.receipts r
             WHERE r.kind='asset' AND r.state IN ('verifying_existing','publishing')
             AND NOT EXISTS (SELECT 1 FROM library.storage_roots a
               WHERE a.enabled AND a.verification_status IS DISTINCT FROM 'healthy')
             AND r.updated_at<statement_timestamp()-CASE WHEN EXISTS (SELECT 1 FROM library.photos p
               WHERE p.added_at>statement_timestamp()-interval '1 hour' AND p.added_via='collected')
               THEN interval '1 day' ELSE interval '1 hour' END",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(super::database_error)?;
        let count = count(&row, "count")?;
        Ok(row
            .get::<Option<DateTime<Utc>>, _>("since")
            .map(|since| (count, since)))
    }
}

/// Midnight in Korea, as an instant. Not `clock_timestamp()`: with that no index can find the rows.
pub(crate) const TODAY: &str =
    "(date_trunc('day',statement_timestamp() AT TIME ZONE 'Asia/Seoul') AT TIME ZONE 'Asia/Seoul')";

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
   WHERE r.job_id=j.id ORDER BY r.attempt_number DESC LIMIT 1) run ON true";
const OPEN: &str = "WHERE j.state IN ('queued','leased','running','processing','paused')";

pub(crate) fn count(row: &PgRow, column: &str) -> Result<u64> {
    u64::try_from(row.get::<i64, _>(column))
        .map_err(|_| Error::conflict("Stored work counts are invalid."))
}

/// How far the posts of a job are, if an app said so in a heartbeat. A run that goes on with it
/// passes the finished posts once more from the first one, so the furthest run counts.
fn step(runs: &[Option<serde_json::Value>], name: &str) -> Option<u32> {
    runs.iter()
        .flatten()
        .filter(|value| value["phase"] == "posts")
        .filter_map(|value| u32::try_from(value[name].as_u64()?).ok())
        .max()
}

/// What the computers collect now, of these profiles or of all.
pub(crate) async fn running(
    connection: &mut PgConnection,
    profiles: Option<&[i64]>,
) -> Result<Vec<RunningJob>> {
    let rows = sqlx::query(&format!(
        "SELECT j.id,j.profile_id,p.username,run.computer,run.started_at,photos.*,
         ARRAY(SELECT r.progress FROM library.job_runs r WHERE r.job_id=j.id) AS runs
         {UNFINISHED} LEFT JOIN LATERAL ({JOB_PHOTOS}) photos ON true
         {OPEN} AND j.state IN ('leased','running') AND run.alive
         AND ($1::bigint[] IS NULL OR j.profile_id=ANY($1)) ORDER BY run.started_at,j.id"
    ))
    .bind(profiles)
    .fetch_all(connection)
    .await
    .map_err(super::database_error)?;
    rows.iter()
        .map(|row| {
            let runs: Vec<Option<serde_json::Value>> = row.get("runs");
            Ok(RunningJob {
                job_id: row.get("id"),
                profile_id: row.get("profile_id"),
                username: row.get("username"),
                computer: row.get::<Option<String>, _>("computer").unwrap_or_default(),
                started_at: row.get::<DateTime<Utc>, _>("started_at").into(),
                post: step(&runs, "post"),
                posts: step(&runs, "total"),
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
        "{UNFINISHED} {OPEN} AND NOT (j.state IN ('leased','running') AND coalesce(run.alive,false))"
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
           WHERE j.state='failed' AND j.finished_at>statement_timestamp()-interval '7 days' AND p.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM library.jobs s WHERE s.profile_id=j.profile_id AND s.state='succeeded'
                 AND s.finished_at>j.finished_at)
           GROUP BY p.id ORDER BY max(j.finished_at) DESC LIMIT 20)
         UNION ALL
         -- Each photo once, and none that a later collection brought.
         (SELECT 'failed_photos',p.username,count(DISTINCT r.asset_id),max(coalesce(r.terminal_at,r.updated_at)) FROM library.receipts r
           JOIN library.jobs j ON j.id=r.job_id JOIN library.profiles p ON p.id=j.profile_id
           JOIN library.post_photos a ON a.id=r.asset_id AND a.status NOT IN ('saved','filtered')
           WHERE r.kind='asset' AND r.state IN ('deferred_error','quarantined') AND p.deleted_at IS NULL
           AND coalesce(r.terminal_at,r.updated_at)>statement_timestamp()-interval '7 days'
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
                files: Vec::new(),
            })
        })
        .collect()
}

async fn today(connection: &mut PgConnection) -> Result<TodayCounts> {
    let row = sqlx::query(&format!(
        "SELECT
         (SELECT count(*) FROM library.photos WHERE added_at>={TODAY} AND added_via='collected') AS saved,
         (SELECT count(*) FROM library.receipts WHERE kind='asset' AND state='filtered'
            AND coalesce(terminal_at,updated_at)>={TODAY}) AS without_person,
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

/// Why each computer waits for the pace, and which limit it is.
type Waits = BTreeMap<Uuid, (pace::Wait, Option<pace::Limited>)>;

async fn pace_waits(pool: &PgPool) -> Result<Waits> {
    Ok(waiting_computers(pool).await?.into_iter().collect())
}

fn computer_wait((wait, limit): &(pace::Wait, Option<pace::Limited>)) -> ComputerWait {
    ComputerWait {
        reason: wait.reason.into(),
        limit: *limit,
        until: wait
            .until
            .and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0))
            .map(Into::into),
    }
}

async fn computers(connection: &mut PgConnection, waits: &Waits) -> Result<Vec<Computer>> {
    let rows = sqlx::query(
        "SELECT id,name,app_version,last_seen_at,coalesce(last_seen_at>clock_timestamp()-interval '2 minutes',false) AS online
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
            version: row.get("app_version"),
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
        let running = running(&mut transaction, None).await?;
        let (waiting, waiting_total) = waiting_jobs(&mut transaction).await?;
        let progress = Progress {
            running,
            waiting,
            waiting_total,
            problems: problems(&mut transaction).await?,
            health: Vec::new(),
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
             {UNFINISHED} LEFT JOIN LATERAL ({JOB_PHOTOS}{COLLECTING}) photos ON true {OPEN}
             UNION ALL
             SELECT 'progress','archive',coalesce(string_agg(concat_ws(':',location_key,enabled,verification_status),
               '|' ORDER BY location_key),'') FROM library.storage_roots
             UNION ALL
             SELECT 'progress','computers',coalesce(string_agg(concat_ws(':',id,
               coalesce(last_seen_at>clock_timestamp()-interval '2 minutes',false)),'|' ORDER BY id),'')
             FROM library.clients WHERE kind='desktop' AND enabled AND revoked_at IS NULL"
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
