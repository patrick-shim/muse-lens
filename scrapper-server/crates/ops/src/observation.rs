//! Bounded, read-only production facts; never repairs state or grants access.
use std::collections::BTreeMap;

use scrapper_core::{
    Error, Result, canonical,
    configuration::ValidatedConfiguration,
    contracts::discovery::{PostDeferRequestReason, PostDeferRequestStage},
    media::ByteIdentity,
    profiles::{normalize_username, validate_folder_component},
};
use scrapper_postgres::connection::DatabaseRole;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::{config::DeploymentSettings, probes};

pub(crate) mod archive;
mod locations;
pub use locations::verify_job_locations;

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

#[derive(Debug, Serialize)]
pub struct PendingReceiptObservation {
    pub receipt_id: Uuid,
    pub asset_id: i64,
    pub post_id: i64,
    pub slide_index: i32,
    pub post_state: Option<String>,
    pub post_sealed: Option<bool>,
    pub receipt_state: scrapper_core::media::ReceiptState,
    pub created_run_id: Uuid,
    pub last_run_id: Uuid,
    pub report_present: bool,
    pub upload: Option<PendingUploadObservation>,
    pub publication_task: Option<PendingTaskObservation>,
    pub verification_task: Option<PendingTaskObservation>,
}

#[derive(Debug, Serialize)]
pub struct PendingUploadObservation {
    pub upload_id: Uuid,
    pub binding_valid: bool,
    pub run_id: Option<Uuid>,
    pub state: Option<String>,
    pub content_request_id: Option<Uuid>,
    pub content_request_sha256_present: bool,
    pub client_sha256_present: bool,
    pub committed_identity_any_present: bool,
    pub committed_identity_complete: bool,
    pub upload_started_present: bool,
    pub staged_at_present: bool,
    pub run_live_lease: bool,
    pub stream_verification_recorded: bool,
    // Any stream evidence for this receipt, including conflicting upload/identity facts.
    pub any_stream_verification_recorded: bool,
    // Database commit evidence only; this observation never opens staged files.
    pub staged_commit_recorded: bool,
    pub committed_identity_matches_receipt: bool,
}

#[derive(Debug, Serialize)]
pub struct PendingTaskObservation {
    pub task_id: Uuid,
    pub state: String,
    pub attempt: i32,
    pub live_lease: bool,
    pub archive_proof_pending: bool,
}

fn closed_state(value: String, allowed: &[&str]) -> Result<String> {
    if !allowed.contains(&value.as_str()) {
        return Err(metadata_failure());
    }
    Ok(value)
}

fn pending_task(
    row: &sqlx::postgres::PgRow,
    publication: bool,
) -> Result<Option<PendingTaskObservation>> {
    let (id, state, attempt, lease, proof) = if publication {
        (
            "publication_task_id",
            "publication_task_state",
            "publication_attempt",
            "publication_live_lease",
            "publication_proof_pending",
        )
    } else {
        (
            "verification_task_id",
            "verification_task_state",
            "verification_attempt",
            "verification_live_lease",
            "verification_proof_pending",
        )
    };
    let Some(task_id) = row
        .try_get::<Option<Uuid>, _>(id)
        .map_err(database_failure)?
    else {
        return Ok(None);
    };
    let allowed = if publication {
        &[
            "queued",
            "leased",
            "processing",
            "publishing",
            "retry_wait",
            "succeeded",
            "failed",
            "quarantined",
        ][..]
    } else {
        &[
            "queued",
            "processing",
            "retry_wait",
            "succeeded",
            "failed",
            "quarantined",
        ][..]
    };
    let state = closed_state(row.try_get(state).map_err(database_failure)?, allowed)?;
    let attempt: i32 = row.try_get(attempt).map_err(database_failure)?;
    if task_id.is_nil() || attempt < 0 {
        return Err(metadata_failure());
    }
    Ok(Some(PendingTaskObservation {
        task_id,
        state,
        attempt,
        live_lease: row
            .try_get::<Option<bool>, _>(lease)
            .map_err(database_failure)?
            .unwrap_or(false),
        archive_proof_pending: row.try_get(proof).map_err(database_failure)?,
    }))
}

