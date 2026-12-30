//! Why something waits, failed or is skipped, by the names that the server and the screens say to
//! each other. The words for them are in [`crate::base::situations`].
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why unfinished work of a profile is not running now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// The photo archive cannot be used.
    ArchiveUnavailable,
    /// The profile is paused or archived.
    ProfileOff,
    /// Instagram asked to slow down.
    RateLimited,
    /// The computer has to sign in to Instagram.
    SignedOut,
    /// Instagram restricted the account or shows a check.
    Restricted,
    /// The job was paused.
    Paused,
    /// The server is still checking and saving photos.
    Saving,
    /// The computer that had the job stopped answering.
    ComputerNotAnswering,
    /// Another start is due at `until`.
    Scheduled,
    /// No computer has taken the job yet.
    WaitingForComputer,
}

/// When a skipped post, or a finished one with a missing photo, is opened again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NextTry {
    /// In one of the next collections of the profile, a limited number in each.
    NextRun,
    /// It failed often enough for this month.
    Later,
    /// Given up, or gone from the profile. The owner can ask for it.
    OnRequest,
    /// Its date is outside the dates that are collected now.
    OutsideDates,
    /// It was never proven to belong to the profile.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// A job of the last seven days ended without success.
    FailedJob,
    /// Photos of the last seven days could not be saved.
    FailedPhotos,
    /// The photo archive is switched off or cannot be verified.
    Archive,
    /// A certificate of the database connection ends at `at`, in `count` whole days, and at least 1.
    DatabaseCertificate,
    /// It ended at `at`.
    DatabaseCertificateEnded,
    /// The database is there, but its disk is full, so it takes no changes.
    DatabaseFull,
    /// The database is there and only lets itself be read.
    DatabaseReadOnly,
    /// Files whose name could not be changed. The photos are linked and safe.
    KeptNames,
    /// The last backup of the database was finished at `at`, and two after it were missed.
    BackupOverdue,
    /// A disk of the server has only `count` GB left.
    ServerDiskFull,
    /// The NAS with the photos has only `count` GB left.
    ArchiveFull,
    /// Photos wait to be saved since `at`, and none was saved in the last hour.
    WorkStuck,
    /// Many of the posts that were opened in the last day had to be skipped.
    SkippedPosts,
    /// Photos on the NAS that cannot be read any more, or have other bytes than were saved.
    DamagedPhotos,
    /// The check of the whole archive misses `count` files, and asks whether that is right.
    MissingFiles,
    /// The same as damaged photos, found by the check of the whole archive.
    DamagedFiles,
    /// Most of the photos of the last day are smaller than Instagram usually gives them.
    SmallPhotos,
    /// The archive answers, but each photo needs about `count` seconds to be stored.
    ArchiveSlow,
    /// The backups are made, but the newest one with a copy in the second place is old.
    BackupCopyOverdue,
    /// The check of the whole archive failed `count` times in a row, the last time at `at`.
    ArchiveCheckFailed,
    /// Profiles that a computer collects from by itself, and it did not come for days.
    ChosenLate,
    /// `count` records do not agree with each other.
    RecordsBroken,
    /// The database was told not to wait for its disk, so a power cut can cost records.
    DatabaseUnsafe,
    /// The newest backup could not be restored for a trial. `at` is when one last could.
    BackupUnproven,
    /// The archive names another server, which stores its photos there. This one stands still.
    ArchiveOfAnother,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthPart {
    /// The computer of the server and its disks.
    Server,
    Database,
    /// The NAS and the program that saves photos on it.
    Archive,
    Backup,
    /// The computers that write captions.
    Captions,
}

/// Why the shared pace makes a computer wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaceReason {
    /// Enough actions for now.
    Limit,
    /// A pause after a long stretch of work.
    Rest,
    /// Instagram asked to slow down.
    SlowDown,
    /// Instagram asked again after the last automatic resume. The owner decides.
    Stopped,
}
