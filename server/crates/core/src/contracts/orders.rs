//! Wire types of what a connected computer says of itself, and of what it is asked to do from
//! elsewhere: by the owner at the server, or by another connected computer.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How the work of a computer stands. Its words say more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ComputerStands {
    Working,
    /// It goes on by itself.
    Resting,
    /// The owner paused it.
    Stopped,
    /// Only somebody at that computer can help it on, as with a login.
    NeedsYou,
    Idle,
}

/// The same as somebody at that computer can press. It never gets around a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ComputerOrder {
    Pause,
    Resume,
    /// Installs the new version that its app already has.
    Update,
}

/// What a computer has in hand, with the numbers that its own screen shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaidWork {
    pub username: String,
    /// The posts that are done and how many there are. Absent until the list was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts: Option<u32>,
}

/// What a computer said of itself in the last minute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerSaid {
    pub stands: ComputerStands,
    /// For the owner, as its own screen says it.
    pub words: String,
    /// What it can be asked to do just now.
    pub takes: Vec<ComputerOrder>,
    /// Absent while it has nothing in hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<SaidWork>,
}

/// `PUT /api/v1/computers/own/state`, a few times a minute and when something changed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SayState {
    pub stands: ComputerStands,
    pub words: String,
    #[serde(default)]
    pub takes: Vec<ComputerOrder>,
    /// Absent while it has nothing in hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<SaidWork>,
    /// What became of the order that an earlier answer brought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<OrderEnded>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderEnded {
    pub id: Uuid,
    pub done: bool,
    /// Why it was not done, for the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}
/// The answer. The same order comes again until the computer says what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StateHeard {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<GivenOrder>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GivenOrder {
    pub id: Uuid,
    pub order: ComputerOrder,
}

/// `POST /api/v1/computers/{id}/order` and `POST /web/v1/computers/{id}/order`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderComputer {
    pub request_id: Uuid,
    pub order: ComputerOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrderState {
    Waiting,
    Done,
    /// The computer did not do it and says why.
    Refused,
    /// It did not answer in time, and does not get the order any more.
    Unheard,
}
/// What a computer was asked to do last, for some minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LastOrder {
    pub order: ComputerOrder,
    pub state: OrderState,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}