fn pending_receipt(row: &sqlx::postgres::PgRow) -> Result<PendingReceiptObservation> {
    use scrapper_core::media::ReceiptState;
    let receipt_id: Uuid = row.try_get("receipt_id").map_err(database_failure)?;
    let asset_id: i64 = row.try_get("asset_id").map_err(database_failure)?;
    let post_id: i64 = row.try_get("post_id").map_err(database_failure)?;
    let slide_index: i32 = row.try_get("slide_index").map_err(database_failure)?;
    let created_run_id: Uuid = row.try_get("created_run_id").map_err(database_failure)?;
    let last_run_id: Uuid = row.try_get("last_run_id").map_err(database_failure)?;
    if receipt_id.is_nil()
        || created_run_id.is_nil()
        || last_run_id.is_nil()
        || asset_id <= 0
        || post_id <= 0
        || !(1..=scrapper_core::media::MAX_CAROUSEL_ASSETS as i32).contains(&slide_index)
    {
        return Err(metadata_failure());
    }
    let receipt_state = ReceiptState::try_from(
        row.try_get::<&str, _>("receipt_state")
            .map_err(database_failure)?,
    )
    .map_err(|_| metadata_failure())?;
    if !matches!(
        receipt_state,
        ReceiptState::AwaitingAnalysis
            | ReceiptState::AwaitingUpload
            | ReceiptState::VerifyingExisting
            | ReceiptState::Publishing
    ) {
        return Err(metadata_failure());
    }
    let post_state = row
        .try_get::<Option<String>, _>("post_state")
        .map_err(database_failure)?
        .map(|value| {
            closed_state(
                value,
                &[
                    "discovered",
                    "actionable",
                    "accepted",
                    "outside_window",
                    "deferred_limit",
                    "deferred_error",
                    "history_terminal",
                    "ownership_skipped",
                ],
            )
        })
        .transpose()?;
    let upload = row
        .try_get::<Option<Uuid>, _>("upload_id")
        .map_err(database_failure)?
        .map(|upload_id| {
            let run_id: Option<Uuid> = row.try_get("upload_run_id").map_err(database_failure)?;
            let content_request_id: Option<Uuid> = row
                .try_get("content_request_id")
                .map_err(database_failure)?;
            if upload_id.is_nil()
                || run_id.is_some_and(|id| id.is_nil())
                || content_request_id.is_some_and(|id| id.is_nil())
            {
                return Err(metadata_failure());
            }
            let state = row
                .try_get::<Option<String>, _>("upload_state")
                .map_err(database_failure)?
                .map(|value| {
                    closed_state(
                        value,
                        &[
                            "declared",
                            "uploading",
                            "staged",
                            "processing",
                            "publishing",
                            "retained",
                            "error",
                            "quarantined",
                            "abandoned",
                        ],
                    )
                })
                .transpose()?;
            Ok(PendingUploadObservation {
                upload_id,
                binding_valid: row
                    .try_get("upload_binding_valid")
                    .map_err(database_failure)?,
                run_id,
                state,
                content_request_id,
                content_request_sha256_present: row
                    .try_get("content_request_sha256_present")
                    .map_err(database_failure)?,
                client_sha256_present: row
                    .try_get("client_sha256_present")
                    .map_err(database_failure)?,
                committed_identity_any_present: row
                    .try_get("committed_identity_any_present")
                    .map_err(database_failure)?,
                committed_identity_complete: row
                    .try_get("committed_identity_complete")
                    .map_err(database_failure)?,
                upload_started_present: row
                    .try_get("upload_started_present")
                    .map_err(database_failure)?,
                staged_at_present: row.try_get("staged_at_present").map_err(database_failure)?,
                run_live_lease: row
                    .try_get("upload_run_live_lease")
                    .map_err(database_failure)?,
                stream_verification_recorded: row
                    .try_get("stream_verification_recorded")
                    .map_err(database_failure)?,
                any_stream_verification_recorded: row
                    .try_get("any_stream_verification_recorded")
                    .map_err(database_failure)?,
                staged_commit_recorded: row
                    .try_get("staged_commit_recorded")
                    .map_err(database_failure)?,
                committed_identity_matches_receipt: row
                    .try_get("committed_identity_matches_receipt")
                    .map_err(database_failure)?,
            })
        })
        .transpose()?;
    Ok(PendingReceiptObservation {
        receipt_id,
        asset_id,
        post_id,
        slide_index,
        post_state,
        post_sealed: row.try_get("post_sealed").map_err(database_failure)?,
        receipt_state,
        created_run_id,
        last_run_id,
        report_present: row.try_get("report_present").map_err(database_failure)?,
        upload,
        publication_task: pending_task(row, true)?,
        verification_task: pending_task(row, false)?,
    })
}

async fn pending_receipts(
    tx: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    job_id: Uuid,
) -> Result<Vec<PendingReceiptObservation>> {
    let rows = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/pending_receipts.sql"
    ))
    .bind(campaign_id)
    .bind(job_id)
    .bind(i64::try_from(MAX_PENDING_RECEIPTS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(rows.len(), MAX_PENDING_RECEIPTS)?;
    let observations = rows
        .iter()
        .map(pending_receipt)
        .collect::<Result<Vec<_>>>()?;
    bounded(
        serde_json::to_vec(&observations)
            .map_err(|_| metadata_failure())?
            .len(),
        256 * 1024,
    )?;
    Ok(observations)
}

#[derive(Serialize)]
pub struct DeferredPostObservation {
    pub post_id: i64,
    pub shortcode: String,
    pub stage: PostDeferRequestStage,
    pub reason: PostDeferRequestReason,
    pub carousel_complete: bool,
    pub expected_assets: Option<i32>,
    pub source_ordinals: Vec<i32>,
    pub current_receipt_ordinals: Vec<i32>,
    pub current_report_ordinals: Vec<i32>,
    pub terminal_receipt_ordinals: Vec<i32>,
}
fn validate_ordinals(ordinals: &[i32]) -> Result<()> {
    bounded(
        ordinals.len(),
        scrapper_core::media::MAX_CAROUSEL_ASSETS as usize,
    )?;
    if ordinals
        .iter()
        .any(|ordinal| !(1..=scrapper_core::media::MAX_CAROUSEL_ASSETS as i32).contains(ordinal))
        || ordinals.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(metadata_failure());
    }
    Ok(())
}
fn deferred_post(post: &sqlx::postgres::PgRow) -> Result<DeferredPostObservation> {
    let post_id: i64 = post.try_get("post_id").map_err(database_failure)?;
    let shortcode: String = post.try_get("shortcode").map_err(database_failure)?;
    if post_id <= 0
        || shortcode.is_empty()
        || shortcode.len() > 64
        || !shortcode
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(metadata_failure());
    }
    let stage: String = post.try_get("defer_stage").map_err(database_failure)?;
    let reason: String = post.try_get("defer_reason").map_err(database_failure)?;
    let state: String = post.try_get("job_state").map_err(database_failure)?;
    let acquisition_failure = matches!(
        (stage.as_str(), reason.as_str()),
        ("navigation", "navigation_failed")
            | ("publication", "publication_unavailable")
            | ("media", "media_unavailable")
            | ("carousel", "carousel_incomplete")
            | ("download", "download_failed")
            | ("analysis", "analysis_failed")
    );
    let membership_ignore = state == "acquisition_skipped"
        && stage == "membership"
        && matches!(
            reason.as_str(),
            "membership_unverified" | "membership_unavailable"
        );
    if !matches!(state.as_str(), "deferred_error" | "acquisition_skipped")
        || !(acquisition_failure || membership_ignore)
    {
        return Err(metadata_failure());
    }
    let source: Vec<i32> = post.try_get("source_ordinals").map_err(database_failure)?;
    let receipt: Vec<i32> = post.try_get("receipt_ordinals").map_err(database_failure)?;
    let report: Vec<i32> = post.try_get("report_ordinals").map_err(database_failure)?;
    let terminal: Vec<i32> = post
        .try_get("terminal_ordinals")
        .map_err(database_failure)?;
    for ordinals in [&source, &receipt, &report, &terminal] {
        validate_ordinals(ordinals)?;
    }
    Ok(DeferredPostObservation {
        post_id,
        shortcode,
        stage: serde_json::from_value(json!(stage)).map_err(|_| metadata_failure())?,
        reason: serde_json::from_value(json!(reason)).map_err(|_| metadata_failure())?,
        carousel_complete: post
            .try_get("carousel_complete")
            .map_err(database_failure)?,
        expected_assets: post.try_get("expected_assets").map_err(database_failure)?,
        source_ordinals: source,
        current_receipt_ordinals: receipt,
        current_report_ordinals: report,
        terminal_receipt_ordinals: terminal,
    })
}

