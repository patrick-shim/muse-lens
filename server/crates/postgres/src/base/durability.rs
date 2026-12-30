//! Whether PostgreSQL waits for its disk before it says that something is stored. These settings
//! are on in every new one. Without them a power cut can take back what an app was told was
//! saved, or damage the database.
use crate::database_error;
use muselens_core::Result;
use sqlx::PgExecutor;

pub async fn is_safe(database: impl PgExecutor<'_>) -> Result<bool> {
    // `local` waits for the own disk as well. Only a second server is not waited for.
    sqlx::query_scalar(
        "SELECT current_setting('fsync')::boolean AND current_setting('full_page_writes')::boolean
 AND current_setting('synchronous_commit')<>'off'",
    )
    .fetch_one(database)
    .await
    .map_err(database_error)
}
