//! Profiles that a computer collects from by itself are left out of a run of all, unless nobody
//! came for them in days.
use super::campaign::Joins;
use crate::{base::audit::record_job, collection::chosen::ForAll, database_error};
use muselens_core::{
    Result, contracts::jobs::ClaimRequest, setup::configuration::ValidatedConfiguration,
};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

/// Before a run of all gets its next profile. One that was begun stays, and is finished by
/// whoever comes to it first.
pub(super) async fn sort_out(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
    all: &ForAll,
) -> Result<()> {
    for (sql, action, profiles) in [
        (
            include_str!("../../../sql/compact/jobs/leave_chosen.sql"),
            "job.leave_chosen_profile",
            &all.held,
        ),
        (
            include_str!("../../../sql/compact/jobs/take_late.sql"),
            "job.take_late_profile",
            &all.late,
        ),
    ] {
        if profiles.is_empty() {
            continue;
        }
        let jobs: Vec<Uuid> = sqlx::query_scalar(sql)
            .bind(request.campaign_id)
            .bind(profiles)
            .fetch_all(&mut **transaction)
            .await
            .map_err(database_error)?;
        for job in jobs {
            let detail = json!({"campaign_id": request.campaign_id});
            record_job(transaction, agent_id, action, job, detail).await?;
        }
    }
    add_late(transaction, agent_id, request, &all.late).await
}

/// Those that this run never had, because their computer had them when it began.
async fn add_late(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
    late: &[i64],
) -> Result<()> {
    if late.is_empty() {
        return Ok(());
    }
    let Some(run) = sqlx::query(include_str!("../../../sql/compact/jobs/open_run.sql"))
        .bind(request.campaign_id)
        .bind(agent_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?
    else {
        return Ok(());
    };
    let joins = Joins {
        config: ValidatedConfiguration::new(run.get("document"))?,
        revision: run.get("config_revision_id"),
        archive: run.get("storage_location_key"),
    };
    let last: i32 = run.get("last");
    let candidates = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_59.sql"))
        .bind(None::<&str>)
        .fetch_all(&mut **transaction)
        .await
        .map_err(database_error)?;
    let had: Vec<i64> = sqlx::query_scalar(
        "SELECT profile_id FROM library.jobs WHERE profile_id=ANY($2)
         AND (campaign_id=$1 OR state IN ('queued','leased','running','processing','paused'))",
    )
    .bind(request.campaign_id)
    .bind(late)
    .fetch_all(&mut **transaction)
    .await
    .map_err(database_error)?;
    let new = candidates.iter().filter(|row| {
        let id = row.get("id");
        late.contains(&id) && !had.contains(&id) && row.get::<Option<String>, _>("folder").is_some()
    });
    for (candidate, position) in new.zip(last + 1..) {
        let job = joins
            .add(transaction, request.campaign_id, candidate, position)
            .await?;
        let detail = json!({"campaign_id": request.campaign_id});
        record_job(transaction, agent_id, "job.take_late_profile", job, detail).await?;
    }
    Ok(())
}
