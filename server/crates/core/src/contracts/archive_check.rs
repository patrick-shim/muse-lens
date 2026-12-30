//! Wire types of the check of the whole archive under `/web/v1/archive-check`, open at home
//! only. The check makes the database agree with the NAS and never changes a file there.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Lists all files and reads those that changed.
    Quick,
    /// Also reads every file again, in portions.
    Full,
    /// Like a quick one, but writes nothing.
    Preview,
}

/// When the check runs by itself, in the time zone of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckSchedule {
    pub on: bool,
    /// A quick one each so many hours, counted from the full one, which is also a quick one.
    pub every_hours: u8,
    /// The full one, in minutes since midnight.
    pub full_at: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckStep {
    /// It was asked for and has not begun.
    #[default]
    Waiting,
    Listing,
    /// Files that are new or changed.
    Reading,
    /// The database follows.
    Writing,
    /// A full one reads the files that did not change.
    Rereading,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunningCheck {
    pub kind: CheckKind,
    pub step: CheckStep,
    /// Files of this step. Both are 0 while the number is not known.
    pub done: u64,
    pub of: u64,
    pub since: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeKind {
    Added,
    Moved,
    Edited,
    /// It is not there any more, after two listings.
    Missing,
    /// It was not found for the first time.
    Unseen,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileChange {
    pub kind: FileChangeKind,
    pub path: String,
    /// Where a moved file was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FileProblemKind {
    /// Its size and time are those of the photo, but its bytes are not.
    Damaged,
    /// It cannot be read, or is no picture.
    Unusable,
    /// Another file has the same name for macOS and Windows.
    NameCollision,
    /// A missing photo still has this name.
    NameInUse,
    FolderNotReadable,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileProblem {
    pub kind: FileProblemKind,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RenamedFolder {
    pub from: String,
    pub to: String,
}

/// What a check found and did. For a preview, what it would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckReport {
    pub files: u64,
    pub added: u64,
    pub moved: u64,
    pub edited: u64,
    pub missing: u64,
    pub unseen: u64,
    /// Files that the next check looks at again.
    pub later: u64,
    /// Some of the changes. The numbers above count all.
    pub changes: Vec<FileChange>,
    pub problems: Vec<FileProblem>,
    /// Of the whole list.
    pub problem_count: u64,
    pub renamed_folders: Vec<RenamedFolder>,
    /// Whether the files and the records add up. None: not everything was counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agrees: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EndedCheck {
    pub kind: CheckKind,
    /// The owner asked for it, and not the schedule.
    pub asked: bool,
    pub began_at: Timestamp,
    pub ended_at: Timestamp,
    /// Why it did not work. Nothing was marked as missing then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<CheckReport>,
}

/// The reading of every file, which can take several nights.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FullCheck {
    /// The last time that it came to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// Where the one that is not at its end stands. Both are 0 when there is none.
    pub done: u64,
    pub of: u64,
}

/// Many photos, or all of a profile's folder, are not there any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckQuestion {
    /// Names what is asked about. The answer has to repeat it.
    pub until: Timestamp,
    pub files: u64,
    /// Folders of profiles without any earlier photo.
    pub folders: Vec<String>,
    /// Some of the files.
    pub paths: Vec<String>,
    /// The owner said No. It may still become a Yes.
    pub declined: bool,
}

/// `GET /web/v1/archive-check`, and the answer to every change below it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveCheck {
    /// Of the times in the schedule.
    pub zone: String,
    pub schedule: CheckSchedule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_quick: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_full: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<RunningCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<EndedCheck>,
    /// The last preview, when nothing was checked after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<EndedCheck>,
    pub full: FullCheck,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<CheckQuestion>,
}

/// `POST /web/v1/archive-check/run`. One that waits already is not asked for again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCheck {
    pub request_id: Uuid,
    pub kind: CheckKind,
}
/// `POST /web/v1/archive-check/answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnswerCheck {
    pub request_id: Uuid,
    /// The question that the owner saw.
    pub until: Timestamp,
    /// True: the files were removed on purpose.
    pub yes: bool,
}
/// `POST /web/v1/archive-check/schedule`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeCheckSchedule {
    pub request_id: Uuid,
    pub schedule: CheckSchedule,
}
