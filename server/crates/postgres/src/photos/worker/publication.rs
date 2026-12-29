//! Prepared byte evidence and atomic archive publication with integrity compensation.
use super::{
    jobs::JobFinalizer, queries, queue::PublicationQueue, receipts::ReceiptVerificationStore, rows,
};
use crate::{
    database_error,
    photos::asset_history::{HistoryPublication, commit_asset_history, resolve_catalog},
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::{
        canonical,
        security::{hash_token, verify_constant_time},
    },
    photos::media::{
        ArchiveView, ByteIdentity, PreparedResult, PublicationClaim, PublicationEvidence,
        PublicationRepository, PublishedFile, RetentionOutcome, VerifiedImageMetadata,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

mod integrity;

#[derive(Clone)]
pub struct PublicationStore {
    pool: PgPool,
}
impl PublicationStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    async fn bind_filename(
        connection: &mut PgConnection,
        claim: &PublicationClaim,
        identity: &ByteIdentity,
        filename: &str,
    ) -> Result<()> {
        let scope = &claim.scope;
        let publication = sqlx::query(queries::PUBLICATION_LOCKED_PATH)
            .bind(scope.task_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let state: String = publication.try_get("state").map_err(database_error)?;
        if !["preparing", "publishing", "error"].contains(&state.as_str())
            || rows::identity(&publication)? != *identity
        {
            return Err(Error::conflict(
                "Prepared archive publication no longer matches verified bytes.",
            ));
        }
        let rows = sqlx::query(queries::PUBLICATION_OTHER_PATH_BINDINGS)
            .bind(scope.task_id)
            .bind(&scope.storage_location_key)
            .bind(&scope.folder)
            .bind(filename)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        for row in rows {
            if rows::identity(&row)? != *identity {
                return Err(Error::conflict(
                    "Archive pathname is already bound to different bytes.",
                ));
            }
        }
        sqlx::query(queries::PUBLICATION_BIND_FILENAME)
            .bind(filename)
            .bind(scope.task_id)
            .execute(connection)
            .await
            .map_err(database_error)?;
        Ok(())
    }
}
#[async_trait]
impl PublicationRepository for PublicationStore {
    async fn prepare_result(
        &self,
        claim: &PublicationClaim,
        metadata: &VerifiedImageMetadata,
        outcome: &RetentionOutcome,
        filename: &str,
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
    ) -> Result<PreparedResult> {
        if !outcome.retained || metadata.byte_identity != claim.scope.byte_identity {
            return Err(Error::conflict(
                "Filtered or mismatched bytes cannot prepare an archive publication.",
            ));
        }
        let scope = &claim.scope;
        let result = PreparedResult {
            metadata: metadata.clone(),
            detection: outcome.detection.clone(),
            retained: outcome.retained,
            decision: outcome.decision,
            action: outcome.action.clone(),
        };
        let digest = canonical::sha256(&result)?;
        let document = serde_json::to_value(metadata)
            .map_err(|_| Error::invalid("Verified metadata cannot be serialized."))?;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        PublicationQueue::locked_claim(transaction.as_mut(), claim).await?;
        let prior = sqlx::query(queries::PUBLICATION_PRIOR_RESULT)
            .bind(scope.task_id)
            .fetch_optional(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if let Some(prior) = prior {
            if prior
                .try_get::<String, _>("result_sha256")
                .map_err(database_error)?
                != digest
            {
                return Err(Error::conflict(
                    "Prepared publication conflicts with immutable result history.",
                ));
            }
        } else {
            super::arrivals::hold_destination(transaction.as_mut(), scope, filename).await?;
            sqlx::query(queries::PUBLICATION_INSERT_RESULT)
                .bind(scope.task_id)
                .bind(scope.fence_generation)
                .bind(outcome.retained)
                .bind(outcome.decision.as_str())
                .bind(&outcome.action)
                .bind(&document)
                .bind(&outcome.detection)
                .bind(digest)
                .bind(started_at)
                .bind(finished_at)
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        sqlx::query(queries::PUBLICATION_SET_UPLOAD_METADATA)
            .bind("publishing")
            .bind(&metadata.detected_mime_type)
            .bind(&metadata.image_format)
            .bind(metadata.pixel_width as i32)
            .bind(metadata.pixel_height as i32)
            .bind(metadata.display_width as i32)
            .bind(metadata.display_height as i32)
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let identity = &metadata.byte_identity;
        sqlx::query(queries::PUBLICATION_RESERVE_PUBLICATION)
            .bind(Uuid::new_v4())
            .bind(claim.upload_id)
            .bind(scope.task_id)
            .bind(&scope.storage_location_key)
            .bind(&scope.folder)
            .bind(filename)
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let publication = sqlx::query(queries::PUBLICATION_LOCKED_PUBLICATION)
            .bind(scope.task_id)
            .fetch_one(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if publication
            .try_get::<String, _>("filename")
            .map_err(database_error)?
            != filename
            || publication
                .try_get::<String, _>("state")
                .map_err(database_error)?
                == "conflicting"
        {
            return Err(Error::conflict(
                "Prepared publication filename conflicts with history.",
            ));
        }
        sqlx::query(queries::PUBLICATION_SET_PUBLICATION_PUBLISHING)
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::PUBLICATION_SET_TASK_PUBLISHING)
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::PUBLICATION_PREPARED_EVENT).bind(scope.task_id).bind(scope.fence_generation).bind(json!({"retained":outcome.retained,"decision":outcome.decision,"action":outcome.action})).execute(transaction.as_mut()).await.map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        Ok(result)
    }
    async fn record_archive_proof(
        &self,
        claim: &PublicationClaim,
        published: &PublishedFile,
    ) -> Result<()> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let task = PublicationQueue::locked_claim(transaction.as_mut(), claim).await?;
        if task.try_get::<String, _>("state").map_err(database_error)? != "publishing" {
            return Err(Error::conflict(
                "Archive proof requires a prepared publication.",
            ));
        }
        if let Some(proof) =
            rows::recordable_proof(&task, published, scope.byte_identity.byte_size, false)?
        {
            Self::bind_filename(
                transaction.as_mut(),
                claim,
                &scope.byte_identity,
                &published.filename,
            )
            .await?;
            sqlx::query(queries::PUBLICATION_RECORD_ARCHIVE_PROOF)
                .bind(proof)
                .bind(scope.task_id)
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        transaction.commit().await.map_err(database_error)
    }
    async fn forget_archive_proof(&self, claim: &PublicationClaim) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        PublicationQueue::locked_claim(transaction.as_mut(), claim).await?;
        sqlx::query(queries::PUBLICATION_RECORD_ARCHIVE_PROOF)
            .bind(None::<Value>)
            .bind(claim.scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)
    }
    async fn destination(
        &self,
        claim: &PublicationClaim,
        suffix: &str,
        names: &[String],
    ) -> Result<String> {
        let mut connection = self.pool.acquire().await.map_err(database_error)?;
        super::arrivals::destination(&mut connection, &claim.scope, suffix, names).await
    }
    async fn finalize(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
    ) -> Result<String> {
        self.finalize_seen(claim, evidence, &ArchiveView::default())
            .await
    }
    async fn finalize_seen(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
        view: &ArchiveView,
    ) -> Result<String> {
        let scope = &claim.scope;
        let published = evidence.published().clone();
        if published.adopted != published.adoption_source.is_some() {
            return Err(Error::conflict("Archive adoption lacks its true source."));
        }
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let task = PublicationQueue::locked_claim(transaction.as_mut(), claim).await?;
        rows::require_archive_proof(&task, Some(&published))?;
        let result = sqlx::query(queries::PUBLICATION_PREPARED_RESULT)
            .bind(scope.task_id)
            .fetch_one(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let metadata_document: Value = result.try_get("metadata").map_err(database_error)?;
        let detection: Value = result.try_get("detection").map_err(database_error)?;
        let retained: bool = result.try_get("retained").map_err(database_error)?;
        let action: String = result.try_get("action").map_err(database_error)?;
        let metadata: VerifiedImageMetadata = serde_json::from_value(metadata_document.clone())
            .map_err(|_| Error::conflict("Prepared image metadata is invalid."))?;
        if !retained || metadata.byte_identity != scope.byte_identity {
            return Err(Error::conflict(
                "Prepared result disagrees with the verified publication.",
            ));
        }
        Self::bind_filename(
            transaction.as_mut(),
            claim,
            &metadata.byte_identity,
            &published.filename,
        )
        .await?;
        let settlement =
            super::arrivals::assess(transaction.as_mut(), scope, Some(&published.filename), view)
                .await?;
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        let context = crate::photos::asset_history::HistoryContext::from_scope(scope);
        let publication = HistoryPublication {
            retained,
            action: &action,
            filename: Some(&published.filename),
            mtime_ns: Some(published.mtime_ns),
            observed_at: &now,
        };
        settlement
            .follow_spelling(transaction.as_mut(), scope, view)
            .await?;
        let catalog = resolve_catalog(
            transaction.as_mut(),
            &context,
            &metadata_document,
            &detection,
            &publication,
        )
        .await?;
        super::arrivals::record_similarity(transaction.as_mut(), catalog.media_object_id, view)
            .await?;
        let version_id = commit_asset_history(
            transaction.as_mut(),
            &context,
            &metadata_document,
            &detection,
            &publication,
            Some(&catalog),
        )
        .await?;
        sqlx::query(queries::PUBLICATION_COMMIT_PUBLICATION)
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        // The publication holds its name until here.
        settlement
            .give_standard_name(
                transaction.as_mut(),
                scope,
                catalog.media_object_id,
                &metadata.file_suffix,
                view,
            )
            .await?;
        sqlx::query(queries::PUBLICATION_FINISH_TASK)
            .bind("succeeded")
            .bind(scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::PUBLICATION_FINISH_UPLOAD)
            .bind("retained")
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if published.adopted {
            sqlx::query(queries::PUBLICATION_ADOPTED_EVENT).bind(scope.task_id).bind(scope.fence_generation).bind(json!({"filename":published.filename,"byte_size":scope.byte_identity.byte_size,"sha256":scope.byte_identity.sha256,"sha512":scope.byte_identity.sha512,"blake3":scope.byte_identity.blake3,"source":published.adoption_source})).execute(transaction.as_mut()).await.map_err(database_error)?;
        }
        sqlx::query(queries::PUBLICATION_COMMITTED_EVENT)
            .bind(scope.task_id)
            .bind(scope.fence_generation)
            .bind(json!({"state":"succeeded"}))
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let receipt = sqlx::query(queries::PUBLICATION_LOCKED_RECEIPT)
            .bind(scope.receipt_id)
            .bind(scope.job_id)
            .bind(scope.asset_id)
            .bind(claim.upload_id)
            .fetch_one(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if rows::identity(&receipt)? != scope.byte_identity
            || receipt
                .try_get::<String, _>("state")
                .map_err(database_error)?
                != "publishing"
            || receipt
                .try_get::<Option<Uuid>, _>("report_id")
                .map_err(database_error)?
                .map(|v| v.to_string())
                .as_deref()
                != Some(scope.accepted_client_report.report_id.as_str())
        {
            return Err(Error::conflict(
                "Client receipt no longer matches the prepared publication.",
            ));
        }
        sqlx::query(queries::PUBLICATION_RETAIN_RECEIPT)
            .bind(version_id)
            .bind(scope.receipt_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        ReceiptVerificationStore::record_verification_event(transaction.as_mut(),&receipt,"staged_file",json!({"verification_result":"verified","upload_id":claim.upload_id,"worker_fence_generation":scope.fence_generation})).await?;
        ReceiptVerificationStore::record_verification_event(transaction.as_mut(),&receipt,"archive_file",json!({"verification_result":"verified","filename":published.filename,"adopted":published.adopted,"adoption_source":published.adoption_source})).await?;
        // The owned descriptor proof is deliberately the final transaction action.
        tokio::task::block_in_place(|| evidence.verify())?;
        transaction.commit().await.map_err(database_error)?;
        super::say_kept(scope, catalog.media_object_id);
        Ok("succeeded".into())
    }
    async fn finalize_bound_jobs(&self, claim: &PublicationClaim) -> Result<()> {
        let scope = &claim.scope;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let task = sqlx::query(queries::PUBLICATION_COMPLETED_TASK)
            .bind(scope.task_id)
            .fetch_one(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if task.try_get::<String, _>("state").map_err(database_error)? != "succeeded"
            || task
                .try_get::<i64, _>("fence_generation")
                .map_err(database_error)?
                != scope.fence_generation
        {
            return Err(Error::conflict(
                "Publication state changed before terminal job closure.",
            ));
        }
        JobFinalizer::close_bound_jobs(transaction.as_mut(), claim.upload_id).await?;
        let jobs = sqlx::query(queries::PUBLICATION_RECEIPT_JOBS)
            .bind(claim.upload_id)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        for job in jobs {
            JobFinalizer::close_completed_history(
                transaction.as_mut(),
                job.try_get("job_id").map_err(database_error)?,
            )
            .await?;
        }
        transaction.commit().await.map_err(database_error)
    }
    async fn compensate_integrity(
        &self,
        claim: &PublicationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()> {
        integrity::compensate(&self.pool, claim, failure_code, evidence).await
    }
}
