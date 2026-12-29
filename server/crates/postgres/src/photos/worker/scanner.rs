//! Fingerprint-verified Scanner hints remain separate from live archive proof.
use super::queries;
use crate::database_error;
use async_trait::async_trait;
use muselens_core::{
    Error, Result,
    photos::media::{ArchiveCandidate, ArchiveCatalog, MediaWorkScope},
};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct ScannerCatalog {
    pool: PgPool,
}
impl ScannerCatalog {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub async fn verify_contract(&self, storage_location_key: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let mappings = sqlx::query(queries::SCANNER_ARCHIVE_MAPPING)
            .bind(storage_location_key)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if !mappings.is_empty() {
            return Err(Error::conflict(
                "External Scanner mappings are not permitted.",
            ));
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(())
    }
}
#[async_trait]
impl ArchiveCatalog for ScannerCatalog {
    async fn exact_file_candidates(&self, scope: &MediaWorkScope) -> Result<Vec<ArchiveCandidate>> {
        let identity = &scope.byte_identity;
        identity.validate()?;
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let rows = sqlx::query(queries::SCANNER_OWNED_CANDIDATES)
            .bind(&scope.storage_location_key)
            .bind(&scope.folder)
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(64_i64)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        let mut candidates = rows
            .into_iter()
            .map(|row| {
                row.try_get::<String, _>("filename")
                    .map(|filename| ArchiveCandidate {
                        filename,
                        source: "instagram_catalog".into(),
                    })
                    .map_err(database_error)
            })
            .collect::<Result<Vec<_>>>()?;
        let mapping = sqlx::query(queries::SCANNER_CANDIDATE_MAPPING)
            .bind(&scope.storage_location_key)
            .fetch_optional(transaction.as_mut())
            .await
            .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        if let Some(mapping) = mapping
            && mapping
                .try_get::<Option<Uuid>, _>("scanner_source_id")
                .map_err(database_error)?
                .is_some()
        {
            return Err(Error::conflict(
                "External Scanner mappings are not permitted.",
            ));
        }
        let mut names = std::collections::HashSet::new();
        candidates.retain(|candidate| names.insert(candidate.filename.clone()));
        Ok(candidates)
    }
}
