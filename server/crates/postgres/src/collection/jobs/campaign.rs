//! A campaign is the list of profiles that one press of the button collects, and their order.
use super::{
    conflicts::{claim_conflict, claim_readiness_conflict},
    of_others,
};
use crate::{
    base::audit::{AuditEvent, record, record_job},
    collection::run_order,
};
use chrono::DateTime;
use muselens_core::{
    Error, Result,
    base::refusals::Refusal,
    contracts::{jobs::ClaimRequest, web::ProfilePriority},
    photos::media::CLIENT_EXECUTION,
    setup::configuration::ValidatedConfiguration,
};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

/// The claim transaction already holds the global browser scheduling lock.
async fn select_unstarted_batch_job(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    campaign_id: Uuid,
    profile: &str,
) -> Result<bool> {
    let Some(job) = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_51.sql"))
        .bind(agent_id)
        .bind(profile)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
    else {
        return Ok(false);
    };
    let job_id: Uuid = job.try_get("id").map_err(crate::database_error)?;
    let source: Uuid = job.try_get("campaign_id").map_err(crate::database_error)?;
    let position: i32 = job
        .try_get("campaign_position")
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_52.sql"))
        .bind(campaign_id)
        .bind(agent_id)
        .bind(profile)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_53.sql"))
        .bind(campaign_id)
        .bind(source)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_54.sql"))
        .bind(campaign_id)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    record_job(transaction, agent_id, "job.select_queued_profile", job_id, json!({"from_campaign_id": source, "from_position": position, "to_campaign_id": campaign_id}))
    .await?;
    Ok(true)
}

