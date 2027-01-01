//! The profiles that a computer collects from by itself, again and again. The rules are in
//! [`crate::collection::chosen`].
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How often the turn of a set comes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Week,
    #[default]
    TwoWeeks,
    Month,
}

/// `GET /api/v1/chosen`, and the answer to every change of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Chosen {
    /// So many can one set have.
    pub most: usize,
    /// So many sets can one computer have, each with a rhythm of its own. An earlier server knows
    /// one only, tells neither this nor `mine`, and refuses `ChosenChange.set` and
    /// `ChosenNow.begin`.
    #[serde(default = "one")]
    pub sets: usize,
    /// `ChosenChange.computer` and `ChosenChange.was` are known here. An earlier server refuses them.
    #[serde(default)]
    pub anywhere: bool,
    /// The clock of the server, which counts for all of these times.
    pub now: Timestamp,
    /// The first set of the computer that asks, for apps that know only one. Without it that
    /// computer has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<ChosenOfComputer>,
    /// All sets of the computer that asks, by their numbers.
    #[serde(default)]
    pub mine: Vec<ChosenOfComputer>,
    /// The sets of all other computers. One with several is here as often.
    pub others: Vec<ChosenOfComputer>,
    /// What the other computers collect from now because their owner picked it there. Those that
    /// are done are not in it. An earlier server does not tell it.
    #[serde(default)]
    pub picked: Vec<ChosenPicked>,
    /// Those of a change that are in another set, or that another computer collects from now. They
    /// stay there, and the others of the change count. With `ChosenNow.begin` nothing counts then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<ChosenElsewhere>,
    /// The server draws the profiles for the computers now, so an app asks it for its next
    /// one. The sets stay as they are and none begins meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawn: bool,
}

fn one() -> usize {
    1
}
fn first() -> u8 {
    1
}

/// One set of one computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenOfComputer {
    /// Which of its sets, from 1 on. It keeps the number until it is empty.
    #[serde(default = "first")]
    pub set: u8,
    pub computer: Uuid,
    pub name: String,
    /// One that was removed. Its profiles are free for any other.
    pub removed: bool,
    /// When that computer was heard of last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// Nothing was heard of it for three days. It may be gone for good, and its sets stay until
    /// the owner says what becomes of them.
    #[serde(default)]
    pub silent: bool,
    /// Its app does not run now, or it was removed, so `POST /api/v1/chosen/left` can take over
    /// or end this set.
    #[serde(default)]
    pub away: bool,
    pub every: Every,
    /// In the order in which they are collected from.
    pub profiles: Vec<ChosenProfile>,
    /// When their turn comes, or came if it is not over yet.
    pub due_at: Timestamp,
    /// It came, and these are not all done.
    pub due: bool,
    /// Nothing was done for three days since then, though the server was there. A collection from
    /// all profiles takes them now.
    pub late: bool,
    /// When the last of them was done the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenProfile {
    pub id: i64,
    pub username: String,
    /// It has to be collected from in this turn: the turn came, and it is neither done nor passed.
    pub left: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenPicked {
    pub computer: Uuid,
    pub name: String,
    /// The names of the profiles, in their order.
    pub profiles: Vec<String>,
    /// That computer said nothing for hours, so others may pick them all the same.
    #[serde(default)]
    pub silent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenElsewhere {
    pub id: i64,
    pub username: String,
    /// The name of the computer that has it.
    pub computer: String,
    /// It is the computer that asks.
    #[serde(default)]
    pub own: bool,
    /// In this one of its sets. Without it that computer collects from it now because its owner
    /// picked it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<u8>,
    /// The server drew it for that computer, which collects from it by turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawn: bool,
}

/// A set as its owner saw it before changing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenBefore {
    /// In their order. None of them: there was no such set.
    pub profiles: Vec<i64>,
    pub every: Every,
}

/// `PUT /api/v1/chosen`: all of one set of a computer from now on. Its other sets stay as they
/// are. The same one twice changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenChange {
    /// In their order. With none of them the set is gone.
    pub profiles: Vec<i64>,
    /// Which set, from 1 to `Chosen.sets`. One that is not there yet begins with this. Left out:
    /// the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<u8>,
    pub every: Every,
    /// Those of them that move here from another set, of this or another computer, or that
    /// another computer collects from now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take: Vec<i64>,
    /// Whose set it is. Left out: of the computer that asks. Another one, whether its app runs or
    /// not, can only have a set changed that is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<Uuid>,
    /// Refused with the code `set_changed` when the set is another one by now, so that a change
    /// never covers one that was made elsewhere meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<ChosenBefore>,
}

/// `POST /api/v1/chosen/left`: what becomes of a set of another computer that is `away`. The same
/// once more changes nothing. An earlier server does not know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenLeft {
    pub computer: Uuid,
    pub set: u8,
    /// It goes on here under the lowest number that is free, with its rhythm and what is left of
    /// its turn. Refused with the code `sets_full` when there is none. Otherwise the set ends.
    pub take: bool,
}

/// `POST /api/v1/chosen/passed`: this profile cannot be collected from now, for example because it
/// is private, and the app went on with the next one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenPassed {
    pub profile: i64,
    /// The turn that is meant. It counts only as long as that one is not over.
    pub due_at: Timestamp,
}

/// `PUT /api/v1/chosen/now`: all that this computer still has to collect from because its owner
/// picked it, with or without a rhythm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenNow {
    pub profiles: Vec<i64>,
    /// The owner picks them just now. If another computer has one of them in a set or collects
    /// from it, nothing is changed and `Chosen.elsewhere` tells which. Those of a set of this
    /// computer can always be picked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub begin: bool,
}
