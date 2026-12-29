//! Canonical media hydration and explicit history context construction.
use crate::database_error;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    names::profiles::validate_folder_component,
    photos::media::{ByteIdentity, MediaWorkScope, ProcessingReport, PublishedFile},
    setup::configuration::ValidatedConfiguration,
};
use serde_json::Value;
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

pub(super) fn identity(row: &PgRow) -> Result<ByteIdentity> {
    let size: i64 = row.try_get("byte_size").map_err(database_error)?;
    let result = ByteIdentity {
        byte_size: u64::try_from(size)
            .map_err(|_| Error::conflict("Stored byte size is invalid."))?,
        sha256: row.try_get("sha256").map_err(database_error)?,
        sha512: row.try_get("sha512").map_err(database_error)?,
        blake3: row.try_get("blake3").map_err(database_error)?,
    };
    result.validate()?;
    Ok(result)
}

pub(super) fn pending_archive_proof(row: &PgRow) -> Result<Option<PublishedFile>> {
    row.try_get::<Option<Value>, _>("pending_archive_proof")
        .map_err(database_error)?
        .map(|value| {
            serde_json::from_value(value)
                .map_err(|_| Error::conflict("Stored archive proof intent is invalid."))
        })
        .transpose()
}

/// Returns a document only when this claim is binding the path for the first time.
pub(super) fn recordable_proof(
    task: &PgRow,
    published: &PublishedFile,
    byte_size: u64,
    require_adoption: bool,
) -> Result<Option<Value>> {
    validate_folder_component(&published.filename)?;
    let valid_source = match published.adoption_source.as_deref() {
        None => !published.adopted && !require_adoption,
        Some("instagram_catalog" | "media_scanner" | "profile_folder") => published.adopted,
        Some("final_path") => published.adopted && !require_adoption,
        Some(_) => false,
    };
    if published.byte_size != byte_size || !valid_source {
        return Err(Error::conflict(
            "Archive proof contradicts the accepted media.",
        ));
    }
    match pending_archive_proof(task)? {
        Some(prior) if prior == *published => Ok(None),
        Some(_) => Err(Error::conflict(
            "Archive proof cannot change its recorded binding.",
        )),
        None => serde_json::to_value(published)
            .map(Some)
            .map_err(|_| Error::conflict("Archive proof intent cannot be encoded.")),
    }
}

pub(super) fn require_archive_proof(task: &PgRow, published: Option<&PublishedFile>) -> Result<()> {
    if pending_archive_proof(task)?.as_ref() != published {
        return Err(Error::conflict(
            "Archive settlement does not match the recorded proof intent.",
        ));
    }
    Ok(())
}

pub(super) struct AttemptIdentity {
    pub task_id: Uuid,
    pub receipt_id: Uuid,
    pub worker_id: Uuid,
    pub fence: i64,
    pub token: String,
    pub report: ProcessingReport,
    pub mime: String,
    pub observed: DateTime<Utc>,
}
pub(super) fn scope(row: &PgRow, attempt: AttemptIdentity) -> Result<MediaWorkScope> {
    let profile: Value = row.try_get("profile_snapshot").map_err(database_error)?;
    let resolved: Value = row.try_get("resolved_config").map_err(database_error)?;
    let config = ValidatedConfiguration::new(resolved.clone())?;
    attempt.report.validate()?;
    Ok(MediaWorkScope {
        task_id: attempt.task_id,
        receipt_id: attempt.receipt_id,
        job_id: row.try_get("job_id").map_err(database_error)?,
        worker_id: attempt.worker_id,
        fence_generation: attempt.fence,
        lease_token: attempt.token,
        profile_id: row.try_get("profile_id").map_err(database_error)?,
        asset_id: row.try_get("asset_id").map_err(database_error)?,
        username: profile["username"]
            .as_str()
            .ok_or_else(|| Error::conflict("Stored profile username is missing."))?
            .into(),
        folder: profile["folder"]
            .as_str()
            .ok_or_else(|| Error::conflict("Stored profile folder is missing."))?
            .into(),
        shortcode: row.try_get("shortcode").map_err(database_error)?,
        publication_calendar_date: row
            .try_get("publication_calendar_date")
            .map_err(database_error)?,
        slide_index: row.try_get("slide_index").map_err(database_error)?,
        stable_key: row.try_get("stable_key").map_err(database_error)?,
        source_host: row.try_get("source_host").map_err(database_error)?,
        source_path: row.try_get("source_path").map_err(database_error)?,
        source_url_sha256: row.try_get("source_url_sha256").map_err(database_error)?,
        response_content_type: attempt.mime,
        observed_at: attempt.observed.to_rfc3339(),
        byte_identity: identity(row)?,
        resolved_config: resolved,
        storage_location_key: row
            .try_get("storage_location_key")
            .map_err(database_error)?,
        archive_uuid: row.try_get("archive_uuid").map_err(database_error)?,
        accepted_client_report: attempt.report,
        analysis_policy: config.analysis_policy()?,
    })
}

/// Whether a claimed task is still ours to finish. PostgreSQL gave the lease until a time on
/// its clock, so its clock says it, not that of this computer.
pub(super) fn lease_live(task: &PgRow) -> Result<bool> {
    task.try_get::<Option<bool>, _>("lease_live")
        .map(|live| live == Some(true))
        .map_err(database_error)
}
