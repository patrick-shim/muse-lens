//! Existing-file receipt tasks use independent leases and receipt-first locking.
use super::{
    jobs::JobFinalizer,
    queries,
    rows::{self, AttemptIdentity},
};
use crate::{
    asset_history::{HistoryPublication, commit_asset_history, resolve_catalog},
    database_error,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::media::KnownPlace;
use muselens_core::{
    Error, Result,
    media::{
        ArchiveVerificationClaim, ArchiveView, DetectionProvenance, MediaWorkScope,
        PublicationClaim, PublicationEvidence, PublishedFile, ReceiptState,
        ReceiptVerificationRepository, VerifiedImageMetadata, detection_document,
        retention_decision, verified_outcome, verify_report,
    },
    security::{hash_token, random_token, verify_constant_time},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

async fn verification_path(
    connection: &mut PgConnection,
    receipt: Uuid,
) -> Result<Option<(Uuid, String, String)>> {
    sqlx::query_as("SELECT archive_uuid,relative_directory,filename FROM library.receipts WHERE kind='asset' AND id=$1 AND archive_uuid IS NOT NULL")
        .bind(receipt).fetch_optional(connection).await.map_err(database_error)
}

/// Whether the worker can open this folder. The new library also knows folders in folders.
fn searchable(folder: &str) -> bool {
    let valid = |part| muselens_core::profiles::validate_folder_component(part).is_ok();
    folder.split('/').all(valid)
}

/// An old declaration without any bytes is not needed any more.
async fn abandon_declaration(
    connection: &mut PgConnection,
    scope: &MediaWorkScope,
    receipt: &PgRow,
) -> Result<()> {
    if receipt.get::<bool, _>("dedicated")
        && let Some(upload) = receipt.get::<Option<Uuid>, _>("upload_id")
    {
        let closed = sqlx::query("UPDATE library.processing_tasks SET state='abandoned' WHERE kind='upload' AND id=$1 AND job_id=$2 AND asset_id=$3 AND state='declared' AND details->>'content_request_id' IS NULL AND started_at IS NULL AND details->>'staged_at' IS NULL AND details->>'byte_size' IS NULL")
            .bind(upload).bind(scope.job_id).bind(scope.asset_id).execute(connection).await.map_err(database_error)?;
        if closed.rows_affected() != 1 {
            return Err(Error::conflict(
                "Upload ownership changed during verification.",
            ));
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct ReceiptVerificationStore {
    pool: PgPool,
    archive_uuid: Uuid,
    lease_seconds: u32,
    max_attempts: u32,
}
impl ReceiptVerificationStore {
    pub fn new(pool: PgPool, archive_uuid: Uuid, lease_seconds: u32, max_attempts: u32) -> Self {
        Self {
            pool,
            archive_uuid,
            lease_seconds,
            max_attempts,
        }
    }
    pub(super) async fn record_verification_event(
        connection: &mut PgConnection,
        receipt: &PgRow,
        origin: &str,
        evidence: Value,
    ) -> Result<()> {
        let identity = rows::identity(receipt)?;
        sqlx::query(queries::RECEIPTS_VERIFICATION_EVENT)
            .bind(Uuid::new_v4())
            .bind(receipt.try_get::<Uuid, _>("id").map_err(database_error)?)
            .bind(origin)
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(evidence)
            .execute(connection)
            .await
            .map_err(database_error)?;
        Ok(())
    }
    pub(super) async fn reconcile_expired(&self, connection: &mut PgConnection) -> Result<u64> {
        let rows = sqlx::query(queries::RECEIPTS_EXPIRED_RECEIPTS)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        let mut recovered = 0;
        for row in rows {
            let task_id: Uuid = row.try_get("task_id").map_err(database_error)?;
            let task = sqlx::query(queries::RECEIPTS_EXPIRED_TASK)
                .bind(task_id)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database_error)?;
            let Some(task) = task else {
                continue;
            };
            let exhausted = i64::from(
                task.try_get::<i32, _>("attempt_number")
                    .map_err(database_error)?,
            ) >= i64::from(self.max_attempts);
            sqlx::query(queries::RECEIPTS_RECOVER_TASK)
                .bind(if exhausted { "failed" } else { "queued" })
                .bind(exhausted)
                .bind(task_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            if exhausted {
                sqlx::query(queries::RECEIPTS_EXHAUST_RECEIPT)
                    .bind(row.try_get::<Uuid, _>("id").map_err(database_error)?)
                    .execute(&mut *connection)
                    .await
                    .map_err(database_error)?;
            }
            recovered += 1;
        }
        Ok(recovered)
    }
    pub async fn claim(&self, worker_id: Uuid) -> Result<Option<ArchiveVerificationClaim>> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let claim = self
            .claim_transaction(transaction.as_mut(), worker_id)
            .await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(claim)
    }
    async fn claim_transaction(
        &self,
        connection: &mut PgConnection,
        worker_id: Uuid,
    ) -> Result<Option<ArchiveVerificationClaim>> {
        sqlx::query(queries::RECEIPTS_CLAIM_LOCK)
            .bind(1_144_711_905_i64)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        self.reconcile_expired(connection).await?;
        let receipt = sqlx::query(queries::RECEIPTS_CLAIM_RECEIPT)
            .bind(self.archive_uuid)
            .bind(self.archive_uuid)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?;
        let Some(row) = receipt else {
            return Ok(None);
        };
        let task_id: Uuid = row.try_get("task_id").map_err(database_error)?;
        let task = sqlx::query(queries::RECEIPTS_LOCKED_CLAIM_TASK)
            .bind(task_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?;
        let Some(task) = task else {
            return Ok(None);
        };
        let receipt_id: Uuid = row.try_get("id").map_err(database_error)?;
        let attempt = task
            .try_get::<i32, _>("attempt_number")
            .map_err(database_error)?
            .checked_add(1)
            .ok_or_else(|| Error::conflict("Receipt attempt count overflowed."))?;
        if i64::from(attempt) > i64::from(self.max_attempts) {
            sqlx::query(queries::RECEIPTS_EXHAUST_TASK)
                .bind(task_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_EXHAUST_CLAIM_RECEIPT)
                .bind(receipt_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            return Ok(None);
        }
        let fence = task
            .try_get::<i64, _>("fence_generation")
            .map_err(database_error)?
            .checked_add(1)
            .ok_or_else(|| Error::conflict("Receipt fence count overflowed."))?;
        let token = random_token(32);
        sqlx::query(queries::RECEIPTS_LEASE_TASK)
            .bind(worker_id)
            .bind(attempt)
            .bind(fence)
            .bind(hash_token(&token))
            .bind(f64::from(self.lease_seconds))
            .bind(task_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_TOUCH_WORKER)
            .bind(worker_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        let descriptor: Value = row.try_get("descriptor").map_err(database_error)?;
        let report =
            serde_json::from_value(row.try_get("accepted_report").map_err(database_error)?)
                .map_err(|_| Error::conflict("Stored accepted report is invalid."))?;
        let mut scope = rows::scope(
            &row,
            AttemptIdentity {
                task_id,
                receipt_id,
                worker_id,
                fence,
                token,
                report,
                mime: descriptor["declared_content_type"]
                    .as_str()
                    .ok_or_else(|| Error::conflict("Stored receipt MIME is missing."))?
                    .into(),
                observed: row.try_get("created_at").map_err(database_error)?,
            },
        )?;
        let pending_archive_proof = rows::pending_archive_proof(&task)?;
        let mut alternative_folders = Vec::new();
        if row
            .try_get::<bool, _>("dedicated")
            .map_err(database_error)?
        {
            if let Some(proof) = pending_archive_proof.as_ref() {
                // A pre-migration proof has no separate binding and belongs to
                // its original job folder. Never rediscover a retry by hash.
                if let Some((root, directory, filename)) =
                    verification_path(connection, receipt_id).await?
                {
                    if root != scope.archive_uuid || filename != proof.filename {
                        return Err(Error::conflict(
                            "Stored verification path differs from its proof.",
                        ));
                    }
                    scope.folder = directory;
                }
            } else {
                let identity = &scope.byte_identity;
                // Keep the complete authorization set on the claim so a heartbeat
                // can validate a pending proof even if it is on a later page.
                let mut after = String::new();
                loop {
                    let directories = sqlx::query_scalar::<_, String>(include_str!(
                        "../../sql/compact/worker/receipts/verification_directory.sql"
                    ))
                    .bind(&scope.storage_location_key)
                    .bind(identity.byte_size as i64)
                    .bind(&identity.sha256)
                    .bind(&identity.sha512)
                    .bind(&identity.blake3)
                    .bind(&scope.folder)
                    .bind(&after)
                    .fetch_all(&mut *connection)
                    .await
                    .map_err(database_error)?;
                    let full = directories.len() == 32;
                    for folder in directories {
                        if folder <= after {
                            return Err(Error::conflict("Archive folder cursor did not advance."));
                        }
                        after.clone_from(&folder);
                        if folder != scope.folder && searchable(&folder) {
                            alternative_folders.push(folder);
                        }
                    }
                    if !full {
                        break;
                    }
                }
                if super::arrivals::known_places(connection, &scope)
                    .await?
                    .iter()
                    .any(|place| place.folder.is_empty())
                {
                    // It lies in the archive itself.
                    alternative_folders.push(String::new());
                }
            }
        }
        Ok(Some(ArchiveVerificationClaim {
            scope,
            alternative_folders,
            pending_archive_proof,
        }))
    }
    async fn locked_claim(
        connection: &mut PgConnection,
        claim: &ArchiveVerificationClaim,
        active: bool,
    ) -> Result<(PgRow, PgRow)> {
        let scope = &claim.scope;
        sqlx::query(queries::RECEIPTS_LOCK_JOB)
            .bind(scope.job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_LOCK_ASSET)
            .bind(scope.asset_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        let receipt = sqlx::query(queries::RECEIPTS_LOCK_RECEIPT)
            .bind(scope.receipt_id)
            .bind(scope.job_id)
            .bind(scope.asset_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .ok_or_else(|| {
                Error::lease("worker_lease_lost", "Archive receipt scope disappeared.")
            })?;
        let task = sqlx::query(queries::RECEIPTS_LOCK_TASK)
            .bind(scope.task_id)
            .bind(scope.receipt_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .ok_or_else(|| {
                Error::lease(
                    "worker_lease_lost",
                    "Archive verification task disappeared.",
                )
            })?;
        let token: Option<Vec<u8>> = task.try_get("lease_token_sha256").map_err(database_error)?;
        if task
            .try_get::<Option<Uuid>, _>("worker_id")
            .map_err(database_error)?
            != Some(scope.worker_id)
            || task
                .try_get::<i64, _>("fence_generation")
                .map_err(database_error)?
                != scope.fence_generation
            || token.is_none_or(|v| !verify_constant_time(&v, &hash_token(&scope.lease_token)))
        {
            return Err(Error::lease(
                "worker_lease_lost",
                "Archive verification worker fence is stale.",
            ));
        }
        let expiry: Option<DateTime<Utc>> =
            task.try_get("lease_expires_at").map_err(database_error)?;
        if active
            && (task.try_get::<String, _>("state").map_err(database_error)? != "processing"
                || receipt
                    .try_get::<String, _>("state")
                    .map_err(database_error)?
                    != "verifying_existing"
                || expiry.is_none_or(|v| v <= Utc::now()))
        {
            return Err(Error::lease(
                "worker_lease_lost",
                "Archive verification lease is no longer active.",
            ));
        }
        if rows::identity(&receipt)? != scope.byte_identity {
            return Err(Error::conflict("Archive receipt byte identity changed."));
        }
        let report: Option<Uuid> = receipt.try_get("report_id").map_err(database_error)?;
        if report.map(|v| v.to_string()).as_deref()
            != Some(scope.accepted_client_report.report_id.as_str())
        {
            return Err(Error::lease(
                "worker_lease_lost",
                "Accepted report changed during archive verification.",
            ));
        }
        if receipt
            .try_get::<bool, _>("dedicated")
            .map_err(database_error)?
            && let Some(proof) = rows::pending_archive_proof(&task)?
            && let Some((root, directory, filename)) =
                verification_path(connection, scope.receipt_id).await?
            && (root != scope.archive_uuid
                || (directory != scope.folder && !claim.alternative_folders.contains(&directory))
                || filename != proof.filename)
        {
            return Err(Error::conflict(
                "Verification path differs from its recorded proof.",
            ));
        }
        Ok((receipt, task))
    }
    pub async fn heartbeat(&self, claim: &ArchiveVerificationClaim) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        Self::locked_claim(transaction.as_mut(), claim, true).await?;
        sqlx::query(queries::RECEIPTS_HEARTBEAT)
            .bind(f64::from(self.lease_seconds))
            .bind(claim.scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)
    }
    pub async fn fail(
        &self,
        claim: &ArchiveVerificationClaim,
        error: &Error,
        retryable: bool,
    ) -> Result<String> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let (_, task) = Self::locked_claim(transaction.as_mut(), claim, true).await?;
        let retry = retryable
            && i64::from(
                task.try_get::<i32, _>("attempt_number")
                    .map_err(database_error)?,
            ) < i64::from(self.max_attempts);
        let state = if retry {
            "retry_wait"
        } else if retryable {
            "failed"
        } else {
            "quarantined"
        };
        let receipt_state = if retry {
            "verifying_existing"
        } else if retryable {
            "deferred_error"
        } else {
            "quarantined"
        };
        sqlx::query(queries::RECEIPTS_FAIL_TASK)
            .bind(state)
            .bind(retry)
            .bind(&error.code)
            .bind("Archive verification failed; retry policy was applied.")
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_FAIL_RECEIPT)
            .bind(receipt_state)
            .bind(&error.code)
            .bind("Archive verification failed; retry policy was applied.")
            .bind(scope.receipt_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if !retry {
            JobFinalizer::close_completed_history(transaction.as_mut(), scope.job_id).await?;
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(state.into())
    }
    pub(super) async fn invalidate_receipt(
        connection: &mut PgConnection,
        receipt: &PgRow,
        scope: &MediaWorkScope,
        error_type: &str,
        evidence: &Value,
        invalidate_history: bool,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        let message = "Archive file failed independent live verification.";
        let asset_id: i64 = receipt.try_get("asset_id").map_err(database_error)?;
        let receipt_id: Uuid = receipt.try_get("id").map_err(database_error)?;
        let job_id: Uuid = receipt.try_get("job_id").map_err(database_error)?;
        let mut catalog_id: Option<i64> = None;
        if invalidate_history
            && let Some(version_id) = receipt
                .try_get::<Option<i64>, _>("verified_file_version_id")
                .map_err(database_error)?
            && let Some(version) = sqlx::query(queries::RECEIPTS_BOUND_VERSION)
                .bind(version_id)
                .bind(asset_id)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database_error)?
        {
            catalog_id = version
                .try_get("catalog_file_instance_id")
                .map_err(database_error)?;
        }
        if invalidate_history
            && catalog_id.is_none()
            && let Some(filename) = evidence["filename"].as_str().filter(|v| !v.is_empty())
        {
            let identity = rows::identity(receipt)?;
            if let Some(file) = sqlx::query(queries::RECEIPTS_CATALOG_BINDING)
                .bind(&scope.storage_location_key)
                .bind(&scope.folder)
                .bind(filename)
                .bind(identity.byte_size as i64)
                .bind(&identity.sha256)
                .bind(&identity.sha512)
                .bind(&identity.blake3)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database_error)?
            {
                catalog_id = Some(
                    file.try_get("catalog_file_instance_id")
                        .map_err(database_error)?,
                );
            }
        }
        if let Some(id) = catalog_id {
            sqlx::query(queries::RECEIPTS_FAIL_SHARED_JOBS)
                .bind(error_type)
                .bind(message)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_FAIL_SHARED_SCANS)
                .bind(&now)
                .bind(error_type)
                .bind(message)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_QUARANTINE_TASK)
                .bind(error_type)
                .bind(message)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_QUARANTINE_RECEIPT)
                .bind(error_type)
                .bind(message)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_ERROR_ASSET)
                .bind(error_type)
                .bind(message)
                .bind(&now)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_ERROR_ATTEMPTS)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_ERROR_PUBLICATIONS)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::RECEIPTS_MISSING_VERSION)
                .bind(&now)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            catalog_file_failed(
                connection,
                queries::RECEIPTS_MISSING_CATALOG_FILE,
                &now,
                Some(id),
                evidence,
            )
            .await?;
        }
        sqlx::query(queries::RECEIPTS_QUARANTINE_BOUND_RECEIPTS)
            .bind(error_type)
            .bind(message)
            .bind(receipt_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_QUARANTINE_BOUND_TASKS)
            .bind(error_type)
            .bind(message)
            .bind(receipt_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        if invalidate_history {
            sqlx::query(queries::RECEIPTS_ERROR_BOUND_ASSETS)
                .bind(error_type)
                .bind(message)
                .bind(&now)
                .bind(asset_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
        }
        let mut evidence = evidence.clone();
        let object = evidence
            .as_object_mut()
            .ok_or_else(|| Error::conflict("Integrity evidence must be an object."))?;
        object.insert("verification_result".into(), json!("failed"));
        object.insert("error_type".into(), json!(error_type));
        Self::record_verification_event(connection, receipt, "archive_file", evidence).await?;
        sqlx::query(queries::RECEIPTS_FAIL_JOB)
            .bind(error_type)
            .bind(message)
            .bind(job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_FAIL_SCAN)
            .bind(&now)
            .bind(error_type)
            .bind(message)
            .bind(job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        Ok(())
    }
    pub(super) async fn invalidate_upload_receipts(
        connection: &mut PgConnection,
        claim: &PublicationClaim,
        error_type: &str,
        evidence: &Value,
        catalog_id: Option<i64>,
        invalidate_history: bool,
    ) -> Result<()> {
        let rows = sqlx::query(queries::RECEIPTS_AFFECTED_RECEIPTS)
            .bind(claim.upload_id)
            .bind(catalog_id)
            .bind(catalog_id)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        for row in rows {
            Self::invalidate_receipt(
                connection,
                &row,
                &claim.scope,
                error_type,
                evidence,
                invalidate_history,
            )
            .await?;
        }
        Ok(())
    }
}
#[async_trait]
impl ReceiptVerificationRepository for ReceiptVerificationStore {
    async fn record_archive_proof(
        &self,
        claim: &ArchiveVerificationClaim,
        published: &PublishedFile,
    ) -> Result<()> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let (receipt, task) = Self::locked_claim(transaction.as_mut(), claim, true).await?;
        if let Some(proof) =
            rows::recordable_proof(&task, published, scope.byte_identity.byte_size, true)?
        {
            if receipt
                .try_get::<bool, _>("dedicated")
                .map_err(database_error)?
            {
                let bound = sqlx::query("UPDATE library.receipts SET archive_uuid=$2,relative_directory=$3,filename=$4 WHERE kind='asset' AND id=$1 AND (archive_uuid IS NULL OR (archive_uuid,relative_directory,filename)=($2,$3,$4))")
                    .bind(scope.receipt_id).bind(scope.archive_uuid).bind(&scope.folder).bind(&published.filename)
                    .execute(transaction.as_mut()).await.map_err(database_error)?;
                if bound.rows_affected() != 1 {
                    return Err(Error::conflict("Verification path ownership changed."));
                }
            }
            sqlx::query(queries::RECEIPTS_RECORD_ARCHIVE_PROOF)
                .bind(proof)
                .bind(scope.task_id)
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        transaction.commit().await.map_err(database_error)
    }
    async fn complete_candidate_verification(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
    ) -> Result<ReceiptState> {
        self.settle(claim, metadata, evidence, &ArchiveView::default())
            .await
    }
    async fn known_places(&self, claim: &ArchiveVerificationClaim) -> Result<Vec<KnownPlace>> {
        let mut connection = self.pool.acquire().await.map_err(database_error)?;
        super::arrivals::known_places(&mut connection, &claim.scope).await
    }
    async fn settle(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        mut evidence: Option<&mut dyn PublicationEvidence>,
        view: &ArchiveView,
    ) -> Result<ReceiptState> {
        if metadata.is_some() != evidence.is_some() {
            return Err(Error::conflict(
                "Candidate verification evidence is incomplete.",
            ));
        }
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let (receipt, task) = Self::locked_claim(transaction.as_mut(), claim, true).await?;
        rows::require_archive_proof(
            &task,
            evidence.as_deref().map(PublicationEvidence::published),
        )?;
        if receipt.get::<bool, _>("dedicated")
            && evidence.is_some()
            && let Some((_, directory, _)) =
                verification_path(transaction.as_mut(), scope.receipt_id).await?
            && directory != scope.folder
        {
            return Err(Error::conflict(
                "Settlement must use the verified directory.",
            ));
        }
        verify_report(
            &scope.accepted_client_report,
            &scope.analysis_policy,
            &scope.byte_identity,
        )?;
        if !retention_decision(
            &scope.accepted_client_report.analysis,
            &scope.analysis_policy,
        )?
        .0
        {
            return Err(Error::conflict(
                "Filtered receipts cannot request archive verification.",
            ));
        }
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        let mut version = None;
        let mut filename = None;
        let settlement = {
            let found = evidence
                .as_deref()
                .map(|proof| proof.published().filename.as_str());
            super::arrivals::assess(transaction.as_mut(), scope, found, view).await?
        };
        let state = if let (Some(metadata), Some(proof)) = (metadata, evidence.as_deref_mut()) {
            let outcome = verified_outcome(
                &scope.accepted_client_report,
                &scope.analysis_policy,
                metadata,
            )?;
            if !outcome.retained {
                return Err(Error::conflict(
                    "Filtered report cannot adopt an archive file.",
                ));
            }
            let published = proof.published().clone();
            if published.mtime_ns != metadata.file_mtime_ns {
                return Err(Error::conflict(
                    "Archive metadata does not match the verified file.",
                ));
            }
            filename = Some(published.filename.clone());
            let detection = detection_document(
                &scope.accepted_client_report,
                DetectionProvenance::ArchiveFile,
            )?;
            let publication = HistoryPublication {
                retained: true,
                action: &outcome.action,
                filename: Some(&published.filename),
                mtime_ns: Some(published.mtime_ns),
                observed_at: &now,
            };
            let context = crate::asset_history::HistoryContext::from_scope(scope);
            let document = serde_json::to_value(metadata)
                .map_err(|_| Error::conflict("Verified metadata cannot be serialized."))?;
            settlement
                .follow_spelling(transaction.as_mut(), scope, view)
                .await?;
            let catalog = resolve_catalog(
                transaction.as_mut(),
                &context,
                &document,
                &detection,
                &publication,
            )
            .await?;
            super::arrivals::record_similarity(transaction.as_mut(), catalog.media_object_id, view)
                .await?;
            version = Some(
                commit_asset_history(
                    transaction.as_mut(),
                    &context,
                    &document,
                    &detection,
                    &publication,
                    Some(&catalog),
                )
                .await?,
            );
            settlement
                .give_standard_name(
                    transaction.as_mut(),
                    scope,
                    catalog.media_object_id,
                    &metadata.file_suffix,
                    view,
                )
                .await?;
            let mut record = proof.evidence("precommit");
            record["verification_result"] = json!("verified");
            record["adoption_source"] = json!(published.adoption_source);
            Self::record_verification_event(transaction.as_mut(), &receipt, "archive_file", record)
                .await?;
            abandon_declaration(transaction.as_mut(), scope, &receipt).await?;
            ReceiptState::Retained
        } else {
            ReceiptState::AwaitingUpload
        };
        sqlx::query(queries::RECEIPTS_COMPLETE_RECEIPT)
            .bind(state.as_str())
            .bind(filename)
            .bind(version)
            .bind(state == ReceiptState::Retained)
            .bind(state.as_str())
            .bind(scope.receipt_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_COMPLETE_TASK)
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if let Some(proof) = evidence {
            tokio::task::block_in_place(|| proof.verify())?;
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(state)
    }
    async fn compensate_integrity(
        &self,
        claim: &ArchiveVerificationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let (receipt, task) = Self::locked_claim(transaction.as_mut(), claim, false).await?;
        let task_state: String = task.try_get("state").map_err(database_error)?;
        let receipt_state: String = receipt.try_get("state").map_err(database_error)?;
        if task_state == "quarantined" && receipt_state == "quarantined" {
            transaction.commit().await.map_err(database_error)?;
            return Ok(());
        }
        if !["processing", "succeeded"].contains(&task_state.as_str()) {
            return Err(Error::lease(
                "worker_lease_lost",
                "Archive verification can no longer be compensated.",
            ));
        }
        if task_state == "processing"
            && task
                .try_get::<Option<DateTime<Utc>>, _>("lease_expires_at")
                .map_err(database_error)?
                .is_none_or(|expiry| expiry <= Utc::now())
        {
            return Err(Error::lease(
                "worker_lease_lost",
                "Archive verification lease expired before integrity compensation.",
            ));
        }
        let invalidate_history = rows::pending_archive_proof(&task)?.is_none();
        Self::invalidate_receipt(
            transaction.as_mut(),
            &receipt,
            &claim.scope,
            failure_code,
            &evidence,
            invalidate_history,
        )
        .await?;
        transaction.commit().await.map_err(database_error)
    }
    async fn finalize_bound_jobs(&self, claim: &ArchiveVerificationClaim) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        JobFinalizer::close_completed_history(transaction.as_mut(), claim.scope.job_id).await?;
        transaction.commit().await.map_err(database_error)
    }
}

/// A file that is certainly gone is absent for the first time. Any other failed check says
/// only that its bytes must be read again.
pub(super) async fn catalog_file_failed(
    connection: &mut PgConnection,
    absent_query: &'static str,
    now: &str,
    catalog_id: Option<i64>,
    evidence: &Value,
) -> Result<()> {
    let query = if evidence["absent"] != true {
        sqlx::query(queries::RECEIPTS_UNVERIFIED_CATALOG_FILE)
    } else {
        sqlx::query(absent_query).bind(now)
    };
    query
        .bind(catalog_id)
        .execute(connection)
        .await
        .map_err(database_error)?;
    Ok(())
}
