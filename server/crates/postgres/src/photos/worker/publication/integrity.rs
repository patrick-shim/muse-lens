//! A photo that was published and then not found right on the NAS: everything that says it is
//! kept is taken back, at once.
use super::*;
use sqlx::postgres::PgRow;

const MESSAGE: &str = "Archive publication failed independent live verification.";

pub(super) async fn compensate(
    pool: &PgPool,
    claim: &PublicationClaim,
    failure_code: &str,
    evidence: Value,
) -> Result<()> {
    let scope = &claim.scope;
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let mut transaction = pool.begin().await.map_err(database_error)?;
    // Match the heartbeat's job, asset and receipt order before waiting on the task.
    PublicationQueue::lock_claim_scope(transaction.as_mut(), claim).await?;
    let task = sqlx::query(queries::PUBLICATION_FENCED_TASK)
        .bind(scope.task_id)
        .fetch_one(transaction.as_mut())
        .await
        .map_err(database_error)?;
    let publication = sqlx::query(queries::PUBLICATION_PUBLICATION_BINDING)
        .bind(scope.task_id)
        .fetch_one(transaction.as_mut())
        .await
        .map_err(database_error)?;
    same_binding(claim, &publication)?;
    let task_state: String = task.try_get("state").map_err(database_error)?;
    let publication_state: String = publication.try_get("state").map_err(database_error)?;
    let fence: i64 = task.try_get("fence_generation").map_err(database_error)?;
    if task_state == "quarantined"
        && publication_state == "conflicting"
        && fence == scope.fence_generation
    {
        transaction.commit().await.map_err(database_error)?;
        return Ok(());
    }
    may_take_back(claim, &task, &task_state, &publication_state)?;
    // A pending intent has no retained projection. Its failure cannot invalidate
    // earlier receipts/canonical history that happen to share its attempted path.
    let pending = rows::pending_archive_proof(&task)?.is_some();
    let projection = projection(transaction.as_mut(), claim, pending, &task_state).await?;
    let catalog_id = projection.as_ref().map(catalog_file).transpose()?.flatten();
    let stored_filename: String = publication.try_get("filename").map_err(database_error)?;
    let filename = evidence["filename"]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or(&stored_filename);
    sqlx::query(queries::PUBLICATION_CONFLICT_PUBLICATION)
        .bind(filename)
        .bind(failure_code)
        .bind(MESSAGE)
        .bind(scope.task_id)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_QUARANTINE_TASK)
        .bind(failure_code)
        .bind(MESSAGE)
        .bind(scope.task_id)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_ERROR_UPLOAD)
        .bind(failure_code)
        .bind(MESSAGE)
        .bind(claim.upload_id)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    if !pending {
        sqlx::query(queries::PUBLICATION_ERROR_ASSET)
            .bind(failure_code)
            .bind(MESSAGE)
            .bind(&now)
            .bind(&now)
            .bind(scope.asset_id)
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
    }
    if let Some(row) = &projection {
        history_failed(
            transaction.as_mut(),
            claim,
            row,
            catalog_id,
            &now,
            &evidence,
        )
        .await?;
    }
    ReceiptVerificationStore::invalidate_upload_receipts(
        transaction.as_mut(),
        claim,
        failure_code,
        &evidence,
        catalog_id,
        !pending,
    )
    .await?;
    sqlx::query(queries::PUBLICATION_INTEGRITY_EVENT)
        .bind(scope.task_id)
        .bind(scope.fence_generation)
        .bind(json!({"error_type":failure_code,"error_message":MESSAGE,"publication":evidence}))
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_FAIL_JOB)
        .bind(claim.upload_id)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_FAIL_SCAN)
        .bind(&now)
        .bind(claim.upload_id)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    sqlx::query(queries::JOBS_END_RUNS)
        .execute(transaction.as_mut())
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)
}

