//! The computers that collect: who they are, how fast they may go and what the log calls them.
use super::MutationReply;
use crate::Result;
use crate::collection::chosen::Leaves;
use crate::contracts::agents::{
    AgentHeartbeatRequest, AgentHeartbeatResponse, EnrollmentRequest, EnrollmentResponse,
    IdempotencyReconcileRequest, IdempotencyReconcileResponse,
};
use crate::contracts::pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum AuthenticationMode {
    ReadOnly,
    RecordUse,
}
#[derive(Clone)]
pub struct AuthenticatedAgent {
    pub id: Uuid,
    pub name: String,
    pub os_name: String,
    pub protocol_version: i64,
    pub capabilities: Value,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct AgentRecord {
    pub id: Uuid,
    pub name: String,
    pub os_name: String,
    pub app_version: String,
    pub protocol_version: i64,
    pub capabilities: Value,
    pub enabled: bool,
    pub enrolled_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub disabled_at: Option<DateTime<Utc>>,
}
#[async_trait]
pub trait AgentAdministration: Send + Sync {
    async fn list_agents(&self) -> Result<Vec<AgentRecord>>;
    async fn create_enrollment_code(
        &self,
        actor: &str,
        label: Option<&str>,
        lifetime_minutes: i64,
    ) -> Result<String>;
    /// All or nothing: with sets that cannot go where they should it stays connected.
    /// `actor` is the owner, or the number of the computer that leaves by itself.
    async fn revoke_agent(&self, agent_id: Uuid, sets: Leaves, actor: &str) -> Result<()>;
    /// Returns the name as it is kept. No two computers have the same.
    async fn name_agent(&self, agent_id: Uuid, name: &str, actor: &str) -> Result<String>;
}
#[async_trait]
pub trait Agents: Send + Sync {
    async fn enroll_agent(
        &self,
        request: &EnrollmentRequest,
        request_id: Uuid,
    ) -> Result<EnrollmentResponse>;
    async fn authenticate_agent(
        &self,
        agent_id: Uuid,
        token: &str,
        mode: AuthenticationMode,
    ) -> Result<AuthenticatedAgent>;
    /// Which version this computer runs now, when it is not the known one.
    async fn agent_runs(&self, agent_id: Uuid, version: &str) -> Result<()>;
    async fn heartbeat_agent(
        &self,
        agent_id: Uuid,
        request: &AgentHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>>;
    async fn reconcile_idempotency(
        &self,
        agent_id: Uuid,
        request: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse>;
}
/// The shared pace of the Instagram logins. The rules are in [`crate::collection::pace`].
#[async_trait]
pub trait Pace: Send + Sync {
    async fn ask(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceAskRequest,
    ) -> Result<PaceAnswer>;
    async fn slow_down(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceSlowDownRequest,
    ) -> Result<PaceAnswer>;
    async fn go_on(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceGoOnRequest,
    ) -> Result<PaceAnswer>;
}
/// The numbers that stand in the log for what the apps call by name.
#[derive(Debug, Clone, Default)]
pub struct LogNames {
    pub profiles: Vec<LogProfile>,
    /// By the name of the profile and the code of the post.
    pub posts: HashMap<(String, String), i64>,
    /// The last job of a photo. The caption program knows its photo and not the job.
    pub jobs: HashMap<i64, Uuid>,
}
#[derive(Debug, Clone)]
pub struct LogProfile {
    pub id: i64,
    pub username: String,
    pub folder: Option<String>,
}
#[async_trait]
pub trait LogNaming: Send + Sync {
    /// Every profile, and those of these posts and of the jobs of these photos that are known.
    async fn log_names(&self, posts: &[(String, String)], photos: &[i64]) -> Result<LogNames>;
}