#[derive(Serialize)]
pub struct RunObservation {
    pub run_id: Uuid,
    pub state: String,
    pub fence_generation: i64,
    pub live_lease: bool,
    pub configuration_sha256: String,
    pub archive_binding_verified: bool,
}

#[derive(Default, Serialize)]
pub struct AnalysisObservation {
    pub reports: u64,
    pub receipts: u64,
    pub current_reports: u64,
    pub disabled: u64,
    pub had_error: u64,
    pub decisions: BTreeMap<String, u64>,
    pub components: BTreeMap<String, BTreeMap<String, u64>>,
}

#[derive(Default, Serialize)]
pub struct PersonAnalysisObservation {
    pub reports: u64,
    pub had_error: u64,
    pub decisions: BTreeMap<String, u64>,
    pub runtime_providers: BTreeMap<String, u64>,
    pub uploads: u64,
    pub uploaded_bytes: u64,
    pub ineligible_uploads: u64,
}

fn analysis_disabled(value: Option<Value>, person_only: bool) -> Result<bool> {
    match value {
        None | Some(Value::Null) if person_only => Ok(false),
        Some(Value::Bool(value)) => Ok(value),
        _ => Err(metadata_failure()),
    }
}

#[derive(PartialEq, Eq, Serialize)]
enum HashCompleteness {
    #[serde(rename = "complete_triple_hash")]
    Complete,
    #[serde(rename = "legacy_dual_hash")]
    HistoricalDual,
}
#[derive(PartialEq, Eq, Serialize)]
struct StoredByteIdentity {
    byte_size: u64,
    sha256: String,
    sha512: Option<String>,
    blake3: String,
    hash_completeness: HashCompleteness,
}
impl StoredByteIdentity {
    fn new(
        byte_size: i64,
        sha256: String,
        sha512: Option<String>,
        blake3: String,
        completeness: &str,
    ) -> Result<Self> {
        let digest = |value: &str, length: usize| {
            value.len() == length
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        };
        let hash_completeness = match (completeness, sha512.as_deref()) {
            ("complete_triple_hash", Some(hash)) if digest(hash, 128) => HashCompleteness::Complete,
            ("legacy_dual_hash", None) => HashCompleteness::HistoricalDual,
            _ => return Err(stage_failure(ObservationStage::RetainedObjectCompleteness)),
        };
        if !digest(&sha256, 64) || !digest(&blake3, 64) {
            return Err(metadata_failure());
        }
        Ok(Self {
            byte_size: u64::try_from(byte_size)
                .map_err(|_| stage_failure(ObservationStage::RetainedByteSize))?,
            sha256,
            sha512,
            blake3,
            hash_completeness,
        })
    }
    fn image_identity(&self) -> Result<ByteIdentity> {
        let identity = ByteIdentity {
            byte_size: self.byte_size,
            sha256: self.sha256.clone(),
            sha512: self.sha512.clone().ok_or_else(metadata_failure)?,
            blake3: self.blake3.clone(),
        };
        identity.validate()?;
        Ok(identity)
    }
}
struct RetainedInstance {
    identity: StoredByteIdentity,
    directory: Option<String>,
    filename: String,
    has_photo: bool,
    location: String,
}
fn supported_archive_path(directory: Option<&str>, filename: &str) -> bool {
    directory.is_some_and(|directory| archive::relative_components(directory).is_ok())
        && validate_folder_component(filename).is_ok()
}

