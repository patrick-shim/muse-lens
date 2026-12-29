//! The one database family this server accepts, and the lock its maintenance work shares.
use muselens_core::Result;
use sqlx::PgPool;

pub const COMPACT_MARKERS: &str = "SELECT to_regclass('library.photos') IS NOT NULL OR to_regclass('library.post_photos') IS NOT NULL OR to_regclass('library.processing_tasks') IS NOT NULL OR to_regclass('library.clients') IS NOT NULL OR to_regclass('library.settings') IS NOT NULL OR to_regclass('library.events') IS NOT NULL";
pub const OPERATION_LOCK: i64 = 1_144_711_903;
/// Parallel downloads require the dedicated archive's cross-folder byte guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserCapacity {
    Shared,
    Dedicated,
}
pub async fn verify(pool: &PgPool) -> Result<()> {
    verify_browser_capacity(pool).await.map(|_| ())
}

pub async fn verify_browser_capacity(pool: &PgPool) -> Result<BrowserCapacity> {
    let mut transaction = pool.begin().await.map_err(super::database_error)?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(super::database_error)?;
    crate::compact_identity::verify(&mut transaction).await?;
    transaction.commit().await.map_err(super::database_error)?;
    Ok(BrowserCapacity::Dedicated)
}
