//! Handing out the check of a saved photo, and taking it back when its worker is gone.
use super::*;

impl ReceiptVerificationStore {
    pub(in crate::photos::worker) async fn reconcile_expired(
        &self,
        connection: &mut PgConnection,
    ) -> Result<u64> {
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
                    "../../../../sql/compact/worker/receipts/verification_directory.sql"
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
            if super::super::arrivals::known_places(connection, &scope)
                .await?
                .iter()
                .any(|place| place.folder.is_empty())
            {
                // It lies in the archive itself.
                alternative_folders.push(String::new());
            }
        }
        Ok(Some(ArchiveVerificationClaim {
            scope,
            alternative_folders,
            pending_archive_proof,
        }))
    }
}
