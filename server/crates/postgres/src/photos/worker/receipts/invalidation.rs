//! What happens to the receipts of a photo whose file turns out to be damaged.
use super::*;

/// A file that is certainly gone is absent for the first time. Any other failed check says
/// only that its bytes must be read again.
pub(in crate::photos::worker) async fn catalog_file_failed(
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

impl ReceiptVerificationStore {
    pub(in crate::photos::worker) async fn invalidate_receipt(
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
        sqlx::query(queries::JOBS_END_RUNS)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        Ok(())
    }
    pub(in crate::photos::worker) async fn invalidate_upload_receipts(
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
