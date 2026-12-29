//! Immutable archive identities and explicitly managed Scanner source mappings.
mod statements;
use crate::base::audit::{AuditEvent, record};
use muselens_core::services::control::{ArchiveRecord, ArchiveRegistration, StorageLocation};
use muselens_core::{Error, Result, names::profiles::normalize_scanner_prefix};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct ArchiveRegistryRepository {
    pool: PgPool,
}
impl ArchiveRegistryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::Archives for ArchiveRegistryRepository {
    async fn diagnostics(&self) -> Result<muselens_core::services::control::StorageDiagnostics> {
        let row = sqlx::query(statements::DIAGNOSTICS)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(muselens_core::services::control::StorageDiagnostics {
            encrypted_connection: row.try_get("encrypted").map_err(crate::database_error)?,
            control_version: row.try_get("revision").map_err(crate::database_error)?,
            last_worker_contact: row.try_get("last_seen").map_err(crate::database_error)?,
        })
    }
    async fn list_server_archives(&self) -> Result<Vec<ArchiveRecord>> {
        let rows: Vec<Value> = sqlx::query_scalar(statements::LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored archive registration is invalid."))
            })
            .collect()
    }
    async fn storage_locations(&self) -> Result<Vec<StorageLocation>> {
        let rows: Vec<Value> = sqlx::query_scalar(statements::LOCATIONS)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored storage location is invalid."))
            })
            .collect()
    }
    async fn register_server_archive(
        &self,
        input: ArchiveRegistration<'_>,
        actor: &str,
    ) -> Result<()> {
        if input.archive_uuid.is_nil()
            || input.scanner_source_id.is_some_and(|id| id.is_nil())
            || input.scanner_source_id.is_some() != input.scanner_relative_prefix.is_some()
            || (input.clear_scanner_binding && input.scanner_source_id.is_some())
        {
            return Err(Error::invalid(
                "Archive and Scanner identities must be nonzero and paired consistently.",
            ));
        }
        let prefix = input
            .scanner_relative_prefix
            .map(normalize_scanner_prefix)
            .transpose()?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        if input.scanner_source_id.is_some()
            && sqlx::query_scalar::<_, bool>(statements::STANDALONE)
                .fetch_one(&mut *transaction)
                .await
                .map_err(crate::database_error)?
        {
            return Err(Error::invalid(
                "External Scanner bindings are unavailable in this database.",
            ));
        }
        let location: bool = sqlx::query_scalar(statements::LOCK)
            .bind(input.location_key)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if !location {
            return Err(Error::not_found("Storage location does not exist."));
        }
        let previous = sqlx::query(statements::CURRENT)
            .bind(input.location_key)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let mut source = input.scanner_source_id;
        let mut effective_prefix = prefix;
        if let Some(old) = &previous {
            if old.get::<Uuid, _>("archive_uuid") != input.archive_uuid {
                return Err(Error::conflict("Registered archive identity is immutable."));
            }
            if source.is_none() && !input.clear_scanner_binding {
                source = old.get("scanner_source_id");
                effective_prefix = old.get("scanner_relative_prefix");
            }
        }
        if previous.is_none() {
            sqlx::query(statements::REGISTER)
                .bind(input.location_key)
                .bind(input.archive_uuid)
                .bind(input.enabled)
                .bind(source)
                .bind(&effective_prefix)
                .bind(actor)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
        } else {
            sqlx::query(statements::UPDATE)
                .bind(input.enabled)
                .bind(source)
                .bind(&effective_prefix)
                .bind(actor)
                .bind(input.location_key)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
        }
        record(&mut transaction,AuditEvent{actor_type:"admin",actor_id:actor,action:"server_archive.register",target_type:"server_archive",target_id:Some(input.location_key),detail:json!({"archive_uuid":input.archive_uuid,"enabled":input.enabled,"scanner_source_id":source,"scanner_relative_prefix":effective_prefix})}).await?;
        transaction.commit().await.map_err(crate::database_error)
    }
}
