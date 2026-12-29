//! What several lists and counts read alike.
use muselens_core::{Error, Result};
use sqlx::{PgPool, Row, postgres::PgRow};
use uuid::Uuid;

/// Midnight in Korea, as an instant. Not `clock_timestamp()`: with that no index can find the rows.
pub(crate) const TODAY: &str =
    "(date_trunc('day',statement_timestamp() AT TIME ZONE 'Asia/Seoul') AT TIME ZONE 'Asia/Seoul')";

pub(crate) fn count(row: &PgRow, column: &str) -> Result<u64> {
    u64::try_from(row.get::<i64, _>(column))
        .map_err(|_| Error::conflict("Stored work counts are invalid."))
}

/// Without this, photos of an archive that is away would look as if there were none.
pub(crate) async fn archive_is_there(pool: &PgPool, archive: Uuid) -> Result<()> {
    let there: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.storage_roots
         WHERE archive_uuid=$1 AND enabled AND verification_status='healthy')",
    )
    .bind(archive)
    .fetch_one(pool)
    .await
    .map_err(crate::database_error)?;
    there
        .then_some(())
        .ok_or_else(|| Error::unavailable("The photo archive cannot be read now."))
}
