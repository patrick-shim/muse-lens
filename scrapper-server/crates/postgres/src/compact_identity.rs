//! Check a dedicated target without upgrading or repairing it on startup.
use scrapper_core::{Error, Result};
use sqlx::{Postgres, Transaction};

pub(super) async fn verify(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query("SET LOCAL search_path=pg_catalog")
        .execute(&mut **tx)
        .await
        .map_err(super::database_error)?;
    let dedicated: bool = sqlx::query_scalar(
        "SELECT current_database()='instagram_scrapper_db'
         AND current_user='instagram_runtime'
         AND current_setting('server_version_num')::int/10000=18
         AND current_setting('server_encoding')='UTF8'
         AND current_setting('default_transaction_read_only')='off'
         AND NOT pg_is_in_recovery()",
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(super::database_error)?;
    if !dedicated {
        return Err(Error::conflict(
            "The dedicated runtime database is unavailable.",
        ));
    }
    let digest: String = sqlx::query_scalar(include_str!("../sql/compact/identity.sql"))
        .fetch_one(&mut **tx)
        .await
        .map_err(super::database_error)?;
    if digest != include_str!("../sql/compact/identity.sha256").trim() {
        return Err(Error::conflict(
            "The library schema differs from this build.",
        ));
    }
    let privileges: bool = sqlx::query_scalar(include_str!("../sql/compact/runtime_access.sql"))
        .fetch_one(&mut **tx)
        .await
        .map_err(super::database_error)?;
    if !privileges {
        return Err(Error::conflict("Unexpected runtime role permissions."));
    }
    let standalone: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.settings
           WHERE id=-3 AND category='deployment' AND name='schema' AND active
           AND revision_no=1 AND document->>'sha256'=$1)
         AND NOT EXISTS(SELECT FROM library.storage_roots
          WHERE scanner_source_id IS NOT NULL OR scanner_relative_prefix IS NOT NULL)",
    )
    .bind(&digest)
    .fetch_one(&mut **tx)
    .await
    .map_err(super::database_error)?;
    if !standalone {
        return Err(Error::conflict(
            "The deployment identity or standalone storage configuration is invalid.",
        ));
    }
    Ok(())
}