fn database_failure(_: sqlx::Error) -> Error {
    Error::unavailable("The bounded read-only observation could not be completed.")
}
fn metadata_failure() -> Error {
    Error::conflict("Stored observation facts do not satisfy their contract.")
}
#[derive(Clone, Copy)]
enum ObservationStage {
    ConfigurationDigest,
    ProfileCounts,
    RetainedByteBinding,
    RetainedMediaObjectIdentity,
    RetainedByteSizeMismatch,
    RetainedSha256,
    RetainedSha512,
    RetainedBlake3,
    RetainedVersionCompleteness,
    RetainedObjectCompleteness,
    RetainedByteSize,
    RetainedInstanceConflict,
    RetainedInstanceCount,
}
fn stage_failure(stage: ObservationStage) -> Error {
    let message = match stage {
        ObservationStage::ConfigurationDigest => "Observation refused: configuration_digest.",
        ObservationStage::ProfileCounts => "Observation refused: profile_counts.",
        ObservationStage::RetainedByteBinding => "Observation refused: retained_byte_binding.",
        ObservationStage::RetainedMediaObjectIdentity => {
            "Observation refused: retained_media_object_identity."
        }
        ObservationStage::RetainedByteSizeMismatch => {
            "Observation refused: retained_byte_size_mismatch."
        }
        ObservationStage::RetainedSha256 => "Observation refused: retained_sha256.",
        ObservationStage::RetainedSha512 => "Observation refused: retained_sha512.",
        ObservationStage::RetainedBlake3 => "Observation refused: retained_blake3.",
        ObservationStage::RetainedVersionCompleteness => {
            "Observation refused: retained_version_completeness."
        }
        ObservationStage::RetainedObjectCompleteness => {
            "Observation refused: retained_object_completeness."
        }
        ObservationStage::RetainedByteSize => "Observation refused: retained_byte_size.",
        ObservationStage::RetainedInstanceConflict => {
            "Observation refused: retained_instance_conflict."
        }
        ObservationStage::RetainedInstanceCount => "Observation refused: retained_instance_count.",
    };
    Error::conflict(message)
}
fn retained_failure(predicate: &str) -> Error {
    stage_failure(match predicate {
        "media_object_identity" => ObservationStage::RetainedMediaObjectIdentity,
        "byte_size" => ObservationStage::RetainedByteSizeMismatch,
        "sha256" => ObservationStage::RetainedSha256,
        "sha512" => ObservationStage::RetainedSha512,
        "blake3" => ObservationStage::RetainedBlake3,
        "version_completeness" => ObservationStage::RetainedVersionCompleteness,
        "object_completeness" => ObservationStage::RetainedObjectCompleteness,
        _ => ObservationStage::RetainedByteBinding,
    })
}
fn bounded(size: usize, maximum: usize) -> Result<()> {
    if size > maximum {
        return Err(Error::conflict(
            "The observation exceeds its explicit row bound.",
        ));
    }
    Ok(())
}
fn increment(values: &mut BTreeMap<String, u64>, key: &str) -> Result<()> {
    let value = values.entry(key.to_owned()).or_default();
    *value = value.checked_add(1).ok_or_else(metadata_failure)?;
    Ok(())
}
fn counts(value: Value) -> Result<BTreeMap<String, u64>> {
    value
        .as_object()
        .ok_or_else(metadata_failure)?
        .iter()
        .map(|(key, value)| Ok((key.clone(), value.as_u64().ok_or_else(metadata_failure)?)))
        .collect()
}
fn policy(
    document: Value,
    expected_sha: &str,
    overrides: &Value,
    revision_id: i64,
) -> Result<Value> {
    let base = ValidatedConfiguration::new(document)?;
    if canonical::sha256(base.as_value())? != expected_sha {
        return Err(stage_failure(ObservationStage::ConfigurationDigest));
    }
    let resolved = base.merge(overrides)?;
    let value = resolved.as_value();
    Ok(
        json!({"revision_id":revision_id,"configuration_sha256":canonical::sha256(value)?,
        "run":value["run"],"selection":value["selection"],"publication":value["publication"],
        "browsing":value["browsing"],"config_version":value["config_version"],
        "human_filter":value["human_filter"],"person_filter":value["person_filter"],
        "timeouts":value["timeouts"],"retries":value["retries"],"limits":value["limits"],
        "processing_policy_sha256":resolved.analysis_policy()?.policy_sha256}),
    )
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

async fn snapshot(
    pool: &PgPool,
    archive_uuid: Uuid,
    profile: &str,
    campaign: Option<Uuid>,
) -> Result<(ProfileObservation, Vec<archive::ArchiveCandidate>)> {
    probes::verify_compact_role_on(pool, DatabaseRole::Backup).await?;
    let mut tx = pool.begin().await.map_err(database_failure)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    sqlx::query("SET LOCAL statement_timeout='20s'")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    sqlx::query("SET LOCAL lock_timeout='3s'")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    sqlx::query("SET LOCAL idle_in_transaction_session_timeout='30s'")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    let profiles = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/profile.sql"
    ))
    .bind(profile)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    if profiles.len() != 1 {
        return Err(Error::not_found(
            "Exactly one configured profile is required for observation.",
        ));
    }
    let row = &profiles[0];
    let profile_id: i64 = row.try_get("id").map_err(database_failure)?;
    let folder: String = row.try_get("folder").map_err(database_failure)?;
    validate_folder_component(&folder)?;
    let revision: i64 = row.try_get("revision_id").map_err(database_failure)?;
    let effective_policy = policy(
        row.try_get("document").map_err(database_failure)?,
        &row.try_get::<String, _>("document_sha256")
            .map_err(database_failure)?,
        &row.try_get::<Value, _>("overrides")
            .map_err(database_failure)?,
        revision,
    )?;
    let locations:Vec<String>=sqlx::query_scalar("SELECT location_key FROM library.storage_roots WHERE archive_uuid=$1 AND enabled AND verification_status='healthy' ORDER BY location_key LIMIT 2")
        .bind(archive_uuid).fetch_all(&mut *tx).await.map_err(database_failure)?;
    if locations.len() != 1 {
        return Err(Error::conflict(
            "Exactly one matching healthy archive binding is required.",
        ));
    }
    let mut profile_counts = counts(
        sqlx::query_scalar(include_str!(
            "../../../operations/sql/observation/compact/counts.sql"
        ))
        .bind(profile_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_failure)?,
    )
    .map_err(|_| stage_failure(ObservationStage::ProfileCounts))?;
    let limit = i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?;
    let posts: Vec<Value> = sqlx::query_scalar(include_str!(
        "../../../operations/sql/observation/compact/posts.sql"
    ))
    .bind(profile_id)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    bounded(posts.len(), MAX_ROWS)?;
    let assets: Vec<Value> = sqlx::query_scalar(include_str!(
        "../../../operations/sql/observation/compact/assets.sql"
    ))
    .bind(profile_id)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    bounded(assets.len(), MAX_ROWS)?;
    let versions: Vec<Value> = sqlx::query_scalar(include_str!(
        "../../../operations/sql/observation/compact/versions.sql"
    ))
    .bind(profile_id)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    bounded(versions.len(), MAX_ROWS)?;
    let retained = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/retained.sql"
    ))
    .bind(profile_id)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    bounded(retained.len(), MAX_ROWS)?;
    let mut instances: BTreeMap<i64, RetainedInstance> = BTreeMap::new();
    let mut links = Vec::with_capacity(retained.len());
    profile_counts.insert("retained_complete_version_links".into(), 0);
    profile_counts.insert("retained_historical_dual_hash_links".into(), 0);
    for row in retained {
        let valid: Option<bool> = row.try_get("binding_valid").map_err(database_failure)?;
        let location: String = row
            .try_get("storage_location_key")
            .map_err(database_failure)?;
        if valid != Some(true) {
            return Err(retained_failure(
                &row.try_get::<String, _>("binding_failure")
                    .map_err(database_failure)?,
            ));
        }
        let instance: i64 = row.try_get("file_instance_id").map_err(database_failure)?;
        let byte_size: i64 = row.try_get("byte_size").map_err(database_failure)?;
        let object_completeness: String = row
            .try_get("object_completeness")
            .map_err(database_failure)?;
        let identity = StoredByteIdentity::new(
            byte_size,
            row.try_get("sha256").map_err(database_failure)?,
            row.try_get("sha512").map_err(database_failure)?,
            row.try_get("blake3").map_err(database_failure)?,
            &object_completeness,
        )?;
        let has_photo = match row
            .try_get::<String, _>("asset_kind")
            .map_err(database_failure)?
            .as_str()
        {
            "photo" => true,
            "video" | "unknown" => false,
            _ => return Err(metadata_failure()),
        };
        let completeness: String = row
            .try_get("version_completeness")
            .map_err(database_failure)?;
        match completeness.as_str() {
            "complete_triple_hash" => {
                increment(&mut profile_counts, "retained_complete_version_links")?
            }
            "legacy_dual_hash" => {
                increment(&mut profile_counts, "retained_historical_dual_hash_links")?
            }
            _ => return Err(stage_failure(ObservationStage::RetainedVersionCompleteness)),
        }
        let declared_version: Value = row
            .try_get("declared_version_identity")
            .map_err(database_failure)?;
        let directory: Option<String> = row
            .try_get("relative_directory")
            .map_err(database_failure)?;
        let filename: String = row.try_get("filename").map_err(database_failure)?;
        let path_sha = canonical::sha256(&json!([directory, filename]))?;
        links.push(json!([
            row.try_get::<i64, _>("version_id")
                .map_err(database_failure)?,
            row.try_get::<i64, _>("asset_id")
                .map_err(database_failure)?,
            row.try_get::<i64, _>("post_id").map_err(database_failure)?,
            row.try_get::<i32, _>("slide_index")
                .map_err(database_failure)?,
            instance,
            row.try_get::<i64, _>("media_object_id")
                .map_err(database_failure)?,
            canonical::sha256(&identity)?,
            canonical::sha256(&declared_version)?,
            canonical::sha256(&location)?,
            path_sha
        ]));
        if let Some(previous) = instances.get_mut(&instance) {
            if previous.identity != identity
                || previous.directory != directory
                || previous.filename != filename
                || previous.location != location
            {
                return Err(stage_failure(ObservationStage::RetainedInstanceConflict));
            }
            previous.has_photo |= has_photo;
        } else {
            instances.insert(
                instance,
                RetainedInstance {
                    directory,
                    filename,
                    identity,
                    has_photo,
                    location,
                },
            );
        }
    }
    if profile_counts.get("retained_instances")
        != Some(&u64::try_from(instances.len()).map_err(|_| metadata_failure())?)
    {
        return Err(stage_failure(ObservationStage::RetainedInstanceCount));
    }
    for key in [
        "retained_complete_catalog_instances",
        "retained_incomplete_catalog_instances",
        "retained_foreign_location_instances",
        "archive_excluded_incomplete_instances",
        "archive_excluded_non_photo_instances",
        "archive_excluded_out_of_bound_instances",
        "archive_excluded_unsupported_path_instances",
        "archive_candidate_instances",
    ] {
        profile_counts.insert(key.into(), 0);
    }
    let mut candidates = Vec::new();
    for (instance, stored) in instances {
        let incomplete = stored.identity.hash_completeness == HashCompleteness::HistoricalDual;
        increment(
            &mut profile_counts,
            if incomplete {
                "retained_incomplete_catalog_instances"
            } else {
                "retained_complete_catalog_instances"
            },
        )?;
        if stored.location != locations[0] {
            increment(&mut profile_counts, "retained_foreign_location_instances")?;
            continue;
        }
        if incomplete {
            increment(&mut profile_counts, "archive_excluded_incomplete_instances")?;
            continue;
        }
        if !stored.has_photo {
            increment(&mut profile_counts, "archive_excluded_non_photo_instances")?;
            continue;
        }
        if !(1..=scrapper_core::media::MAX_IMAGE_BYTES).contains(&stored.identity.byte_size) {
            increment(
                &mut profile_counts,
                "archive_excluded_out_of_bound_instances",
            )?;
            continue;
        }
        if !supported_archive_path(stored.directory.as_deref(), &stored.filename) {
            increment(
                &mut profile_counts,
                "archive_excluded_unsupported_path_instances",
            )?;
            continue;
        }
        candidates.push(archive::ArchiveCandidate {
            file_instance_id: instance,
            relative_directory: stored.directory.ok_or_else(metadata_failure)?,
            filename: stored.filename,
            identity: stored.identity.image_identity()?,
        });
        increment(&mut profile_counts, "archive_candidate_instances")?;
    }
    let campaign = if let Some(id) = campaign {
        Some(
            observe_campaign(
                &mut tx,
                id,
                profile_id,
                profile,
                archive_uuid,
                &locations[0],
                &candidates
                    .iter()
                    .map(|candidate| candidate.file_instance_id)
                    .collect::<Vec<_>>(),
            )
            .await?,
        )
    } else {
        None
    };
    let result = ProfileObservation {
        profile: profile.to_owned(),
        enabled: row.try_get("enabled").map_err(database_failure)?,
        managed: row.try_get("managed").map_err(database_failure)?,
        archived: row.try_get("archived").map_err(database_failure)?,
        destination_sha256: canonical::sha256(&folder)?,
        snapshot_read_only: true,
        database_identity_verified: true,
        effective_policy,
        counts: profile_counts,
        post_identity_sha256: canonical::sha256(&posts)?,
        slide_identity_sha256: canonical::sha256(&assets)?,
        file_version_identity_sha256: canonical::sha256(&versions)?,
        retained_link_identity_sha256: canonical::sha256(&links)?,
        campaign,
        archive: None,
    };
    tx.rollback().await.map_err(database_failure)?;
    Ok((result, candidates))
}

