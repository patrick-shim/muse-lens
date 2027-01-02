//! The profiles on the screens: their state, their order and the posts that were passed over.
use crate::base::reasons::{NextTry, WaitReason};
use crate::contracts::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
    /// How far a computer that is collecting got, as in `RunningJob`. An older
    /// server does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photos_saved: Option<u64>,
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

/// A post without all of its photos on the NAS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedPost {
    /// The code in the address of the post.
    pub post: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<Timestamp>,
    /// Why the last try failed, such as `download_failed`, or `no_person` when it did not and the
    /// missing photos showed nobody, or `nothing_more` when the post has none for them.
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
    /// With one post: only this photo of it, which was not saved because nobody was seen in
    /// it. It is then saved whatever the person check says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide: Option<u32>,
    /// Instead: photos that were collected too small, of these posts or of all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub larger: Option<LargerPhotos>,
}

/// Photos that the app saved and that may be larger on Instagram. The next collections take a
/// photo again when the page has it wider, and leave the file that is there. What the owner
/// brought or edited is not among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LargerPhotos {
    /// In pixels.
    pub narrower_than: u32,
    /// Only what was collected from then on.
    pub since: Timestamp,
}

/// The body of 409 `profile_changed`: the profile as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileChanged {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub profile: Profile,
}
