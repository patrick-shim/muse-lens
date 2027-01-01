//! Strict records of the shared pace. The rules are in [`crate::collection::pace`]. The number of the
//! Instagram account is only used to find its pace and is never stored or logged.
use super::{Timestamp, Validate, web::PaceReason};
use serde::{Deserialize, Serialize};

/// What an app wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wanted {
    /// Open one post. Needs one permit each time. Apps up to 0.00.14 also ask this for a
    /// profile or a scroll.
    Action,
    /// Open a profile, or scroll once for more of its list. Needs one permit each time, from its own limits.
    List,
    /// Change slides and fetch photos of the open page. Not counted.
    Photos,
    /// Nothing. Only report, and hear whether an action would have to wait.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// Enough actions for now.
    Limit,
    /// Ten minutes after fifty minutes of work, and of one computer one to two hours after fifty posts.
    Rest,
    /// Instagram asked to slow down.
    SlowDown,
    /// Instagram asked again after the last automatic resume. The owner decides.
    Stopped,
}

/// Which limit makes the posts wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Limited {
    /// The posts of a day are all opened.
    Day,
    /// So are the fewer that a refusal by Instagram leaves.
    DayLowered,
    /// The owner's hours are closed.
    Hours,
}

/// How fast the owner wants to collect, for all computers. None of them passes a wait after
/// a 429, the rests or the slow factor.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Slow,
    /// What an owner has who chose nothing.
    #[default]
    Normal,
    Fast,
}

/// What was opened in some time.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Opened {
    /// Posts, and everything that the owner opened by hand.
    pub posts: i64,
    /// Starts of profiles, and times their list was loaded further.
    pub lists: i64,
}
impl Opened {
    /// The most of each. The two need not be of the same hour.
    #[must_use]
    pub fn most(self, other: Self) -> Self {
        Self {
            posts: self.posts.max(other.posts),
            lists: self.lists.max(other.lists),
        }
    }
}

/// To see whether the limits fit. Holds nothing that names the login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Used {
    pub last_hour: Opened,
    pub last_24_hours: Opened,
    /// The most posts and the most lists of any hour in the last 30 days, each for itself.
    pub busiest_hour: Opened,
}

/// What is left of the posts of a day while Instagram is asked more gently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Lowered {
    pub posts_a_day: i64,
    /// Instagram answered with 429. Otherwise its pages only became slow or failed.
    pub refused: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaceAskRequest {
    /// Number of the signed-in Instagram account, never its name.
    pub login: String,
    pub wants: Wanted,
    #[serde(default)]
    pub gentler: bool,
    /// Pages and scrolls of the owner since the last question.
    #[serde(default)]
    pub by_hand: i64,
    /// Requests that the pages made since the last question.
    #[serde(default)]
    pub requests: i64,
    /// Page loads became slow or failed since this `change`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_since_change: Option<i64>,
    /// Real progress was made since this `round`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_since_round: Option<i64>,
    /// Only with nothing wanted: a long list is about to begin, and after so many lists it shows
    /// something new. Only for a server that answered with `keeps_long_lists`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_list: Option<i64>,
}
impl Validate for PaceAskRequest {
    const NAME: &'static str = "PaceAskRequest";
}

/// Instagram answered with 429.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaceSlowDownRequest {
    pub login: String,
    /// The one of the last answer.
    pub round: i64,
    /// What is left of it now. Counts for a week at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<i64>,
    /// Real progress was made since that `round`.
    #[serde(default)]
    pub progress: bool,
}
impl Validate for PaceSlowDownRequest {
    const NAME: &'static str = "PaceSlowDownRequest";
}

/// The owner chose to go on after the last automatic resume.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaceGoOnRequest {
    pub login: String,
    pub round: i64,
}
impl Validate for PaceGoOnRequest {
    const NAME: &'static str = "PaceGoOnRequest";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaceWait {
    pub reason: WaitReason,
    /// Measure these with a clock that nobody can set. Without them only the owner ends
    /// the wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
    /// For the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaceAnswer {
    pub granted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<PaceWait>,
    /// Start the action within these seconds after the question was sent, or ask again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_within_seconds: Option<i64>,
    /// Stop everything on Instagram these seconds after the question was sent, until
    /// another one was granted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_in_seconds: Option<i64>,
    pub factor: i64,
    pub change: i64,
    pub round: i64,
    /// Only for an app that wanted nothing: when a list may be read, and how far it gets then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lists_ahead: Option<Vec<ListsAhead>>,
    /// With `lists_ahead`: a question may have a `long_list`. The server of 0.00.95 refuses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_long_lists: Option<bool>,
}
/// From then on so many lists may be read, one after the other, without a wait of over an hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListsAhead {
    pub in_seconds: i64,
    pub lists: i64,
}
impl Validate for PaceAnswer {
    const NAME: &'static str = "PaceAnswer";
}
impl From<WaitReason> for PaceReason {
    fn from(reason: WaitReason) -> Self {
        match reason {
            WaitReason::Limit => Self::Limit,
            WaitReason::Rest => Self::Rest,
            WaitReason::SlowDown => Self::SlowDown,
            WaitReason::Stopped => Self::Stopped,
        }
    }
}
