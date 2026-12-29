//! One campaign that was asked for exactly this profile.
use super::*;

#[derive(Serialize)]
pub struct CampaignObservation {
    pub campaign_id: Uuid,
    pub campaign_state: String,
    pub job_id: Uuid,
    pub job_state: String,
    pub cancel_requested: bool,
    pub discovery_closed: bool,
    pub reached_end: bool,
    pub browser_sealed: bool,
    pub archive_binding_verified: bool,
    pub pinned_policy: Value,
    pub original_campaign_policy: Value,
    pub runs: Vec<RunObservation>,
    pub counts: BTreeMap<String, u64>,
    pub post_states: BTreeMap<String, u64>,
    pub registered_posts: u64,
    pub sealed_posts: u64,
    pub noncontiguous_sealed_posts: u64,
    pub post_identity_sha256: String,
    pub report_identity_sha256: String,
    pub analysis: AnalysisObservation,
    pub person_analysis: PersonAnalysisObservation,
    pub deferred_posts: Vec<DeferredPostObservation>,
    pub pending_receipts: Vec<PendingReceiptObservation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ownership_skipped_posts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub acquisition_skipped_posts: Vec<DeferredPostObservation>,
}
pub(super) async fn observe_campaign(
    tx: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    profile_id: i64,
    profile: &str,
    archive_uuid: Uuid,
    location: &str,
    candidate_ids: &[i64],
) -> Result<CampaignObservation> {
    let rows = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/campaign.sql"
    ))
    .bind(campaign_id)
    .bind(profile_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    if rows.len() != 1 {
        return Err(Error::not_found(
            "The campaign does not bind exactly one selected profile job.",
        ));
    }
    let row = &rows[0];
    if row
        .try_get::<Option<String>, _>("profile_username")
        .map_err(database_failure)?
        .as_deref()
        != Some(profile)
        || row
            .try_get::<i32, _>("profile_count")
            .map_err(database_failure)?
            != 1
    {
        return Err(Error::conflict(
            "A targeted campaign for the exact profile is required.",
        ));
    }
    let job_id: Uuid = row.try_get("job_id").map_err(database_failure)?;
    if row
        .try_get::<String, _>("job_storage_location_key")
        .map_err(database_failure)?
        != location
        || row
            .try_get::<String, _>("campaign_storage_location_key")
            .map_err(database_failure)?
            != location
    {
        return Err(Error::conflict(
            "Observation refused: campaign_archive_binding.",
        ));
    }
    let base: Value = row.try_get("document").map_err(database_failure)?;
    let config_sha: String = row.try_get("document_sha256").map_err(database_failure)?;
    let overrides: Value = row
        .try_get("config_overrides_snapshot")
        .map_err(database_failure)?;
    let pinned = policy(
        base,
        &config_sha,
        &overrides,
        row.try_get("config_revision_id")
            .map_err(database_failure)?,
    )?;
    let original = policy(
        row.try_get("original_document").map_err(database_failure)?,
        &row.try_get::<String, _>("original_document_sha256")
            .map_err(database_failure)?,
        &json!({}),
        row.try_get("original_revision_id")
            .map_err(database_failure)?,
    )?;
    let (runs, run_policies) = job_runs(tx, job_id, archive_uuid, location).await?;
    let posts = job_posts(tx, job_id).await?;
    let job_counts = counts(
        sqlx::query_scalar(include_str!(
            "../../../../operations/sql/observation/compact/job_counts.sql"
        ))
        .bind(job_id)
        .bind(candidate_ids)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_failure)?,
    )?;
    if job_counts.get("retained_proof_errors") != Some(&0) {
        return Err(Error::conflict(
            "Observation refused: campaign_retained_proof.",
        ));
    }
    if job_counts.get("report_binding_errors") != Some(&0) {
        return Err(Error::conflict(
            "Observation refused: campaign_report_binding.",
        ));
    }
    let reports = job_reports(tx, job_id, &run_policies).await?;
    let pending_receipts = pending_receipts(tx, campaign_id, job_id).await?;
    if job_counts.get("receipt_pending").copied()
        != Some(u64::try_from(pending_receipts.len()).map_err(|_| metadata_failure())?)
    {
        return Err(metadata_failure());
    }
    Ok(CampaignObservation {
        campaign_id,
        campaign_state: row.try_get("campaign_state").map_err(database_failure)?,
        job_id,
        job_state: row.try_get("job_state").map_err(database_failure)?,
        cancel_requested: row.try_get("cancel_requested").map_err(database_failure)?,
        discovery_closed: row
            .try_get::<Option<bool>, _>("discovery_closed")
            .map_err(database_failure)?
            .unwrap_or(false),
        reached_end: row
            .try_get::<Option<bool>, _>("reached_end")
            .map_err(database_failure)?
            .unwrap_or(false),
        browser_sealed: row.try_get("browser_sealed").map_err(database_failure)?,
        archive_binding_verified: true,
        pinned_policy: pinned,
        original_campaign_policy: original,
        runs,
        counts: job_counts,
        post_states: posts.states,
        registered_posts: posts.registered,
        sealed_posts: posts.sealed,
        noncontiguous_sealed_posts: posts.noncontiguous,
        post_identity_sha256: posts.identity_sha256,
        report_identity_sha256: reports.identity_sha256,
        analysis: reports.analysis,
        person_analysis: reports.person_analysis,
        deferred_posts: posts.deferred,
        pending_receipts,
        ownership_skipped_posts: posts.ownership_skipped,
        acquisition_skipped_posts: posts.acquisition_skipped,
    })
}
