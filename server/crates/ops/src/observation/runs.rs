//! The runs of a job, each checked against the archive and its own configuration.
use super::*;

#[derive(Serialize)]
pub struct RunObservation {
    pub run_id: Uuid,
    pub state: String,
    pub fence_generation: i64,
    pub live_lease: bool,
    pub configuration_sha256: String,
    pub archive_binding_verified: bool,
}

/// Refuses a run that names another archive or whose configuration was changed.
pub(super) async fn job_runs(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    archive_uuid: Uuid,
    location: &str,
) -> Result<(Vec<RunObservation>, BTreeMap<Uuid, AnalysisPolicy>)> {
    let runs = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/runs.sql"
    ))
    .bind(job_id)
    .bind(i64::try_from(MAX_RUNS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(runs.len(), MAX_RUNS)?;
    let mut observed_runs = Vec::with_capacity(runs.len());
    let mut run_policies = BTreeMap::new();
    for run in runs {
        let storage: Value = run.try_get("storage_snapshot").map_err(database_failure)?;
        if storage["location_key"].as_str() != Some(location)
            || storage["archive_uuid"]
                .as_str()
                .and_then(|value| Uuid::parse_str(value).ok())
                != Some(archive_uuid)
        {
            return Err(Error::conflict(
                "Observation refused: campaign_archive_binding.",
            ));
        }
        let config =
            ValidatedConfiguration::new(run.try_get("resolved_config").map_err(database_failure)?)?;
        let sha: String = run
            .try_get("resolved_config_sha256")
            .map_err(database_failure)?;
        if canonical::sha256(config.as_value())? != sha {
            return Err(metadata_failure());
        }
        let run_id: Uuid = run.try_get("id").map_err(database_failure)?;
        run_policies.insert(run_id, config.analysis_policy()?);
        observed_runs.push(RunObservation {
            run_id,
            state: run.try_get("state").map_err(database_failure)?,
            fence_generation: run.try_get("fence_generation").map_err(database_failure)?,
            live_lease: run.try_get("live_lease").map_err(database_failure)?,
            configuration_sha256: sha,
            archive_binding_verified: true,
        });
    }
    Ok((observed_runs, run_policies))
}
