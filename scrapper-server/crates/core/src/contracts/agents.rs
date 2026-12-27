//! Strict agents contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate};
use crate::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentConnectionStatusResponseAgentStatus {
    #[serde(rename = "authenticated")]
    Authenticated,
}
impl AgentConnectionStatusResponseAgentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Authenticated => "authenticated",
        }
    }
}
impl Default for AgentConnectionStatusResponseAgentStatus {
    fn default() -> Self {
        Self::Authenticated
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentHeartbeatResponseAgentStatus {
    #[serde(rename = "online")]
    Online,
}
impl AgentHeartbeatResponseAgentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Online => "online",
        }
    }
}
impl Default for AgentHeartbeatResponseAgentStatus {
    fn default() -> Self {
        Self::Online
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnrollmentRequestOsName {
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "windows")]
    Windows,
}
impl EnrollmentRequestOsName {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConnectionStatusResponse {
    pub agent_id: Uuid,
    pub agent_status: AgentConnectionStatusResponseAgentStatus,
    pub protocol_version: i64,
    pub server_time: Timestamp,
}
impl Validate for AgentConnectionStatusResponse {
    const NAME: &'static str = "AgentConnectionStatusResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHeartbeatRequest {
    pub app_version: String,
    pub capabilities: serde_json::Value,
    pub protocol_version: i64,
}
impl Validate for AgentHeartbeatRequest {
    const NAME: &'static str = "AgentHeartbeatRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHeartbeatResponse {
    pub agent_status: AgentHeartbeatResponseAgentStatus,
    pub protocol_version: i64,
    pub server_time: Timestamp,
}
impl Validate for AgentHeartbeatResponse {
    const NAME: &'static str = "AgentHeartbeatResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentProfileChoice {
    pub id: i64,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}
impl Validate for AgentProfileChoice {
    const NAME: &'static str = "AgentProfileChoice";
}
fn default_agentprofilesquery_after_profile_id() -> i64 {
    0
}
fn default_agentprofilesquery_limit() -> i64 {
    100
}
fn default_agentprofilesquery_search() -> String {
    "".to_owned()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentProfilesQuery {
    #[serde(default = "default_agentprofilesquery_after_profile_id")]
    pub after_profile_id: i64,
    #[serde(default = "default_agentprofilesquery_limit")]
    pub limit: i64,
    #[serde(default = "default_agentprofilesquery_search")]
    pub search: String,
}
impl Validate for AgentProfilesQuery {
    const NAME: &'static str = "AgentProfilesQuery";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentProfilesResponse {
    pub agent_id: Uuid,
    #[serde(default)]
    pub next_after_profile_id: Option<i64>,
    pub profiles: Vec<AgentProfileChoice>,
}
impl Validate for AgentProfilesResponse {
    const NAME: &'static str = "AgentProfilesResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentRequest {
    pub app_version: String,
    pub capabilities: serde_json::Value,
    pub enrollment_code: String,
    pub name: String,
    pub os_name: EnrollmentRequestOsName,
    pub protocol_version: i64,
}
impl Validate for EnrollmentRequest {
    const NAME: &'static str = "EnrollmentRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentResponse {
    pub agent_id: Uuid,
    pub agent_token: String,
    pub protocol_version: i64,
}
impl Validate for EnrollmentResponse {
    const NAME: &'static str = "EnrollmentResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdempotencyReconcileRequest {
    pub operation: String,
    pub request_id: Uuid,
    pub request_sha256: String,
}
impl Validate for IdempotencyReconcileRequest {
    const NAME: &'static str = "IdempotencyReconcileRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdempotencyReconcileResponse {
    pub found: bool,
    pub operation: String,
    pub request_id: Uuid,
    pub request_sha256: String,
    #[serde(default)]
    pub response_body: Option<serde_json::Value>,
    #[serde(default)]
    pub response_status: Option<i64>,
}
impl Validate for IdempotencyReconcileResponse {
    const NAME: &'static str = "IdempotencyReconcileResponse";
}

impl std::str::FromStr for AgentConnectionStatusResponseAgentStatus {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "authenticated" => Ok(Self::Authenticated),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for AgentHeartbeatResponseAgentStatus {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "online" => Ok(Self::Online),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for EnrollmentRequestOsName {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "macos" => Ok(Self::Macos),
            "windows" => Ok(Self::Windows),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}
