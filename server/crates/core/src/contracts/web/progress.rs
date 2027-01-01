//! What goes on now: jobs, computers, problems and how the server does.
use crate::base::reasons::{HealthPart, PaceReason, ProblemKind, WaitReason};
use crate::contracts::{
    Timestamp,
    orders::{ComputerSaid, LastOrder},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A job that a computer is collecting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunningJob {
    pub job_id: Uuid,
    pub profile_id: i64,
    pub username: String,
    pub computer: String,
    pub started_at: Timestamp,
    /// The posts that are done and how many there are, when the app said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts: Option<u32>,
    /// Photos that a computer sent, as the app counts them. One that was there already is none.
    pub photos_saved: u64,
    /// Photos that were on the NAS already. Absent from a server that counted them as saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photos_there: Option<u64>,
    /// Photos already found that are not finished. More can still be found.
    pub photos_left: u64,
    pub photos_without_person: u64,
    pub photos_failed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingJob {
    pub job_id: Uuid,
    pub profile_id: i64,
    pub username: String,
    pub reason: WaitReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    pub kind: ProblemKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    pub count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    /// Some of the files, below the folder of the photos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The words for it, for an app or a page from before this kind. Only an answer has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<ProblemSaid>,
}

/// As in `base/situations`. `{who}` is the profile and `{count}` the number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProblemSaid {
    /// Fits in a column.
    pub label: String,
    pub title: String,
    pub text: String,
    /// The owner is notified once it has lasted so many minutes. Absent: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_after: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthTone {
    Ok,
    Warn,
    Bad,
}

/// How one part of the server does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartHealth {
    pub part: HealthPart,
    pub tone: HealthTone,
    /// In words for the owner, which come from the server, so that every screen says the same.
    pub text: String,
    /// When it was found so last, such as the last backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
}

/// `GET /api/v1/health`. Only for a server that reaches its database. Without that the answer
/// is 503 `database_unavailable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ServerHealth {
    pub parts: Vec<PartHealth>,
    pub problems: Vec<Problem>,
}

/// Counts since midnight where the server is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TodayCounts {
    pub photos_saved: u64,
    pub photos_without_person: u64,
    pub photos_failed: u64,
    /// Those of which no post was left to a next collection.
    pub profiles_finished: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Computer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub name: String,
    /// It asked the server within the last two minutes.
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// The version of the app on it, as it told it last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Set while the shared pace of its Instagram login makes it wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ComputerWait>,
    /// What its app says of itself, also what the records do not know, as that it needs a login.
    /// Absent while the app is closed or from before this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<ComputerSaid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerWait {
    pub reason: PaceReason,
    /// Which limit it is, if it is one of these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<crate::contracts::pace::Limited>,
    /// Absent when only the owner ends the wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}

/// `GET /api/v1/computers`: what every connected computer does, for the app of one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputersNow {
    pub computers: Vec<ComputerNow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerNow {
    pub id: Uuid,
    pub name: String,
    /// It is the one that asks.
    pub own: bool,
    /// It asked the server within the last two minutes.
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// Set while the shared pace of its Instagram login makes it wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ComputerWait>,
    /// What it collects, or collected last and has not finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<ComputerWork>,
    /// What its app says of itself, also what the records do not know, as that it needs a login.
    /// Absent while the app is closed or from before this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<ComputerSaid>,
    /// What it was asked to do last, for some minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<LastOrder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerWork {
    pub username: String,
    /// The folder of its photos, which is the name the owner knows.
    pub folder: String,
    /// Why it does not go on just now. Absent while it is collected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<WaitReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// The posts that are done and how many there are, when the app said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts: Option<u32>,
}

/// `GET /web/v1/progress`. Holds no photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    pub running: Vec<RunningJob>,
    /// The first waiting jobs.
    pub waiting: Vec<WaitingJob>,
    pub waiting_total: u64,
    pub problems: Vec<Problem>,
    /// How each part of the server does.
    #[serde(default)]
    pub health: Vec<PartHealth>,
    pub today: TodayCounts,
    pub computers: Vec<Computer>,
}

/// `GET /api/v1/captions`. Photos of the whole library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionCounts {
    /// Photos on the NAS that still get a caption.
    pub waiting: u64,
    /// Written by a model since midnight where the server is.
    pub written_today: u64,
}