/// The publication still is of this upload, place and bytes.
fn same_binding(claim: &PublicationClaim, publication: &PgRow) -> Result<()> {
    let scope = &claim.scope;
    if publication
        .try_get::<Uuid, _>("upload_id")
        .map_err(database_error)?
        != claim.upload_id
        || publication
            .try_get::<String, _>("storage_location_key")
            .map_err(database_error)?
            != scope.storage_location_key
        || publication
            .try_get::<String, _>("relative_directory")
            .map_err(database_error)?
            != scope.folder
        || rows::identity(publication)? != scope.byte_identity
    {
        return Err(Error::conflict(
            "Publication binding changed before integrity compensation.",
        ));
    }
    Ok(())
}

/// This worker still holds the task, and it is far enough to be taken back.
fn may_take_back(
    claim: &PublicationClaim,
    task: &PgRow,
    task_state: &str,
    publication_state: &str,
) -> Result<()> {
    let scope = &claim.scope;
    let fence: i64 = task.try_get("fence_generation").map_err(database_error)?;
    let token: Option<Vec<u8>> = task.try_get("lease_token_sha256").map_err(database_error)?;
    if task
        .try_get::<Option<Uuid>, _>("worker_id")
        .map_err(database_error)?
        != Some(scope.worker_id)
        || fence != scope.fence_generation
        || token.is_none_or(|v| !verify_constant_time(&v, &hash_token(&scope.lease_token)))
    {
        return Err(Error::lease(
            "worker_lease_lost",
            "Worker fence changed before integrity compensation.",
        ));
    }
    if !["publishing", "succeeded"].contains(&task_state)
        || !["publishing", "committed"].contains(&publication_state)
    {
        return Err(Error::conflict(
            "Publication cannot be compensated in its current state.",
        ));
    }
    if task_state == "publishing" && !rows::lease_live(task)? {
        return Err(Error::lease(
            "worker_lease_lost",
            "Publication lease expired before integrity compensation.",
        ));
    }
    Ok(())
}

fn catalog_file(row: &PgRow) -> Result<Option<i64>> {
    row.try_get("catalog_file_instance_id")
        .map_err(database_error)
}

/// The history this very task wrote, if it came that far.
async fn projection(
    connection: &mut PgConnection,
    claim: &PublicationClaim,
    pending: bool,
    task_state: &str,
) -> Result<Option<PgRow>> {
    let scope = &claim.scope;
    let mut projections = sqlx::query(queries::PUBLICATION_COMMITTED_BINDINGS)
        .bind(scope.asset_id)
        .bind(scope.task_id.to_string())
        .fetch_all(connection)
        .await
        .map_err(database_error)?;
    if projections.len() > 1 {
        return Err(Error::conflict(
            "Publication history is not task-local and unique.",
        ));
    }
    let projection = projections.pop();
    if pending && projection.is_some() {
        return Err(Error::conflict(
            "A pending archive proof already has retained history.",
        ));
    }
    if task_state == "succeeded" {
        let committed = match &projection {
            Some(row) => {
                catalog_file(row)?.is_some()
                    && row
                        .try_get::<String, _>("publication_state")
                        .is_ok_and(|state| state == "committed")
            }
            None => false,
        };
        if !committed {
            return Err(Error::conflict(
                "Committed projections cannot be correlated safely.",
            ));
        }
    }
    Ok(projection)
}

async fn history_failed(
    connection: &mut PgConnection,
    claim: &PublicationClaim,
    row: &PgRow,
    catalog_id: Option<i64>,
    now: &str,
    evidence: &Value,
) -> Result<()> {
    let scope = &claim.scope;
    sqlx::query(queries::PUBLICATION_ERROR_ATTEMPT)
        .bind(
            row.try_get::<i64, _>("attempt_id")
                .map_err(database_error)?,
        )
        .bind(scope.asset_id)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_ERROR_SOURCE_PUBLICATION)
        .bind(
            row.try_get::<i64, _>("publication_id")
                .map_err(database_error)?,
        )
        .bind(scope.asset_id)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    sqlx::query(queries::PUBLICATION_MISSING_VERSION)
        .bind(now)
        .bind(
            row.try_get::<i64, _>("file_version_id")
                .map_err(database_error)?,
        )
        .bind(scope.asset_id)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    crate::photos::worker::receipts::catalog_file_failed(
        &mut *connection,
        queries::PUBLICATION_MISSING_CATALOG_FILE,
        now,
        catalog_id,
        evidence,
    )
    .await?;
    Ok(())
}