/// End the waiting work of all profiles that are off or were removed.
pub(super) async fn skip_unavailable(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    campaign_id: Uuid,
) -> Result<()> {
    let ended: Vec<Uuid> = sqlx::query_scalar(include_str!(
        "../../../sql/compact/jobs/skip_unavailable.sql"
    ))
    .fetch_all(&mut **transaction)
    .await
    .map_err(crate::database_error)?;
    for job in &ended {
        record_job(
            transaction,
            agent_id,
            "job.skip_unavailable_profile",
            *job,
            json!({"campaign_id": campaign_id}),
        )
        .await?;
    }
    Ok(())
}
/// Why the job that the app says it still holds stands in the way of another one.
pub(super) async fn held_job(
    transaction: &mut Transaction<'_, Postgres>,
    request: &ClaimRequest,
) -> Result<Option<String>> {
    let Some(held) = request.capabilities["held_job"]
        .as_str()
        .and_then(|job| Uuid::parse_str(job).ok())
    else {
        return Ok(None);
    };
    sqlx::query_scalar(include_str!("../../../sql/compact/jobs/held_job.sql"))
        .bind(request.campaign_id)
        .bind(held)
        .fetch_optional(&mut **transaction)
        .await
        .map(Option::flatten)
        .map_err(crate::database_error)
}
/// Where the photos of a new campaign go. An archive that is only away comes back by itself.
async fn the_archive(
    transaction: &mut Transaction<'_, Postgres>,
    request: &ClaimRequest,
) -> Result<String> {
    let archives: Vec<(String, bool)> =
        sqlx::query_as(include_str!("../../../sql/compact/jobs/jobs_57.sql"))
            .fetch_all(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    let mut healthy = archives.iter().filter(|(_, healthy)| *healthy);
    match (healthy.next(), healthy.next()) {
        (Some((archive, _)), None) => Ok(archive.clone()),
        (None, _) if !archives.is_empty() => Err(claim_readiness_conflict(
            request,
            "claim_archive_unavailable",
        )),
        _ => Err(Error::refused(
            Refusal::ArchiveUnclear,
            "Exactly one healthy server archive is required.",
        )),
    }
}
/// What the jobs of one run have in common.
pub(super) struct Joins {
    pub(super) config: ValidatedConfiguration,
    pub(super) revision: i64,
    pub(super) archive: String,
}
impl Joins {
    /// A new job for a profile, at this place of the run.
    pub(super) async fn add(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        campaign: Uuid,
        candidate: &PgRow,
        position: i32,
    ) -> Result<Uuid> {
        let job_type = if self.config.as_value()["run"]["rescan"] == true {
            "scan"
        } else {
            "sync"
        };
        let id: i64 = candidate.get("id");
        let overrides: Value = candidate.get("overrides");
        self.config.merge(&overrides)?;
        let job_id = Uuid::new_v4();
        let folder: String = candidate.get("folder");
        muselens_core::names::profiles::validate_folder_component(&folder)?;
        let profile =
            json!({"id":id,"username":candidate.get::<String,_>("username"),"folder":folder});
        sqlx::query(include_str!("../../../sql/compact/jobs/jobs_62.sql"))
            .bind(job_id)
            .bind(job_type)
            .bind(id)
            .bind(self.revision)
            .bind(&self.archive)
            .bind(&profile)
            .bind(campaign)
            .bind(position)
            .bind(overrides)
            .bind(CLIENT_EXECUTION)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
        let membership = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_63.sql"))
            .bind(campaign)
            .bind(id)
            .bind(position)
            .bind(candidate.get::<i64, _>("selection_weight") as i32)
            .bind(profile)
            .bind(job_id)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if membership != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Campaign membership changed while scheduling.",
            ));
        }
        Ok(job_id)
    }
}
pub(super) async fn ensure_campaign(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
    chosen: &[i64],
) -> Result<bool> {
    if let Some(existing) = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_55.sql"))
        .bind(request.campaign_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
    {
        if existing.get::<Uuid, _>("agent_id") != agent_id
            || existing.get::<Option<String>, _>("profile_username") != request.profile_username
        {
            return Err(Error::refused(
                Refusal::RunOfAnother,
                "Campaign owner or selector differs from its original request.",
            ));
        }
        return Ok(existing.get::<String, _>("state") == "exhausted");
    }
    if let Some(profile) = request.profile_username.as_deref()
        && request.human_analysis_enabled
        && request.capabilities["queued_profile_selection_contracts"] == json!([1])
        && select_unstarted_batch_job(transaction, agent_id, request.campaign_id, profile).await?
    {
        return Ok(false);
    }
    let revision = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_56.sql"))
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::SettingsMissing,
                "An active configuration is required to create a campaign.",
            )
        })?;
    let config = ValidatedConfiguration::new(revision.get("document"))?;
    if !config.is_current() {
        return Err(Error::refused(
            Refusal::SettingsOld,
            "Activate current person-only configuration before creating a new campaign.",
        ));
    }
    if !request.human_analysis_enabled {
        return Err(Error::invalid(
            "Person-only analysis cannot be disabled for new campaigns.",
        ));
    }
    let archive = the_archive(transaction, request).await?;
    let candidates = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_59.sql"))
        .bind(&request.profile_username)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if candidates.is_empty() {
        return Err(if request.profile_username.is_some() {
            Error::refused(
                Refusal::ProfileUnknown,
                "Selected profile is unavailable or disabled.",
            )
        } else {
            Error::refused(
                Refusal::ProfilesMissing,
                "No enabled profile is available for this campaign.",
            )
        });
    }
    // Of a run of all. One profile by itself is what the owner, or its own computer, asks for.
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|row| !chosen.contains(&row.get::<i64, _>("id")))
        .collect();
    let selected_count = i32::try_from(candidates.len())
        .map_err(|_| Error::broken("Too many enabled profiles for one campaign."))?;
    let ids: Vec<i64> = candidates.iter().map(|row| row.get("id")).collect();
    of_others::take_over(transaction, agent_id, request, &ids).await?;
    let busy: std::collections::BTreeSet<i64> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_60.sql"))
            .bind(&ids)
            .fetch_all(&mut **transaction)
            .await
            .map_err(crate::database_error)?
            .into_iter()
            .collect();
    if request.profile_username.is_some() && !busy.is_empty() {
        return Err(claim_conflict(
            request,
            Refusal::ProfileTaken,
            "A selected profile already has unfinished work.",
        ));
    }
    let (candidates, skipped): (Vec<_>, Vec<_>) = candidates
        .into_iter()
        .partition(|row| !busy.contains(&row.get::<i64, _>("id")));
    if candidates
        .iter()
        .any(|row| row.get::<Option<String>, _>("folder").is_none())
    {
        return Err(Error::refused(
            Refusal::ProfileFolderless,
            "Every campaign profile requires a destination folder.",
        ));
    }
    let order = if request.profile_username.is_some() {
        ids
    } else {
        let mut profiles = Vec::with_capacity(candidates.len());
        for row in &candidates {
            let resolved = config.merge(&row.get("overrides"))?;
            let date_from = resolved.as_value()["selection"]["date_from"].as_str();
            let synced: Option<String> = row.get("last_successful_sync_at");
            profiles.push(run_order::Candidate {
                id: row.get("id"),
                priority: ProfilePriority::from_weight(row.get("selection_weight")),
                date_from: date_from.map(str::to_owned),
                last_successful_sync: synced
                    .and_then(|at| DateTime::parse_from_rfc3339(&at).ok())
                    .map(|at| at.to_utc()),
            });
        }
        let rescan = config.as_value()["run"]["rescan"] == true;
        run_order::order(transaction, profiles, rescan).await?
    };
    let exhausted = order.is_empty();
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_61.sql"))
        .bind(request.campaign_id)
        .bind(agent_id)
        .bind(&request.profile_username)
        .bind(revision.get::<i64, _>("revision_id"))
        .bind(&archive)
        .bind(selected_count)
        .bind(exhausted)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let joins = Joins {
        config,
        revision: revision.get("revision_id"),
        archive,
    };
    for (index, id) in order.iter().enumerate() {
        let candidate = candidates
            .iter()
            .find(|row| row.get::<i64, _>("id") == *id)
            .ok_or_else(|| Error::internal("The selected campaign profile disappeared."))?;
        joins
            .add(
                transaction,
                request.campaign_id,
                candidate,
                (index + 1) as i32,
            )
            .await?;
    }
    let actor = agent_id.to_string();
    let campaign = request.campaign_id.to_string();
    record(transaction,AuditEvent{actor_type:"agent",actor_id:&actor,action:"campaign.create",target_type:"campaign",target_id:Some(&campaign),detail:json!({"profile_count":order.len(),"selected_profile_count":selected_count,"profile_username":request.profile_username,"human_analysis_enabled":request.human_analysis_enabled})}).await?;
    // Keep each audit payload within the existing 64 KiB database limit.
    let skipped: Vec<String> = skipped.iter().map(|row| row.get("username")).collect();
    for profiles in skipped.chunks(1_000) {
        record(
            transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &actor,
                action: "campaign.skip_unfinished_profiles",
                target_type: "campaign",
                target_id: Some(&campaign),
                detail: json!({"profiles": profiles}),
            },
        )
        .await?;
    }
    Ok(exhausted)
}
