//! Wire types of the screens under `/web/v1`. TypeScript and JSON schemas are generated
//! from them by `muselens-contract-gen`, which lists each type in its `web_v1` module.
//!
//! The output follows serde attributes, but not custom functions. So, in this file and in
//! every other file of this crate that derives `JsonSchema`:
//! - No `deserialize_with`, `serialize_with` or `with`, and no `schemars(required)`.
//! - An optional field of a type that is both sent and received gets
//!   `serde(default, skip_serializing_if = "Option::is_none")`.
//! - A list page is a type of its own, such as `ProfilePage`, not a generic one.
use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use uuid::Uuid;

use super::Timestamp;
use crate::pace::{Speed, Used};

impl JsonSchema for Timestamp {
    fn inline_schema() -> bool {
        true
    }
    fn schema_name() -> Cow<'static, str> {
        "Timestamp".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": "date-time"})
    }
}

/// The body of every refused or failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorBody {
    /// Stable name of the reason. A screen chooses its words by this.
    pub code: String,
    /// What happened, never shown as the only message when the code is known.
    pub message: String,
    /// Whether another attempt can help.
    pub retryable: bool,
}

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Profile,
    Progress,
}

/// One server-sent event of `GET /web/v1/events`. It carries no content: the page loads
/// what changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub kind: EventKind,
    pub id: String,
}

/// The signed-in administrator. A change sends `csrf_token` as the `X-CSRF-Token` header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Session {
    pub username: String,
    pub csrf_token: String,
}

/// Whether a profile takes part in collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileState {
    On,
    Paused,
    Archived,
}

/// Which profiles a run of all profiles collects first. Equal ones follow the usual order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ProfilePriority {
    Normal,
    High,
    Highest,
}

impl ProfilePriority {
    /// From the stored weight. Every weight above the known ones counts as the highest.
    pub fn from_weight(weight: i64) -> Self {
        match weight {
            ..=1 => Self::Normal,
            2 => Self::High,
            _ => Self::Highest,
        }
    }
    pub fn weight(self) -> i64 {
        match self {
            Self::Normal => 1,
            Self::High => 2,
            Self::Highest => 3,
        }
    }
}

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

/// The unfinished work of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileWork {
    /// Absent while a computer is collecting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<WaitReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// The computer that has, or last had, the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub id: i64,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub state: ProfileState,
    pub priority: ProfilePriority,
    /// Send this back with a change.
    pub version: i64,
    /// When the last collection of this profile completed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<Timestamp>,
    /// Photos that posts of this profile show.
    pub photos: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<ProfileWork>,
}

/// `GET /web/v1/profiles?q=&state=&cursor=`. Without `state`: on and paused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfilePage {
    pub profiles: Vec<Profile>,
    /// Profiles that match `q` and `state`, over all pages.
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// `POST /web/v1/profiles`. The new profile is on and takes effect with the next
/// collection that an app starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileCreate {
    pub request_id: Uuid,
    pub username: String,
    pub folder: String,
}

/// `PUT /web/v1/profiles/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileUpdate {
    pub request_id: Uuid,
    pub version: i64,
    pub username: String,
    pub folder: String,
}

/// `POST /web/v1/profiles/{id}/pause`, `/resume`, `/archive` and `/restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileAction {
    pub request_id: Uuid,
    pub version: i64,
}

/// `POST /web/v1/profiles/{id}/priority`. It counts from the next run of all profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfilePriorityChange {
    pub request_id: Uuid,
    pub version: i64,
    pub priority: ProfilePriority,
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

/// A post without all of its photos on the NAS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedPost {
    /// The code in the address of the post.
    pub post: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<Timestamp>,
    /// Why the last try failed, such as `download_failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Saved photos of a finished post that are not on the NAS any more. 0: a skipped post.
    pub missing_photos: u64,
    /// Tries in vain since the loss, or since the owner asked last.
    pub tries: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_try: Option<Timestamp>,
    pub next: NextTry,
}

/// `GET /web/v1/profiles/{id}/skipped?cursor=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedPage {
    pub posts: Vec<SkippedPost>,
    /// Over all pages.
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// `POST /web/v1/profiles/{id}/skipped/retry`. The next collections of the profile open these
/// posts within the same limits as all others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkippedRetry {
    pub request_id: Uuid,
    /// The codes of the posts. Empty: every post of the list that may be opened, except those
    /// where the last try took everything there was.
    pub posts: Vec<String>,
}

/// The body of 409 `profile_changed`: the profile as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileChanged {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub profile: Profile,
}