async fn observe_campaign(
    tx: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    profile_id: i64,
    profile: &str,
    archive_uuid: Uuid,
    location: &str,
    candidate_ids: &[i64],
) -> Result<CampaignObservation> {
    let rows = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/campaign.sql"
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
    let runs = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/runs.sql"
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
    let scope = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/job_scope.sql"
    ))
    .bind(job_id)
    .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(scope.len(), MAX_ROWS)?;
    let mut states = BTreeMap::new();
    let mut sealed = 0u64;
    let mut noncontiguous = 0u64;
    let mut post_ids = Vec::with_capacity(scope.len());
    let mut deferred_posts = Vec::new();
    let mut ownership_skipped_posts = Vec::new();
    let mut acquisition_skipped_posts = Vec::new();
    for post in &scope {
        let state: String = post.try_get("job_state").map_err(database_failure)?;
        increment(&mut states, &state)?;
        if state == "deferred_error" {
            bounded(deferred_posts.len() + 1, MAX_DEFERRED_POSTS)?;
            deferred_posts.push(deferred_post(post)?);
        }
        if state == "acquisition_skipped" {
            acquisition_skipped_posts.push(deferred_post(post)?);
        }
        if state == "ownership_skipped" {
            let code: String = post.try_get("shortcode").map_err(database_failure)?;
            if code.is_empty()
                || code.len() > 64
                || !code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(metadata_failure());
            }
            ownership_skipped_posts.push(code);
        }
        post_ids.push(json!([
            post.try_get::<i64, _>("post_id")
                .map_err(database_failure)?,
            post.try_get::<String, _>("shortcode")
                .map_err(database_failure)?
        ]));
        if post
            .try_get::<bool, _>("carousel_complete")
            .map_err(database_failure)?
        {
            sealed += 1;
            let expected: Option<i32> =
                post.try_get("expected_assets").map_err(database_failure)?;
            let count: i64 = post.try_get("asset_count").map_err(database_failure)?;
            let first: Option<i32> = post.try_get("first_slide").map_err(database_failure)?;
            let last: Option<i32> = post.try_get("last_slide").map_err(database_failure)?;
            if expected.is_none()
                || i64::from(expected.unwrap_or_default()) != count
                || first != Some(1)
                || last != expected
            {
                noncontiguous += 1;
            }
        }
    }
    let job_counts = counts(
        sqlx::query_scalar(include_str!(
            "../../../operations/sql/observation/compact/job_counts.sql"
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
    let reports = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/reports.sql"
    ))
    .bind(job_id)
    .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(reports.len(), MAX_ROWS)?;
    let mut analysis = AnalysisObservation::default();
    let mut person_analysis = PersonAnalysisObservation::default();
    let mut report_ids = Vec::with_capacity(reports.len());
    let mut receipt_ids = std::collections::BTreeSet::new();
    for report in reports {
        let run_id: Uuid = report.try_get("run_id").map_err(database_failure)?;
        let report_policy = run_policies.get(&run_id).ok_or_else(metadata_failure)?;
        let person_only = report_policy.contract_version >= 2;
        let decision: String = report.try_get("decision").map_err(database_failure)?;
        if !["human", "no_human", "uncertain"].contains(&decision.as_str()) {
            return Err(metadata_failure());
        }
        increment(&mut analysis.decisions, &decision)?;
        analysis.reports += 1;
        let disabled = analysis_disabled(
            report
                .try_get("analysis_disabled")
                .map_err(database_failure)?,
            person_only,
        )?;
        let error: Value = report.try_get("had_error").map_err(database_failure)?;
        let error = error.as_bool().ok_or_else(metadata_failure)?;
        analysis.disabled += u64::from(disabled);
        analysis.had_error += u64::from(error);
        if person_only {
            person_analysis.reports += 1;
            person_analysis.had_error += u64::from(error);
            increment(&mut person_analysis.decisions, &decision)?;
            let provider: String = report
                .try_get("runtime_provider")
                .map_err(database_failure)?;
            if !["onnx_cpu", "onnx_cuda", "onnx_coreml"].contains(&provider.as_str()) {
                return Err(metadata_failure());
            }
            increment(&mut person_analysis.runtime_providers, &provider)?;
        }
        analysis.current_reports += u64::from(
            report
                .try_get::<bool, _>("current_report")
                .map_err(database_failure)?,
        );
        let receipt: Uuid = report.try_get("receipt_id").map_err(database_failure)?;
        receipt_ids.insert(receipt);
        let components: Value = report.try_get("components").map_err(database_failure)?;
        let components = components.as_array().ok_or_else(metadata_failure)?;
        let expected_components: &[&str] = if person_only {
            &["yolo11_person"]
        } else {
            &["yolox_person", "yunet_face", "mediapipe_palm", "pphumanseg"]
        };
        if (disabled && !components.is_empty())
            || (!disabled && components.len() != expected_components.len())
        {
            return Err(metadata_failure());
        }
        let mut seen = std::collections::BTreeSet::new();
        for component in components {
            let name = component["component"]
                .as_str()
                .ok_or_else(metadata_failure)?;
            let state = component["state"].as_str().ok_or_else(metadata_failure)?;
            let decision = component["decision"]
                .as_str()
                .ok_or_else(metadata_failure)?;
            if !expected_components.contains(&name)
                || !["ok", "error"].contains(&state)
                || !["human", "no_human", "uncertain"].contains(&decision)
                || component["model_verified"] != true
                || !seen.insert(name)
            {
                return Err(metadata_failure());
            }
            increment(
                analysis.components.entry(name.to_owned()).or_default(),
                &format!("{state}:{decision}"),
            )?;
        }
        let policy_sha: String = report.try_get("policy_sha256").map_err(database_failure)?;
        if report_policy.policy_sha256 != policy_sha {
            return Err(metadata_failure());
        }
        report_ids.push(json!([
            report.try_get::<Uuid, _>("id").map_err(database_failure)?,
            receipt,
            report
                .try_get::<Uuid, _>("run_id")
                .map_err(database_failure)?,
            policy_sha,
            report
                .try_get::<String, _>("report_sha256")
                .map_err(database_failure)?
        ]));
    }
    analysis.receipts = u64::try_from(receipt_ids.len()).map_err(|_| metadata_failure())?;
    let upload_counts = sqlx::query(include_str!(
        "../../../operations/sql/observation/compact/person_uploads.sql"
    ))
    .bind(job_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_failure)?;
    person_analysis.uploads = u64::try_from(
        upload_counts
            .try_get::<i64, _>("uploads")
            .map_err(database_failure)?,
    )
    .map_err(|_| metadata_failure())?;
    person_analysis.uploaded_bytes = u64::try_from(
        upload_counts
            .try_get::<i64, _>("uploaded_bytes")
            .map_err(database_failure)?,
    )
    .map_err(|_| metadata_failure())?;
    person_analysis.ineligible_uploads = u64::try_from(
        upload_counts
            .try_get::<i64, _>("ineligible_uploads")
            .map_err(database_failure)?,
    )
    .map_err(|_| metadata_failure())?;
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
        runs: observed_runs,
        counts: job_counts,
        post_states: states,
        registered_posts: u64::try_from(scope.len()).map_err(|_| metadata_failure())?,
        sealed_posts: sealed,
        noncontiguous_sealed_posts: noncontiguous,
        post_identity_sha256: canonical::sha256(&post_ids)?,
        report_identity_sha256: canonical::sha256(&report_ids)?,
        analysis,
        person_analysis,
        deferred_posts,
        pending_receipts,
        ownership_skipped_posts,
        acquisition_skipped_posts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_states_reject_untrusted_values_without_echoing_them() {
        let error = closed_state("private-untrusted-state".into(), &["publishing"]).unwrap_err();
        assert_eq!(
            error.message,
            "Stored observation facts do not satisfy their contract."
        );
        assert!(!error.message.contains("private"));
    }
    #[test]
    fn person_only_optional_disabled_flag_keeps_historical_validation_strict() {
        assert!(!analysis_disabled(None, true).unwrap());
        assert!(!analysis_disabled(Some(Value::Null), true).unwrap());
        for person_only in [false, true] {
            assert!(!analysis_disabled(Some(json!(false)), person_only).unwrap());
            assert!(analysis_disabled(Some(json!(true)), person_only).unwrap());
            assert!(analysis_disabled(Some(json!(0)), person_only).is_err());
            assert!(analysis_disabled(Some(json!("false")), person_only).is_err());
        }
        assert!(analysis_disabled(None, false).is_err());
        assert!(analysis_disabled(Some(Value::Null), false).is_err());
    }
    #[test]
    fn deferred_ordinals_refuse_invalid_or_truncated_sequence_claims() {
        assert!(validate_ordinals(&[]).is_ok());
        assert!(validate_ordinals(&[1, 3, 10000]).is_ok());
        for ordinals in [&[0][..], &[1, 1], &[2, 1], &[10001]] {
            assert!(validate_ordinals(ordinals).is_err());
        }
        assert!(validate_ordinals(&(1..=10001).collect::<Vec<_>>()).is_err());
        assert!(bounded(MAX_DEFERRED_POSTS + 1, MAX_DEFERRED_POSTS).is_err());
    }
    #[test]
    fn stored_completeness_preserves_absence_and_separates_photo_proof_bounds() {
        let stored = |size, sha512, completeness| {
            StoredByteIdentity::new(size, "a".repeat(64), sha512, "c".repeat(64), completeness)
        };
        let dual = stored(0, None, "legacy_dual_hash").unwrap();
        assert_eq!(serde_json::to_value(&dual).unwrap()["sha512"], Value::Null);
        assert!(dual.image_identity().is_err());
        let complete = stored(0, Some("b".repeat(128)), "complete_triple_hash").unwrap();
        assert!(complete.image_identity().is_err());
        assert!(stored(4, None, "complete_triple_hash").is_err());
        assert!(stored(4, Some("b".repeat(128)), "legacy_dual_hash").is_err());
        assert!(stored(4, Some("x".repeat(128)), "complete_triple_hash").is_err());
        assert!(stored(-1, None, "legacy_dual_hash").is_err());
        assert!(
            stored(
                scrapper_core::media::MAX_IMAGE_BYTES as i64 + 1,
                Some("b".repeat(128)),
                "complete_triple_hash"
            )
            .unwrap()
            .image_identity()
            .is_err()
        );
    }
    #[test]
    fn unsupported_historical_paths_stay_outside_the_unchanged_archive_reader() {
        assert!(supported_archive_path(Some("Profile"), "photo.jpg"));
        for (directory, filename) in [
            (None, "photo.jpg"),
            (Some(""), "photo.jpg"),
            (Some("../outside"), "photo.jpg"),
            (Some("Profile"), "CON.jpg"),
            (Some("Profile"), "photo."),
            (Some("Profile"), ".instagram-archive-id"),
        ] {
            assert!(!supported_archive_path(directory, filename));
        }
    }
    #[test]
    fn bounds_refuse_overflow_instead_of_reporting_a_truncated_proof() {
        assert!(bounded(MAX_ROWS, MAX_ROWS).is_ok());
        assert!(bounded(MAX_ROWS + 1, MAX_ROWS).is_err());
        let mut map = BTreeMap::from([("x".to_owned(), u64::MAX)]);
        assert!(increment(&mut map, "x").is_err());
        assert!(counts(json!({"invalid":-1})).is_err());
    }
    #[test]
    fn diagnostic_stages_are_closed_static_labels_without_stored_values() {
        for stage in [
            ObservationStage::ConfigurationDigest,
            ObservationStage::ProfileCounts,
            ObservationStage::RetainedByteBinding,
            ObservationStage::RetainedByteSize,
            ObservationStage::RetainedInstanceConflict,
            ObservationStage::RetainedInstanceCount,
        ] {
            let error = stage_failure(stage);
            assert!(error.message.starts_with("Observation refused: "));
            assert!(error.message.len() < 64);
            assert_eq!(error.kind, scrapper_core::ErrorKind::Conflict);
        }
        for predicate in [
            "media_object_identity",
            "byte_size",
            "sha256",
            "sha512",
            "blake3",
            "version_completeness",
            "object_completeness",
        ] {
            let error = retained_failure(predicate);
            assert_ne!(
                error.message,
                stage_failure(ObservationStage::RetainedByteBinding).message
            );
            assert!(error.message.len() < 64);
        }
        assert_eq!(
            retained_failure("UNTRUSTED_STORED_VALUE").message,
            "Observation refused: retained_byte_binding."
        );
    }
    #[test]
    fn policy_requires_the_actual_revision_digest_and_validates_overrides() {
        let config = scrapper_core::configuration::default_configuration().unwrap();
        let sha = canonical::sha256(config.as_value()).unwrap();
        let projection = policy(
            config.as_value().clone(),
            &sha,
            &json!({"run":{"post_limit":2}}),
            4,
        )
        .unwrap();
        assert_eq!(projection["run"]["post_limit"], 2);
        assert_eq!(projection["revision_id"], 4);
        assert_eq!(
            projection["processing_policy_sha256"],
            config.analysis_policy().unwrap().policy_sha256
        );
        assert_eq!(
            policy(config.as_value().clone(), &"0".repeat(64), &json!({}), 4)
                .unwrap_err()
                .message,
            "Observation refused: configuration_digest."
        );
        assert!(policy(config.into_value(), &sha, &json!({"not_a_policy":true}), 4).is_err());
    }
}
