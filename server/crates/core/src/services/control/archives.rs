//! Where photos are kept.
use crate::Result;
pub use crate::contracts::operator::{ArchiveRecord, StorageDiagnostics, StorageLocation};
use async_trait::async_trait;
use uuid::Uuid;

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
