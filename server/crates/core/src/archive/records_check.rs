//! What the check of the records needs from the database.
use crate::{Result, contracts::records_check::RecordsCheck};
use async_trait::async_trait;

#[async_trait]
pub trait RecordsReader: Send + Sync {
    /// Reads only.
    async fn check(&self) -> Result<RecordsCheck>;
}
