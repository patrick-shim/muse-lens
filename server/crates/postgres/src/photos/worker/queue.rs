//! Publication tasks own their lease state and borrow one transaction per mutation.
use super::{
    Blame,
    jobs::JobFinalizer,
    queries,
    receipts::ReceiptVerificationStore,
    rows::{self, AttemptIdentity},
};
use crate::database_error;
use chrono::Utc;
use muselens_core::{
    Error, Result,
    base::security::{hash_token, random_token, verify_constant_time},
    photos::media::{
        AnalysisDecision, PreparedPublication, PreparedResult, PublicationClaim,
        VerifiedImageMetadata,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct PublicationQueue {
    pool: PgPool,
    receipts: Arc<ReceiptVerificationStore>,
    archive_uuid: Uuid,
    lease_seconds: u32,
    max_attempts: u32,
}
impl PublicationQueue {
    pub fn new(
        pool: PgPool,
        receipts: Arc<ReceiptVerificationStore>,
        archive_uuid: Uuid,
        lease_seconds: u32,
        max_attempts: u32,
    ) -> Self {
        Self {
            pool,
            receipts,
            archive_uuid,
            lease_seconds,
            max_attempts,
        }
    }
    /// Nothing waits for a time that only a wrong clock gave it. How many did.
    pub async fn after_clock_set_back(&self) -> Result<i64> {
        sqlx::query_scalar(queries::QUEUE_CLOCK_SET_BACK)
            .bind(f64::from(self.lease_seconds))
            .fetch_one(&self.pool)
            .await
            .map_err(database_error)
    }
    pub async fn reconcile(&self) -> Result<(u64, u64)> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let expired = sqlx::query(queries::QUEUE_RECOVER_TASKS)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        for row in &expired {
            sqlx::query(queries::QUEUE_RESET_UPLOAD)
                .bind(
                    row.try_get::<Uuid, _>("upload_id")
                        .map_err(database_error)?,
                )
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        let missing = sqlx::query(queries::QUEUE_MISSING_TASKS)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let mut created = 0;
        for row in missing {
            let inserted = sqlx::query(queries::QUEUE_ENQUEUE_TASK)
                .bind(Uuid::new_v4())
                .bind(row.try_get::<Uuid, _>("id").map_err(database_error)?)
                .bind(row.try_get::<Uuid, _>("job_id").map_err(database_error)?)
                .fetch_optional(transaction.as_mut())
                .await
                .map_err(database_error)?;
            created += u64::from(inserted.is_some());
        }
        let receipt_expired = self
            .receipts
            .reconcile_expired(transaction.as_mut())
            .await?;
        transaction.commit().await.map_err(database_error)?;
        Ok((expired.len() as u64 + receipt_expired, created))
    }
    pub async fn retained_staging_keys(&self, keys: &[String]) -> Result<Vec<String>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(queries::QUEUE_RETAINED_STAGING_KEYS)
            .bind(keys)
            .fetch_all(&self.pool)
            .await
            .map_err(database_error)?
            .into_iter()
            .map(|row| row.try_get("staging_object_key").map_err(database_error))
            .collect()
    }
    pub async fn claim(&self, worker_id: Uuid) -> Result<Option<PublicationClaim>> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let result = self
            .claim_transaction(transaction.as_mut(), worker_id)
            .await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(result)
    }
    async fn claim_transaction(
        &self,
        connection: &mut PgConnection,
        worker_id: Uuid,
    ) -> Result<Option<PublicationClaim>> {
        sqlx::query(queries::QUEUE_CLAIM_LOCK)
            .bind(1_144_711_905_i64)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        let row = sqlx::query(queries::QUEUE_CLAIM_TASK)
            .bind(self.archive_uuid)
            .bind(self.archive_uuid)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let task_id: Uuid = row.try_get("task_id").map_err(database_error)?;
        let upload_id: Uuid = row.try_get("upload_id").map_err(database_error)?;
        let attempt = row
            .try_get::<i32, _>("attempt_number")
            .map_err(database_error)?
            .checked_add(1)
            .ok_or_else(|| Error::conflict("Publication attempt count overflowed."))?;
        if i64::from(attempt) > i64::from(self.max_attempts) {
            sqlx::query(queries::QUEUE_EXHAUST_TASK)
                .bind(task_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::QUEUE_ERROR_UPLOAD)
                .bind(upload_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            sqlx::query(queries::QUEUE_DEFER_RECEIPT)
                .bind(upload_id)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?;
            JobFinalizer::close_bound_jobs(connection, upload_id).await?;
            return Ok(None);
        }
        let fence = sqlx::query(queries::QUEUE_NEXT_FENCE)
            .bind(task_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?
            .try_get::<i64, _>("fence")
            .map_err(database_error)?;
        let token = random_token(32);
        let prepared: Option<Value> = row.try_get("prepared_metadata").map_err(database_error)?;
        let state = if prepared.is_some() {
            "publishing"
        } else {
            "processing"
        };
        sqlx::query(queries::QUEUE_LEASE_TASK)
            .bind(state)
            .bind(worker_id)
            .bind(attempt)
            .bind(fence)
            .bind(hash_token(&token))
            .bind(f64::from(self.lease_seconds))
            .bind(task_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_UPLOAD_PHASE)
            .bind(state)
            .bind(upload_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_TOUCH_WORKER)
            .bind(worker_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_CLAIM_EVENT)
            .bind(task_id)
            .bind(fence)
            .bind(json!({"attempt":attempt}))
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        let prepared_result = if let Some(metadata) = prepared {
            Some(PreparedResult {
                metadata: serde_json::from_value::<VerifiedImageMetadata>(metadata)
                    .map_err(|_| Error::conflict("Stored prepared metadata is invalid."))?,
                detection: row.try_get("prepared_detection").map_err(database_error)?,
                retained: row.try_get("prepared_retained").map_err(database_error)?,
                decision: serde_json::from_value::<AnalysisDecision>(Value::String(
                    row.try_get("prepared_decision").map_err(database_error)?,
                ))
                .map_err(|_| Error::conflict("Stored prepared decision is invalid."))?,
                action: row.try_get("prepared_action").map_err(database_error)?,
            })
        } else {
            None
        };
        let publication = if row
            .try_get::<Option<Uuid>, _>("publication_id")
            .map_err(database_error)?
            .is_some()
        {
            Some(PreparedPublication {
                filename: row
                    .try_get("publication_filename")
                    .map_err(database_error)?,
                state: row.try_get("publication_state").map_err(database_error)?,
            })
        } else {
            None
        };
        let report = serde_json::from_value(
            row.try_get("accepted_client_report")
                .map_err(database_error)?,
        )
        .map_err(|_| Error::conflict("Stored client report is invalid."))?;
        let scope = rows::scope(
            &row,
            AttemptIdentity {
                task_id,
                receipt_id: row.try_get("receipt_id").map_err(database_error)?,
                worker_id,
                fence,
                token,
                report,
                mime: row
                    .try_get("declared_content_type")
                    .map_err(database_error)?,
                observed: row.try_get("upload_observed_at").map_err(database_error)?,
            },
        )?;
        Ok(Some(PublicationClaim {
            scope,
            upload_id,
            staging_object_key: row.try_get("staging_object_key").map_err(database_error)?,
            prepared_result,
            publication,
            pending_archive_proof: rows::pending_archive_proof(&row)?,
        }))
    }
    pub(super) async fn lock_claim_scope(
        connection: &mut PgConnection,
        claim: &PublicationClaim,
    ) -> Result<PgRow> {
        let scope = &claim.scope;
        sqlx::query(queries::QUEUE_LOCK_JOB)
            .bind(scope.job_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_LOCK_ASSET)
            .bind(scope.asset_id)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_LOCK_RECEIPT)
            .bind(scope.receipt_id)
            .bind(scope.job_id)
            .bind(scope.asset_id)
            .bind(claim.upload_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .ok_or_else(|| Error::conflict("Publication receipt disappeared."))
    }

    pub(super) async fn locked_claim(
        connection: &mut PgConnection,
        claim: &PublicationClaim,
    ) -> Result<PgRow> {
        let scope = &claim.scope;
        let receipt = Self::lock_claim_scope(connection, claim).await?;
        let task = sqlx::query(queries::QUEUE_LOCK_TASK)
            .bind(scope.task_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .ok_or_else(|| {
                Error::lease("worker_lease_lost", "Publication task no longer exists.")
            })?;
        let owner: Option<Uuid> = task.try_get("worker_id").map_err(database_error)?;
        let token: Option<Vec<u8>> = task.try_get("lease_token_sha256").map_err(database_error)?;
        let state: String = task.try_get("state").map_err(database_error)?;
        if owner != Some(scope.worker_id)
            || task
                .try_get::<i64, _>("fence_generation")
                .map_err(database_error)?
                != scope.fence_generation
            || token.is_none_or(|v| !verify_constant_time(&v, &hash_token(&scope.lease_token)))
            || !["processing", "publishing"].contains(&state.as_str())
            || !rows::lease_live(&task)?
        {
            return Err(Error::lease(
                "worker_lease_lost",
                "Publication task lease or fence is stale.",
            ));
        }
        let report_id: Option<Uuid> = receipt.try_get("report_id").map_err(database_error)?;
        if receipt
            .try_get::<String, _>("state")
            .map_err(database_error)?
            != "publishing"
            || report_id.map(|v| v.to_string()).as_deref()
                != Some(scope.accepted_client_report.report_id.as_str())
            || rows::identity(&receipt)? != scope.byte_identity
        {
            return Err(Error::conflict(
                "Publication receipt no longer matches accepted bytes and report.",
            ));
        }
        Ok(task)
    }
    pub async fn heartbeat(&self, claim: &PublicationClaim) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        Self::locked_claim(transaction.as_mut(), claim).await?;
        sqlx::query(queries::QUEUE_HEARTBEAT)
            .bind(f64::from(self.lease_seconds))
            .bind(claim.scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)
    }
    pub async fn defer(
        &self,
        claim: &PublicationClaim,
        error: &Error,
        blame: Blame,
    ) -> Result<String> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let task = Self::locked_claim(transaction.as_mut(), claim).await?;
        let exhausted = blame.costs_a_try()
            && i64::from(
                task.try_get::<i32, _>("attempt_number")
                    .map_err(database_error)?,
            ) >= i64::from(self.max_attempts);
        let next = if exhausted { "failed" } else { "retry_wait" };
        sqlx::query(queries::QUEUE_DEFER_TASK)
            .bind(next)
            .bind(next)
            .bind(&error.code)
            .bind("Publication failed; retry policy was applied.")
            .bind(claim.scope.task_id)
            .bind(blame.costs_a_try())
            .bind(blame.waits())
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_DEFER_UPLOAD)
            .bind(next)
            .bind(&error.code)
            .bind("Publication failed; retry policy was applied.")
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_DEFER_RECEIPT_STATE)
            .bind(if exhausted {
                "deferred_error"
            } else {
                "publishing"
            })
            .bind(&error.code)
            .bind("Publication failed; retry policy was applied.")
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if exhausted {
            JobFinalizer::close_bound_jobs(transaction.as_mut(), claim.upload_id).await?;
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(next.into())
    }
    pub async fn quarantine(&self, claim: &PublicationClaim, error: &Error) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let task = Self::locked_claim(transaction.as_mut(), claim).await?;
        sqlx::query(queries::QUEUE_QUARANTINE_TASK)
            .bind(&error.code)
            .bind("Publication could not establish valid retained media.")
            .bind(claim.scope.task_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_QUARANTINE_UPLOAD)
            .bind(&error.code)
            .bind("Publication could not establish valid retained media.")
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        sqlx::query(queries::QUEUE_QUARANTINE_RECEIPT)
            .bind(&error.code)
            .bind("Publication could not establish valid retained media.")
            .bind(claim.upload_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if rows::pending_archive_proof(&task)?.is_none() {
            sqlx::query(queries::QUEUE_ERROR_ASSET)
                .bind(&error.code)
                .bind("Publication could not establish valid retained media.")
                .bind(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false))
                .bind(claim.scope.asset_id)
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        JobFinalizer::close_bound_jobs(transaction.as_mut(), claim.upload_id).await?;
        transaction.commit().await.map_err(database_error)
    }
}
