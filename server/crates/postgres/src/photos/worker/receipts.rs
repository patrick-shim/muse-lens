//! Existing-file receipt tasks use independent leases and receipt-first locking.
mod claiming;
mod invalidation;
use super::{
    Blame,
    jobs::JobFinalizer,
    queries,
    rows::{self, AttemptIdentity},
};
use crate::{
    database_error,
    photos::asset_history::{HistoryPublication, commit_asset_history, resolve_catalog},
};
use async_trait::async_trait;
use chrono::Utc;
use muselens_core::photos::media::KnownPlace;
use muselens_core::{
    Error, Result,
    base::security::{hash_token, random_token, verify_constant_time},
    photos::media::{
        ArchiveVerificationClaim, ArchiveView, DetectionProvenance, MediaWorkScope,
        PublicationClaim, PublicationEvidence, PublishedFile, ReceiptState,
        ReceiptVerificationRepository, VerifiedImageMetadata, detection_document,
        retention_decision, verified_outcome, verify_report,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

pub(super) use invalidation::catalog_file_failed;

async fn verification_path(
    connection: &mut PgConnection,
    receipt: Uuid,
) -> Result<Option<(Uuid, String, String)>> {
    sqlx::query_as("SELECT archive_uuid,relative_directory,filename FROM library.receipts WHERE kind='asset' AND id=$1 AND archive_uuid IS NOT NULL")
        .bind(receipt).fetch_optional(connection).await.map_err(database_error)
}

/// Whether the worker can open this folder. The new library also knows folders in folders.
fn searchable(folder: &str) -> bool {
    let valid = |part| muselens_core::names::profiles::validate_folder_component(part).is_ok();
    folder.split('/').all(valid)
}

/// An old declaration without any bytes is not needed any more.
async fn abandon_declaration(
    connection: &mut PgConnection,
    scope: &MediaWorkScope,
    receipt: &PgRow,
) -> Result<()> {
    if let Some(upload) = receipt.get::<Option<Uuid>, _>("upload_id")
        && !crate::photos::uploads::close_unused(connection, upload, scope.job_id, scope.asset_id)
            .await?
    {
        return Err(Error::conflict(
            "Upload ownership changed during verification.",
        ));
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
        if active
            && (task.try_get::<String, _>("state").map_err(database_error)? != "processing"
                || receipt
                    .try_get::<String, _>("state")
                    .map_err(database_error)?
                    != "verifying_existing"
                || !rows::lease_live(&task)?)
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
        if let Some(proof) = rows::pending_archive_proof(&task)?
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
        blame: Blame,
    ) -> Result<String> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let (_, task) = Self::locked_claim(transaction.as_mut(), claim, true).await?;
        let retry = retryable
            && (!blame.costs_a_try()
                || i64::from(
                    task.try_get::<i32, _>("attempt_number")
                        .map_err(database_error)?,
                ) < i64::from(self.max_attempts));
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
            .bind(blame.costs_a_try())
            .bind(blame.waits())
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
        let (_, task) = Self::locked_claim(transaction.as_mut(), claim, true).await?;
        if let Some(proof) =
            rows::recordable_proof(&task, published, scope.byte_identity.byte_size, true)?
        {
            let bound = sqlx::query("UPDATE library.receipts SET archive_uuid=$2,relative_directory=$3,filename=$4 WHERE kind='asset' AND id=$1 AND (archive_uuid IS NULL OR (archive_uuid,relative_directory,filename)=($2,$3,$4))")
                .bind(scope.receipt_id).bind(scope.archive_uuid).bind(&scope.folder).bind(&published.filename)
                .execute(transaction.as_mut()).await.map_err(database_error)?;
            if bound.rows_affected() != 1 {
                return Err(Error::conflict("Verification path ownership changed."));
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
    async fn forget_archive_proof(&self, claim: &ArchiveVerificationClaim) -> Result<()> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        Self::locked_claim(transaction.as_mut(), claim, true).await?;
        sqlx::query("UPDATE library.receipts SET archive_uuid=NULL,relative_directory=NULL,filename=NULL WHERE kind='asset' AND id=$1")
            .bind(scope.receipt_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::RECEIPTS_RECORD_ARCHIVE_PROOF)
            .bind(None::<Value>)
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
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
        if evidence.is_some()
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
        let mut kept = None;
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
            let context = crate::photos::asset_history::HistoryContext::from_scope(scope);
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
            kept = Some(catalog.media_object_id);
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
        if let Some(photo) = kept {
            super::say_kept(scope, photo);
        }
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
        if task_state == "processing" && !rows::lease_live(&task)? {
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
