//! Audited idle processing transitions never rewrite accepted reports or their runs.
use crate::{
    base::{
        audit::{AuditEvent, record},
        idempotency::{self, MutationIdentity, ReplayDecoration},
    },
    profiles::configurations::intern_configuration_revision,
};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    contracts::{
        Validate,
        jobs::ConfigurationSnapshot,
        jobs::{ProcessingUpgradeRequest, ProcessingUpgradeResponse},
    },
    photos::processing::validate_capabilities,
    services::control::{AuthenticatedAgent, MutationReply},
    setup::configuration::ValidatedConfiguration,
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

pub(crate) async fn upgrade(
    pool: &PgPool,
    job_id: Uuid,
    agent: &AuthenticatedAgent,
    request: &ProcessingUpgradeRequest,
    key: Uuid,
) -> Result<MutationReply<ProcessingUpgradeResponse>> {
    request.validate()?;
    let mut body = serde_json::to_value(request)
        .map_err(|_| Error::invalid("Processing upgrade cannot be encoded."))?;
    body["job_id"] = json!(job_id);
    let digest = canonical::request_digest("job.processing_upgrade", &body)?;
    let identity = MutationIdentity {
        agent_id: agent.id,
        request_id: key,
        operation: "job.processing_upgrade",
        request_sha256: &digest,
    };
    let mut tx = pool.begin().await.map_err(crate::database_error)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
        .execute(&mut *tx)
        .await
        .map_err(crate::database_error)?;
    if let Some(replay) = idempotency::load(&mut tx, &identity, ReplayDecoration::Exact).await? {
        tx.commit().await.map_err(crate::database_error)?;
        return Ok(MutationReply::Replayed(replay));
    }
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::base::expiry::BROWSER_LOCK)
        .execute(&mut *tx)
        .await
        .map_err(crate::database_error)?;
    let campaign = sqlx::query(include_str!(
        "../../sql/compact/jobs/processing_upgrade_01.sql"
    ))
    .bind(request.campaign_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(crate::database_error)?
    .ok_or_else(|| Error::refused(Refusal::RunUnknown, "Campaign does not exist."))?;
    if campaign.get::<Uuid, _>("agent_id") != agent.id
        || campaign.get::<String, _>("state") != "open"
    {
        return Err(Error::refused(
            Refusal::RunOver,
            "Upgrade requires the owning agent and open campaign.",
        ));
    }
    crate::base::expiry::expire_upgrade_lease(
        &mut tx,
        request.campaign_id,
        job_id,
        request.previous_run_id,
    )
    .await?;
    let jobs = sqlx::query(include_str!(
        "../../sql/compact/jobs/processing_upgrade_02.sql"
    ))
    .bind(request.campaign_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(crate::database_error)?;
    if !jobs.iter().any(|job| job.get::<Uuid, _>("id") == job_id) {
        return Err(Error::refused(
            Refusal::JobOver,
            "The job to upgrade ended already.",
        ));
    }
    if jobs
        .iter()
        .any(|job| job.get::<String, _>("state") != "queued")
    {
        return Err(Error::refused(
            Refusal::JobInUse,
            "Upgrade requires unfinished idle queued jobs.",
        ));
    }
    let ids: Vec<Uuid> = jobs.iter().map(|job| job.get("id")).collect();
    let busy: bool = sqlx::query_scalar(include_str!(
        "../../sql/compact/jobs/processing_upgrade_03.sql"
    ))
    .bind(&ids)
    .fetch_one(&mut *tx)
    .await
    .map_err(crate::database_error)?;
    if busy {
        return Err(Error::refused(
            Refusal::JobUnsettled,
            "Upgrade requires all prior receipts, uploads and worker tasks to settle.",
        ));
    }
    let prior = prior_run(&mut tx, job_id, agent.id, request).await?;
    let actor = agent.id.to_string();
    let mut response = None;
    for job in jobs {
        let id: Uuid = job.get("id");
        let old = ValidatedConfiguration::new(job.get("document"))?
            .merge(&job.get::<Value, _>("config_overrides_snapshot"))?;
        let old_policy = old.analysis_policy()?;
        if old_policy.contract_version != 1
            || old_policy.model_manifest_sha256 != request.previous_model_manifest_sha256
        {
            return Err(Error::refused(
                Refusal::JobDiffers,
                "Campaign identities differ from the requested processing upgrade.",
            ));
        }
        let next = old.upgrade_person_processing()?;
        let policy = next.analysis_policy()?;
        policy.validate_supported()?;
        if policy.model_manifest_sha256 != request.model_manifest_sha256 {
            return Err(Error::refused(
                Refusal::ModelUnapproved,
                "Requested person model is not approved.",
            ));
        }
        validate_capabilities(&request.capabilities, &policy)?;
        let old_hash = canonical::sha256(old.as_value())?;
        let next_hash = canonical::sha256(next.as_value())?;
        let (revision, _) = intern_configuration_revision(
            &mut tx,
            &next,
            &actor,
            Some("Audited person-only processing upgrade"),
        )
        .await?;
        let revision = revision.id;
        let browser = muselens_core::setup::scheduling::resolve_claim_browser(
            &agent.os_name,
            next.as_value()["browser"]["provider"]
                .as_str()
                .ok_or_else(|| Error::invalid("Pinned browser is missing."))?,
            request.capabilities["browser"]
                .as_str()
                .ok_or_else(|| Error::invalid("Actual browser capability is required."))?,
            &request.capabilities,
            &request.capabilities,
        )?;
        let projection =
            ConfigurationSnapshot::decode(next.agent_envelope(revision, Some(&browser))?)?;
        if id == job_id {
            if old_hash != prior.get::<String, _>("resolved_config_sha256") {
                return Err(Error::refused(
                    Refusal::JobDiffers,
                    "Job configuration differs from the preserved run.",
                ));
            }
            response = Some(ProcessingUpgradeResponse {
                campaign_id: request.campaign_id,
                job_id,
                previous_run_id: request.previous_run_id,
                previous_configuration_sha256: ConfigurationSnapshot::decode(old.agent_envelope(
                    job.get("config_revision_id"),
                    Some(&prior.get::<String, _>("browser_name")),
                )?)?
                .sha256,
                configuration_sha256: projection.sha256.clone(),
                previous_policy_sha256: old_policy.policy_sha256.clone(),
                policy: policy.clone(),
                previous_model_manifest_sha256: old_policy.model_manifest_sha256.clone(),
                model_manifest_sha256: policy.model_manifest_sha256.clone(),
                configuration_revision_id: revision,
                upgraded_job_count: ids.len() as i64,
            });
        }
        sqlx::query(include_str!(
            "../../sql/compact/jobs/processing_upgrade_05.sql"
        ))
        .bind(revision)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(crate::database_error)?;
        record(&mut tx,AuditEvent{actor_type:"agent",actor_id:&actor,action:"job.processing_upgrade",target_type:"job",target_id:Some(&id.to_string()),detail:json!({"campaign_id":request.campaign_id,"previous_resolved_configuration_sha256":old_hash,"resolved_configuration_sha256":next_hash,"configuration_sha256":projection.sha256,"previous_policy_sha256":old_policy.policy_sha256,"policy_sha256":policy.policy_sha256,"previous_model_manifest_sha256":old_policy.model_manifest_sha256,"model_manifest_sha256":policy.model_manifest_sha256,"configuration_revision_id":revision,"previous_browser":prior.get::<String,_>("browser_name"),"browser":browser})}).await?;
    }
    let response = response
        .ok_or_else(|| Error::refused(Refusal::JobDiffers, "Preserved job was not upgraded."))?;
    idempotency::accept(tx, &identity, response).await
}

/// The run that the app remembers, as the server recorded it.
async fn prior_run(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    agent_id: Uuid,
    request: &ProcessingUpgradeRequest,
) -> Result<PgRow> {
    let prior = sqlx::query(include_str!(
        "../../sql/compact/jobs/processing_upgrade_04.sql"
    ))
    .bind(job_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(crate::database_error)?
    .ok_or_else(|| {
        Error::refused(
            Refusal::JobDiffers,
            "Upgrade requires the preserved prior run.",
        )
    })?;
    if prior.get::<Uuid, _>("id") != request.previous_run_id
        || prior.get::<Uuid, _>("agent_id") != agent_id
    {
        return Err(Error::refused(
            Refusal::JobDiffers,
            "Upgrade differs from the preserved prior run.",
        ));
    }
    let prior_policy =
        ValidatedConfiguration::new(prior.get("resolved_config"))?.analysis_policy()?;
    if prior_policy.contract_version != 1
        || prior_policy.model_manifest_sha256 != request.previous_model_manifest_sha256
    {
        return Err(Error::refused(
            Refusal::JobDiffers,
            "Upgrade differs from the historical model identity.",
        ));
    }
    Ok(prior)
}
