//! What each connected computer does: for the page of the progress, and for the apps, which show
//! their own computer beside the others.
use super::progress::{JOB_UNFINISHED, JOBS_WITH_RUN, step};
use crate::{
    base::heard::{HEARD_AT, OPEN_SINCE},
    collection::pace::waiting_computers,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    collection::pace,
    contracts::web::{Computer, ComputerNow, ComputerWait, ComputerWork},
    services::web_views::{JobFacts, waiting},
};
use sqlx::{PgConnection, PgPool, Row};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Why each computer waits for the pace, and which limit it is.
pub(super) type Waits = BTreeMap<Uuid, (pace::Wait, Option<pace::Limited>)>;

pub(super) async fn pace_waits(pool: &PgPool) -> Result<Waits> {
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

pub(super) async fn computers(
    connection: &mut PgConnection,
    waits: &Waits,
) -> Result<Vec<(Uuid, Computer)>> {
    let rows = sqlx::query(
        &format!(
            "SELECT id,name,app_version,{HEARD_AT} AS last_seen_at,coalesce({HEARD_AT}>{OPEN_SINCE},false) AS online
             FROM library.clients computer WHERE kind='desktop' AND enabled AND revoked_at IS NULL ORDER BY lower(name),id"
        ),
    )
    .fetch_all(connection)
    .await
    .map_err(crate::database_error)?;
    Ok(rows
        .iter()
        .map(|row| {
            (
                row.get("id"),
                Computer {
                    id: Some(row.get("id")),
                    said: None,
                    waiting: waits.get(&row.get::<Uuid, _>("id")).map(computer_wait),
                    name: row.get("name"),
                    online: row.get("online"),
                    version: row.get("app_version"),
                    last_seen: row
                        .get::<Option<DateTime<Utc>>, _>("last_seen_at")
                        .map(Into::into),
                },
            )
        })
        .collect())
}

/// What each computer collects, or had last when that is not finished. Work that another computer
/// took over is that one's, and work before a newer run of the same computer is told no more.
async fn works(connection: &mut PgConnection) -> Result<BTreeMap<Uuid, ComputerWork>> {
    let rows = sqlx::query(&format!(
        "SELECT DISTINCT ON (run.agent_id) run.agent_id,p.username,p.download_folder_name AS folder,
         j.state,j.not_before,coalesce(run.alive,false) AS alive,run.error_type,
         p.enabled AND p.archived_at IS NULL AND p.deleted_at IS NULL AS profile_on,
         coalesce(a.enabled AND a.verification_status='healthy',false) AS archive_usable,
         ARRAY(SELECT r.progress FROM library.job_runs r WHERE r.job_id=j.id) AS runs
         {JOBS_WITH_RUN} {JOB_UNFINISHED} AND run.id IS NOT NULL
         AND NOT EXISTS (SELECT 1 FROM library.job_runs later
           WHERE later.agent_id=run.agent_id AND later.started_at>run.started_at)
         ORDER BY run.agent_id,run.alive DESC,j.id"
    ))
    .fetch_all(connection)
    .await
    .map_err(crate::database_error)?;
    let now = Utc::now();
    Ok(rows
        .iter()
        .map(|row| {
            let facts = JobFacts {
                state: row.get("state"),
                run_alive: row.get("alive"),
                not_before: row.get("not_before"),
                last_error_type: row.get("error_type"),
                profile_on: row.get("profile_on"),
                archive_usable: row.get("archive_usable"),
            };
            let (reason, until) = waiting(&facts, now).unzip();
            let runs: Vec<Option<serde_json::Value>> = row.get("runs");
            let work = ComputerWork {
                username: row.get("username"),
                folder: row.get("folder"),
                reason,
                until: until.flatten().map(Into::into),
                post: step(&runs, "post"),
                posts: step(&runs, "total"),
            };
            (row.get("agent_id"), work)
        })
        .collect())
}

/// Every connected computer with its work, for the app of `asking`.
pub(super) async fn now(pool: &PgPool, asking: Uuid) -> Result<Vec<ComputerNow>> {
    let waits = pace_waits(pool).await?;
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let mut works = works(&mut transaction).await?;
    let computers = computers(&mut transaction, &waits).await?;
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(computers
        .into_iter()
        .map(|(id, computer)| ComputerNow {
            id,
            own: id == asking,
            name: computer.name,
            online: computer.online,
            last_seen: computer.last_seen,
            waiting: computer.waiting,
            work: works.remove(&id),
            said: None,
            ordered: None,
        })
        .collect())
}
