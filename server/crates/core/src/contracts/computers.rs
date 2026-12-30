//! Wire types of connecting a computer. An app asks under `/api/v1/connections`. The owner
//! answers under `/web/v1/computers`, open at home only.
use super::{
    Timestamp, Validate,
    orders::{ComputerSaid, LastOrder},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What a computer says about itself. Nothing of it is proven.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionAsk {
    /// Chosen by the app. The same one with the same key is the same request.
    pub request_id: Uuid,
    /// The key itself never leaves the computer before the owner accepts.
    pub key_sha256: String,
    pub name: String,
    pub os_name: String,
    pub app_version: String,
    pub protocol_version: i64,
    pub capabilities: serde_json::Value,
    /// With a server that made an offer. See `computers/numbers.rs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<NumberSaid>,
}
impl Validate for ConnectionAsk {
    const NAME: &'static str = "ConnectionAsk";
}

/// The number that a computer picked after it saw the offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberSaid {
    pub offer: Uuid,
    /// 32 random bytes in hexadecimal digits, as every number and hash here.
    pub number: String,
}
/// Before a computer asks: the server picked a number, and shows its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NumberOffer {
    pub offer: Uuid,
    pub sealed: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NumberOffers {
    /// None after too many requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<NumberOffer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Waiting,
    Accepted,
    Declined,
    /// Nobody answered in time, or the server does not know the request.
    Expired,
    /// As many as may wait at once wait already.
    Full,
    /// The request or its key belongs to something else, or the access ended.
    Refused,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionReply {
    pub state: ConnectionState,
    /// Which computer it is now, once it is accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<Uuid>,
    /// The number of the offer, for a computer that said its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
}
impl Validate for ConnectionReply {
    const NAME: &'static str = "ConnectionReply";
}

/// A connected computer asks which key for encryption is that of its server. It says nothing that
/// others must not hear.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerKeyAsk {
    pub agent_id: Uuid,
    /// 32 random bytes in hexadecimal digits.
    pub nonce: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ServerKeyReply {
    /// One for each key that the computer has here, see `computers/server_identity.rs`.
    pub answers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectedComputer {
    pub id: Uuid,
    pub name: String,
    pub os_name: String,
    pub app_version: String,
    /// False after the owner disconnected it.
    pub connected: bool,
    /// So many sets of profiles that it collects from by itself. They stay when it is
    /// disconnected, until the owner says what becomes of them.
    #[serde(default)]
    pub sets: usize,
    pub since: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// What its app says of itself, also what the records do not know, as that it needs a login.
    /// Absent while the app is closed or from before this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<ComputerSaid>,
    /// What it was asked to do last, for some minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<LastOrder>,
}
/// A computer that asks to be connected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingComputer {
    pub request: Uuid,
    /// The number that its screen shows too.
    pub digits: String,
    pub name: String,
    pub os_name: String,
    pub app_version: String,
    pub asked_at: Timestamp,
    pub until: Timestamp,
    /// The computer that was connected before and is this one, or may be by its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<KnownComputer>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnownComputer {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// It is the same machine, and goes on as this computer once it is accepted. Otherwise only
    /// the name is the same, and the owner is asked.
    #[serde(default)]
    pub same_machine: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Computers {
    /// The address that a new computer needs.
    pub address: String,
    pub waiting: Vec<WaitingComputer>,
    pub computers: Vec<ConnectedComputer>,
    /// The app for a new computer, from `/web/v1/computers/installers/{file}`. Empty while
    /// this server has none.
    #[serde(default)]
    pub installers: Vec<Installer>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Installer {
    /// As `os_name` of a computer.
    pub os_name: String,
    pub version: String,
    pub file: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptComputer {
    pub request_id: Uuid,
    /// The known computer that it is. Without it a new one is added, unless it is the machine of
    /// one that was connected before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same: Option<Uuid>,
}
/// Disconnects a computer and says what becomes of its sets. Without that they stay. For one that
/// is disconnected already it only does the latter.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisconnectComputer {
    pub request_id: Uuid,
    /// All of them go on at this connected computer. When it has no room for all, the code is
    /// `sets_full` and nothing changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets_to: Option<Uuid>,
    /// They end, and any computer can choose their profiles.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sets_end: bool,
}
/// Gives a computer another name.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NameComputer {
    pub request_id: Uuid,
    pub name: String,
}
/// A connected computer names itself. The answer has the name as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnName {
    pub name: String,
}
/// A connected computer disconnects itself. Its sets stay until the owner says what becomes of
/// them. To come back it asks again, and is the same computer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeaveServer {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ServerLeft {
    pub disconnected: bool,
}
/// Declines a request.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComputerAction {
    pub request_id: Uuid,
}
