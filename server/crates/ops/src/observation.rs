//! Bounded, read-only production facts; never repairs state or grants access.
pub(crate) mod archive;
mod campaign;
mod failures;
mod locations;
mod pending;
mod posts;
mod profile;
mod reports;
mod retained;
mod runs;
mod values;

use std::collections::BTreeMap;

use muselens_core::{
    Error, Result,
    base::canonical,
    contracts::discovery::{PostDeferRequestReason, PostDeferRequestStage},
    names::profiles::{normalize_username, validate_folder_component},
    photos::media::{AnalysisPolicy, ByteIdentity},
    setup::configuration::ValidatedConfiguration,
};
use muselens_postgres::base::connection::DatabaseRole;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::{base::config::DeploymentSettings, readiness::probes};

pub use locations::verify_job_locations;

use campaign::*;
use failures::*;
use pending::*;
use posts::*;
use profile::*;
use reports::*;
use retained::*;
use runs::*;
use values::*;

const MAX_ROWS: usize = 100_000;
const MAX_RUNS: usize = 128;
const MAX_DEFERRED_POSTS: usize = 128;
const MAX_PENDING_RECEIPTS: usize = 128;

#[derive(Serialize)]
pub struct ProfileObservation {
    pub profile: String,
    pub enabled: bool,
    pub managed: bool,
    pub archived: bool,
    pub destination_sha256: String,
    pub snapshot_read_only: bool,
    pub database_identity_verified: bool,
    pub effective_policy: Value,
    pub counts: BTreeMap<String, u64>,
    pub post_identity_sha256: String,
    pub slide_identity_sha256: String,
    pub file_version_identity_sha256: String,
    pub retained_link_identity_sha256: String,
    pub campaign: Option<CampaignObservation>,
    pub archive: Option<ArchiveObservation>,
}

#[derive(Serialize)]
pub struct ArchiveObservation {
    pub verified_files: u64,
    pub verified_bytes: u64,
    pub content_identity_sha256: String,
    pub filesystem_binding_sha256: String,
    pub excluded_incomplete_instances: u64,
    pub excluded_foreign_location_instances: u64,
    pub excluded_non_photo_instances: u64,
    pub excluded_out_of_bound_instances: u64,
    pub excluded_unsupported_path_instances: u64,
    pub excluded_unlinked_versions: u64,
    pub saved_assets_without_live_catalog_version: u64,
}

/// Uses the existing protected loader and exact read-only Backup role. Output has
/// counts and deterministic identity-set digests, never raw reports or paths.
pub async fn observe_profile(
    settings: &DeploymentSettings,
    profile: &str,
    campaign: Option<Uuid>,
    verify_archive: bool,
) -> Result<ProfileObservation> {
    let profile = normalize_username(profile)?;
    if campaign.is_some_and(|id| id.is_nil()) {
        return Err(Error::invalid("A campaign identifier must be nonzero."));
    }
    let pool = probes::pool(settings, DatabaseRole::Backup).await?;
    let result = snapshot(&pool, settings.archive_uuid, &profile, campaign).await;
    pool.close().await;
    let (mut observation, candidates) = result?;
    if verify_archive {
        let root = settings.archive_path.clone();
        let archive_uuid = settings.archive_uuid;
        let verified =
            tokio::task::spawn_blocking(move || archive::verify(&root, archive_uuid, &candidates))
                .await
                .map_err(|_| Error::unavailable("Archive observation did not finish safely."))??;
        let content = verified
            .files
            .iter()
            .map(|file| json!([file.file_instance_id, file.byte_size, file.identity_sha256]))
            .collect::<Vec<_>>();
        let bindings = verified
            .files
            .iter()
            .map(|file| json!([file.file_instance_id, file.binding_sha256]))
            .collect::<Vec<_>>();
        observation.archive = Some(ArchiveObservation {
            verified_files: verified.total_files,
            verified_bytes: verified.total_bytes,
            content_identity_sha256: canonical::sha256(&content)?,
            filesystem_binding_sha256: canonical::sha256(&bindings)?,
            excluded_incomplete_instances: observation.counts["archive_excluded_incomplete_instances"],
            excluded_foreign_location_instances: observation.counts["retained_foreign_location_instances"],
            excluded_non_photo_instances: observation.counts["archive_excluded_non_photo_instances"],
            excluded_out_of_bound_instances: observation.counts["archive_excluded_out_of_bound_instances"],
            excluded_unsupported_path_instances: observation.counts["archive_excluded_unsupported_path_instances"],
            excluded_unlinked_versions: observation.counts["file_versions_without_catalog_link"],
            saved_assets_without_live_catalog_version: observation.counts["saved_without_retained_version"],
        });
    }
    Ok(observation)
}

#[cfg(test)]
mod tests;
