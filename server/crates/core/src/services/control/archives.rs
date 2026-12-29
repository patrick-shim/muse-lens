//! Where photos are kept.
use crate::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveRecord {
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    pub scanner_source_id: Option<Uuid>,
    pub scanner_relative_prefix: Option<String>,
    pub verification_status: String,
    #[serde(default)]
    pub last_verified_at: Option<DateTime<Utc>>,
    pub updated_by: String,
    pub updated_at: DateTime<Utc>,
    pub location_name: Option<String>,
    pub location_kind: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageDiagnostics {
    pub encrypted_connection: bool,
    pub control_version: i32,
    pub last_worker_contact: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageLocation {
    pub location_key: String,
    pub display_name: String,
    pub location_kind: String,
}
pub struct ArchiveRegistration<'a> {
    pub location_key: &'a str,
    pub archive_uuid: Uuid,
    pub enabled: bool,
    pub scanner_source_id: Option<Uuid>,
    pub scanner_relative_prefix: Option<&'a str>,
    pub clear_scanner_binding: bool,
}
#[async_trait]
pub trait Archives: Send + Sync {
    async fn diagnostics(&self) -> Result<StorageDiagnostics>;
    async fn list_server_archives(&self) -> Result<Vec<ArchiveRecord>>;
    async fn storage_locations(&self) -> Result<Vec<StorageLocation>>;
    async fn register_server_archive(
        &self,
        input: ArchiveRegistration<'_>,
        actor: &str,
    ) -> Result<()>;
}
