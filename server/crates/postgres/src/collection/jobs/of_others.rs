//! Work that another computer left unfinished, or this one before it lost its files. Its profile
//! would wait for that computer forever, even if it never comes back.
use super::conflicts::{claim_conflict, claim_readiness_conflict};
use crate::base::audit::record_job;
use muselens_core::{
    Error, Result,
    base::{limits::COMPUTER_GONE, refusals::Refusal},
    contracts::jobs::ClaimRequest,
};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

/// Ends the unfinished work of other computers for these profiles, so that this computer goes
/// on with it: what was accepted stays, and a new job takes the posts that are not finished.
/// The owner chose the one profile of a request, so any computer that is not at it right now
/// lets go of it, also this one with a run that it does not name. A run of all profiles takes
/// over from computers that are gone. Of this computer it takes what never started, and what it
/// says that it has no files of any more: those profiles would be left out of every run of all.
pub(super) async fn take_over(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
    profiles: &[i64],
) -> Result<()> {
    let chosen = request.profile_username.is_some();
    let left = sqlx::query(include_str!("../../../sql/compact/jobs/of_others.sql"))
        .bind(agent_id)
        .bind(profiles)
        .bind((!chosen).then_some(COMPUTER_GONE.as_secs_f64()))
        .bind(kept(request))
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let mut ended = Vec::new();
    for job in left {
        let id: Uuid = job.get("id");
        let reason = match job.get("state") {
            "leased" | "running" => "browser_busy",
            // The server is still saving what that computer brought.
            "processing" => "claim_processing",
            _ if pending(transaction, id).await? => "claim_processing",
            _ => {
                ended.push((id, job.get::<Uuid, _>("computer")));
                continue;
            }
        };
        if chosen {
            return Err(refusal(request, reason));
        }
    }
    let ids: Vec<Uuid> = ended.iter().map(|(id, _)| *id).collect();
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_07.sql"))
        .bind(&ids)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    for (id, computer) in ended {
        let detail = json!({"from": computer, "campaign_id": request.campaign_id});
        record_job(transaction, agent_id, "job.take_over", id, detail).await?;
    }
    Ok(())
}

/// The unfinished runs that this computer still has files of. An older app does not say it.
fn kept(request: &ClaimRequest) -> Option<Vec<Uuid>> {
    request.capabilities["kept_campaigns"]
        .as_array()?
        .iter()
        .map(|id| Uuid::parse_str(id.as_str()?).ok())
        .collect()
}

/// Whether the server still works on photos of this job.
async fn pending(transaction: &mut Transaction<'_, Postgres>, job: Uuid) -> Result<bool> {
    let counts = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_25.sql"))
        .bind(job)
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(counts.get::<i64, _>("pending") > 0)
}

fn refusal(request: &ClaimRequest, reason: &str) -> Error {
    match reason {
        "browser_busy" => claim_conflict(
            request,
            Refusal::ProfileTaken,
            "Another computer is collecting this profile right now.",
        )
        .with_code(Refusal::PlacesTaken.code()),
        reason => claim_readiness_conflict(request, reason),
    }
}
