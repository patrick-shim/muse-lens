//! Copies the database from one held, read-only snapshot.
use super::*;

pub(super) async fn database_state(
    transaction: &mut Transaction<'_, Postgres>,
    settings: &DeploymentSettings,
) -> Result<DatabaseState> {
    let compact: bool = sqlx::query_scalar(probes::COMPACT_MARKERS)
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup schema family could not be inspected."))?;
    if !compact {
        return Err(Error::conflict(
            "Compact backup requires the dedicated database.",
        ));
    }
    probes::verify_compact_identity(transaction).await?;
    let role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup role identity could not be read."))?;
    if role != DatabaseRole::Backup.name() {
        return Err(Error::conflict("Unexpected compact backup role."));
    }
    let state = DatabaseState {
        database: settings.postgres_policy.database.clone(),
        server_address: settings.postgres_address.to_string(),
        server_port: settings.postgres_policy.port,
        backup_role: role,
        schema_identity: Some(SchemaIdentity {
            epoch: COMPACT_EPOCH.into(),
            baseline_version: 1,
        }),
        migration_ledger: vec![compact_baseline()],
    };
    validate_schema(&state)?;
    Ok(state)
}

/// Holds the snapshot while the program for dumps reads it, and says what was in it.
pub(super) async fn copy_database(
    settings: &DeploymentSettings,
    service: &Path,
    keys: Keys,
    into: std::fs::File,
) -> Result<DatabaseState> {
    let pool = probes::pool(settings, DatabaseRole::Backup).await?;
    probes::verify_backup_role(&pool).await?;
    let mut transaction = pool
        .begin()
        .await
        .map_err(|_| Error::unavailable("The backup snapshot could not be opened."))?;
    hold_still(&mut transaction).await?;
    let state = database_state(&mut transaction, settings).await?;
    let snapshot = exported_snapshot(&mut transaction).await?;
    let mut arguments = probes::postgres_client_arguments(settings, service);
    arguments.push(OsString::from(&settings.postgres_client_image));
    arguments.extend(process::arguments(&[
        "pg_dump",
        "--format=custom",
        "--create",
        "--compress=6",
        "--lock-wait-timeout=5s",
        &format!("--snapshot={snapshot}"),
    ]));
    // It goes through this program, so that nothing of it lies on the disk before it is locked.
    let dump = process::docker_out(&arguments, Duration::from_secs(1800), move |mut dump| {
        let mut locked = keys.seal(into)?;
        std::io::copy(&mut dump, &mut locked)
            .map_err(|_| Error::unavailable("The backup could not be written."))?;
        let file = locked.finish()?;
        file.sync_all()
            .map_err(|_| Error::unavailable("The backup could not be synchronized."))
    })
    .await;
    transaction
        .rollback()
        .await
        .map_err(|_| Error::unavailable("The backup snapshot could not be released."))?;
    pool.close().await;
    dump?;
    Ok(state)
}

/// Reads only, for a bounded time, and never beside a change of the schema or of the roles.
async fn hold_still(transaction: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup snapshot could not be made read-only."))?;
    sqlx::query("SET LOCAL statement_timeout='30s'")
        .execute(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup query bound could not be set."))?;
    sqlx::query("SET LOCAL lock_timeout='5s'")
        .execute(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup lock bound could not be set."))?;
    let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(schema::OPERATION_LOCK)
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup operation lock could not be checked."))?;
    if !locked {
        return Err(Error::conflict(
            "Another schema, backup or privilege operation is active.",
        ));
    }
    Ok(())
}

async fn exported_snapshot(transaction: &mut Transaction<'_, Postgres>) -> Result<String> {
    let snapshot: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup snapshot could not be exported."))?;
    if snapshot.is_empty()
        || snapshot.len() > 128
        || !snapshot
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return Err(Error::unavailable(
            "The backup snapshot identity is invalid.",
        ));
    }
    Ok(snapshot)
}
