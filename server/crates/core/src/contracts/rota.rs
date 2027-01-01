//! The profiles that the server draws for each computer, five at a time. The rules are in
//! [`crate::collection::rota`].
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What became of a turn that neither a job nor a rest ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RotaBecame {
    /// The profile cannot be had: it is private, gone or replaced. Its turn is over.
    Unavailable,
    /// The run ended in a wait for lists only. The profile comes again behind the others of
    /// these five, and stays where it is when it is the only one left.
    Lists,
}

/// Why a turn is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RotaWhy {
    /// The long rest of the computer began.
    Rest,
    /// A job of the profile that this computer worked on in the turn ended.
    Job,
    /// The app said that the profile cannot be had.
    Unavailable,
    /// The run waited for lists only. The profile comes again behind the others.
    Lists,
    /// The profile is off or deleted, or another computer has it by now.
    Away,
}
impl RotaWhy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Job => "job",
            Self::Unavailable => "unavailable",
            Self::Lists => "lists",
            Self::Away => "away",
        }
    }
}

/// Of which turn the app tells something. A later app may say more, which this server passes over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaAfter {
    /// `RotaTurn.number` as the server told it. Another turn than the present one changes
    /// nothing, so the same question twice gets the same answer.
    pub turn: u64,
    pub became: RotaBecame,
}

/// `POST /api/v1/rota/next`: what this computer collects from now. That a job ended or the long
/// rest began the server knows by itself, so an app says only what the server cannot know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaAsk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<RotaAfter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaProfile {
    pub id: i64,
    pub username: String,
    /// Its turn in these five is over.
    pub had: bool,
}

/// The profile that a computer is at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaTurn {
    /// Counted over all computers and never given twice. The same number: the same turn goes on.
    pub number: u64,
    pub profile: i64,
    pub username: String,
    pub since: Timestamp,
}

/// Work of this computer on the profile of the turn that is begun and not over. The app goes on
/// with it and does not begin anew.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaOpen {
    pub campaign: Uuid,
    pub job: Uuid,
}

/// The answer to `POST /api/v1/rota/next`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaNext {
    /// Off: the server draws nothing, and the app collects as before.
    pub on: bool,
    /// The clock of the server.
    pub now: Timestamp,
    /// Nothing while it is on: no profile is free for this computer now. It asks again later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<RotaTurn>,
    /// The profiles of this computer, in the order of their turns.
    #[serde(default)]
    pub five: Vec<RotaProfile>,
    /// Why the turn before this one ended. The same with every answer until the next one ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<RotaWhy>,
    /// Without a turn: when to ask again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_at: Option<Timestamp>,
    /// While this computer is in its long rest: its end, as the pace tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rests_until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<RotaOpen>,
}

/// What one computer has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaComputer {
    pub computer: Uuid,
    pub name: String,
    /// When it asked for its next profile last.
    pub asked: Timestamp,
    /// It did not ask for three days, so others may be given its profiles.
    pub silent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<RotaTurn>,
    pub five: Vec<RotaProfile>,
    /// The names of the five before these, which the next five leave out.
    #[serde(default)]
    pub last: Vec<String>,
}

/// `GET /web/v1/rota`, and the answer to its change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RotaState {
    pub on: bool,
    /// When it was turned on or off last, if ever.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    pub now: Timestamp,
    /// So many profiles one computer gets at a time.
    pub most: usize,
    /// So many registered profiles are on.
    pub profiles: usize,
    pub computers: Vec<RotaComputer>,
    /// What was stored cannot be read, so nothing is drawn. Turning it on or off begins anew.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RotaChange {
    pub on: bool,
}

/// `POST /web/v1/rota`, as the administrator asks it. The same once more changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeRota {
    pub request_id: Uuid,
    pub change: RotaChange,
}
