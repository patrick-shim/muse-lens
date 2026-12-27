pub mod admin_sessions;
pub mod administration;
pub mod agents;
pub mod analysis_receipts;
pub mod archive_checks;
pub mod archives;
pub(crate) mod asset_declaration;
pub(crate) mod asset_history;
pub(crate) mod audit;
pub mod caption_claims;
pub mod carousel_kind_correction;
mod carousel_reopen_bound;
pub mod certificate;
pub mod compact_captions;
pub mod compact_connections;
mod compact_identity;
pub mod compact_inventory;
pub mod compact_moves;
pub mod compact_photos;
pub mod compact_setup;
pub mod configurations;
pub mod connection;
mod covered_posts;
mod directory_sql;
pub mod discovery;
pub(crate) mod idempotency;
pub mod jobs;
mod json_evidence;
pub(crate) mod leases;
pub mod pace;
mod photo_catalog;
mod post_seal;
pub mod posts;
mod processing_upgrade;
pub mod profiles;
pub mod readiness;
pub mod reopened_posts;
mod run_order;
pub mod schema;
pub mod uploads;
pub mod web_library;
pub mod web_profiles;
pub mod web_progress;
pub mod worker;

use muselens_core::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DatabaseFailure {
    Transient,
    Invariant,
}

fn sqlstate_failure(code: &str) -> DatabaseFailure {
    if code.starts_with("08")
        || code.starts_with("40")
        || code.starts_with("53")
        || code.starts_with("58")
        || matches!(
            code,
            "55006" | "55P03" | "57014" | "57P01" | "57P02" | "57P03"
        )
    {
        DatabaseFailure::Transient
    } else {
        DatabaseFailure::Invariant
    }
}

fn failure_class(error: &sqlx::Error) -> DatabaseFailure {
    match error {
        sqlx::Error::Database(database) => database
            .code()
            .as_deref()
            .map(sqlstate_failure)
            .unwrap_or(DatabaseFailure::Invariant),
        sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) | sqlx::Error::BeginFailed => {
            DatabaseFailure::Transient
        }
        _ => DatabaseFailure::Invariant,
    }
}

/// Translate database failures without publishing server details or SQL parameters.
pub(crate) fn database_error(error: sqlx::Error) -> Error {
    match error {
        sqlx::Error::RowNotFound => Error::not_found("The requested record does not exist."),
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            Error::conflict("A record with this identity already exists.")
        }
        sqlx::Error::Database(database) if database.is_foreign_key_violation() => {
            Error::conflict("The referenced record is unavailable.")
        }
        error => {
            let failure = failure_class(&error);
            let (category, sqlstate) = match &error {
                sqlx::Error::Database(database) => (
                    "database",
                    database
                        .code()
                        .map(|code| code.into_owned())
                        .unwrap_or_else(|| "unknown".to_owned()),
                ),
                sqlx::Error::PoolTimedOut => ("pool_timeout", "none".to_owned()),
                sqlx::Error::PoolClosed => ("pool_closed", "none".to_owned()),
                sqlx::Error::Io(_) => ("transport", "none".to_owned()),
                sqlx::Error::Tls(_) => ("tls", "none".to_owned()),
                _ => ("other", "none".to_owned()),
            };
            tracing::warn!(
                stage = "database",
                category,
                sqlstate,
                disposition = match failure {
                    DatabaseFailure::Transient => "retryable",
                    DatabaseFailure::Invariant => "fail_closed",
                },
                "Database operation could not be completed"
            );
            match failure {
                DatabaseFailure::Transient => {
                    Error::unavailable("The database operation could not be completed.")
                }
                DatabaseFailure::Invariant => Error::new(
                    muselens_core::ErrorKind::Internal,
                    "database_invariant",
                    "The database operation violated an application invariant.",
                ),
            }
        }
    }
}

/// As [`database_error`]. A rule of the library that refuses a change is no defect of the
/// program: something else changed the row first.
pub(crate) fn rule_error(error: sqlx::Error) -> Error {
    match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("55000") => {
            Error::conflict("The photo or its file changed meanwhile.")
        }
        _ => database_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::{DatabaseFailure, failure_class, sqlstate_failure};

    #[test]
    fn only_bounded_recoverable_sqlstates_are_retryable() {
        for code in [
            "08006", "40001", "40P01", "53300", "58030", "55006", "55P03", "57014", "57P01",
            "57P02", "57P03",
        ] {
            assert_eq!(sqlstate_failure(code), DatabaseFailure::Transient, "{code}");
        }
        for code in [
            "22001", "23502", "23514", "25006", "28000", "42601", "42P01", "XX000",
        ] {
            assert_eq!(sqlstate_failure(code), DatabaseFailure::Invariant, "{code}");
        }
    }

    #[test]
    fn pool_and_transport_failures_retry_but_local_contract_faults_do_not() {
        assert_eq!(
            failure_class(&sqlx::Error::PoolTimedOut),
            DatabaseFailure::Transient
        );
        assert_eq!(
            failure_class(&sqlx::Error::PoolClosed),
            DatabaseFailure::Invariant
        );
        assert_eq!(
            failure_class(&sqlx::Error::InvalidArgument("bad bind".into())),
            DatabaseFailure::Invariant
        );
        assert_eq!(
            failure_class(&sqlx::Error::ColumnNotFound("missing".into())),
            DatabaseFailure::Invariant
        );
    }
}
