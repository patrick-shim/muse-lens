//! Exact admission for the immutable PostgreSQL JSONB evidence byte contract.
use crate::database_error;
use muselens_core::{Error, Result};
use serde_json::Value;
use sqlx::PgConnection;

/// PostgreSQL JSONB text adds separators and may expand numeric literals, so
/// compact wire JSON is insufficient to establish the stored 64 KiB bound.
pub(crate) async fn validate_size(connection: &mut PgConnection, value: &Value) -> Result<()> {
    let bytes: i32 = sqlx::query_scalar("SELECT octet_length($1::jsonb::text)")
        .bind(value)
        .fetch_one(connection)
        .await
        .map_err(|error| match &error {
            sqlx::Error::Database(database)
                if database
                    .code()
                    .as_deref()
                    .is_some_and(|code| matches!(code, "22P05" | "22003" | "22P02")) =>
            {
                Error::invalid("Structured evidence cannot be represented by the database.")
            }
            _ => database_error(error),
        })?;
    if bytes > 65_536 {
        return Err(Error::invalid(
            "Structured evidence exceeds the database storage bound.",
        ));
    }
    Ok(())
}
