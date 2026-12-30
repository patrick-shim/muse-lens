//! What the administrator signs in to, changes and looks at.
use super::RecentJob;
use crate::Result;
use crate::setup::configuration::ValidatedConfiguration;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminSession {
    pub username: String,
    pub expires_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigurationRevision {
    pub id: i64,
    pub revision_no: i64,
    pub schema_version: i32,
    pub document: Value,
    pub document_sha256: String,
    pub created_by: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub active: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dashboard {
    pub enabled_profiles: i64,
    pub enabled_agents: i64,
    pub online_agents: i64,
    pub active_jobs: i64,
    pub expired_leases: i64,
    pub recent_jobs: Vec<RecentJob>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: String,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait AdminSessions: Send + Sync {
    async fn create_admin_session(
        &self,
        username: &str,
        token: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()>;
    async fn admin_session(&self, token: &str) -> Result<Option<AdminSession>>;
    async fn revoke_admin_session(&self, token: &str) -> Result<()>;
    /// Another password holds. Only a record of it: the sessions of the one before open nothing.
    async fn admin_password_changed(&self, username: &str) -> Result<()>;
}
#[async_trait]
pub trait Configurations: Send + Sync {
    async fn list_config_revisions(&self) -> Result<Vec<ConfigurationRevision>>;
    async fn create_config_revision(
        &self,
        document: &ValidatedConfiguration,
        actor: &str,
        note: Option<&str>,
    ) -> Result<ConfigurationRevision>;
    async fn activate_config(&self, revision_id: i64, actor: &str) -> Result<()>;
}
#[async_trait]
pub trait Administration: Send + Sync {
    async fn dashboard(&self) -> Result<Dashboard>;
    async fn recent_audit(&self, limit: i64) -> Result<Vec<AuditRecord>>;
}

/// Readiness proves the pinned current schema using a read-only transaction.
#[async_trait]
pub trait Readiness: Send + Sync {
    async fn ready(&self) -> Result<()>;
}