/// A job that a computer is collecting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunningJob {
    pub job_id: Uuid,
    pub profile_id: i64,
    pub username: String,
    pub computer: String,
    pub started_at: Timestamp,
    /// The post it is at and how many this run goes through, when the app said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts: Option<u32>,
    pub photos_saved: u64,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// A job of the last seven days ended without success.
    FailedJob,
    /// Photos of the last seven days could not be saved.
    FailedPhotos,
    /// The photo archive is switched off or cannot be verified.
    Archive,
    /// A certificate of the database connection ends at `at`, in `count` whole days.
    DatabaseCertificate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    pub kind: ProblemKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    pub count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
}

/// Counts since midnight in Korea.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TodayCounts {
    pub photos_saved: u64,
    pub photos_without_person: u64,
    pub photos_failed: u64,
    pub profiles_finished: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Computer {
    pub name: String,
    /// It asked the server within the last two minutes.
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
    /// Set while the shared pace of its Instagram login makes it wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<ComputerWait>,
}

impl From<crate::pace::WaitReason> for PaceReason {
    fn from(reason: crate::pace::WaitReason) -> Self {
        match reason {
            crate::pace::WaitReason::Limit => Self::Limit,
            crate::pace::WaitReason::Rest => Self::Rest,
            crate::pace::WaitReason::SlowDown => Self::SlowDown,
            crate::pace::WaitReason::Stopped => Self::Stopped,
        }
    }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerWait {
    pub reason: PaceReason,
    /// Absent when only the owner ends the wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}

/// `GET /web/v1/progress`. Holds no photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    pub running: Vec<RunningJob>,
    /// The first waiting jobs.
    pub waiting: Vec<WaitingJob>,
    pub waiting_total: u64,
    pub problems: Vec<Problem>,
    pub today: TodayCounts,
    pub computers: Vec<Computer>,
}

/// `GET /api/v1/captions`. Photos of the whole library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionCounts {
    /// Photos on the NAS that still get a caption.
    pub waiting: u64,
    /// Written by a model since midnight in Korea.
    pub written_today: u64,
}

/// Which photos new work saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoChoice {
    /// Also those of which it is not sure that somebody is in them.
    AnyTrace,
    /// Only those with somebody in them for sure.
    Person,
}

/// `GET /api/v1/photo-choice`, and the answer to a change of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoChoiceState {
    pub choice: PhotoChoice,
    /// The line that the owner drew: a photo is saved from this score on with `any_trace`.
    pub any_trace_from: f64,
    pub person_from: f64,
}

/// `PUT /api/v1/photo-choice`. It holds for every computer from the next work on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhotoChoiceChange {
    pub choice: PhotoChoice,
    /// Another line for `any_trace`. Without it the line stays where the owner left it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any_trace_from: Option<f64>,
}
impl PhotoChoiceChange {
    /// Whether the line lies where the detector can tell photos apart.
    pub fn validate(&self, person_from: f64) -> crate::Result<()> {
        let fits = match (self.choice, self.any_trace_from) {
            (_, None) => true,
            // Apps keep the scores of photos in thousandths, so a finer line would not be true.
            (PhotoChoice::AnyTrace, Some(from)) => {
                (LOWEST_LINE..person_from).contains(&from)
                    && (from * 1000.0).round() / 1000.0 == from
            }
            (PhotoChoice::Person, Some(_)) => false,
        };
        fits.then_some(())
            .ok_or_else(|| crate::Error::invalid("The line for saved photos is out of range."))
    }
}

/// One of the speeds that the owner can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedOffer {
    pub speed: Speed,
    /// About how long 100 posts take.
    pub minutes_for_100_posts: u32,
    pub posts_a_day: i64,
}
/// `GET /api/v1/speed`, and the answer to a change of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedState {
    pub speed: Speed,
    pub offers: Vec<SpeedOffer>,
    /// What was opened on Instagram, for each login that was used in the last 24 hours.
    pub used: Vec<Used>,
}
impl SpeedState {
    pub fn new(speed: Speed, used: Vec<Used>) -> Self {
        let offers = Speed::ALL.map(|speed| SpeedOffer {
            speed,
            minutes_for_100_posts: speed.minutes_for_100_posts(),
            posts_a_day: speed.posts_a_day(),
        });
        Self {
            speed,
            offers: offers.into(),
            used,
        }
    }
}
/// `PUT /api/v1/speed`. It holds for every computer from its next step on Instagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpeedChange {
    pub speed: Speed,
}

/// Below this score the detector sees nothing at all.
pub const LOWEST_LINE: f64 = 0.01;

/// `GET /api/v1/photos/sample?count=N`: photos of the library by which the owner can judge
/// a line. Up to a quarter of them are ones in which a person was doubtful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoSample {
    pub photos: Vec<i64>,
}
