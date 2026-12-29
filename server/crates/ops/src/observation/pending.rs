//! Receipts that are not finished, with their upload and their tasks.
use super::*;

#[derive(Debug, Serialize)]
pub struct PendingReceiptObservation {
    pub receipt_id: Uuid,
    pub asset_id: i64,
    pub post_id: i64,
    pub slide_index: i32,
    pub post_state: Option<String>,
    pub post_sealed: Option<bool>,
    pub receipt_state: muselens_core::photos::media::ReceiptState,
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
    use muselens_core::photos::media::ReceiptState;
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
        || !(1..=muselens_core::photos::media::MAX_CAROUSEL_ASSETS as i32).contains(&slide_index)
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
pub(super) async fn pending_receipts(
    tx: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    job_id: Uuid,
) -> Result<Vec<PendingReceiptObservation>> {
    let rows = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/pending_receipts.sql"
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
