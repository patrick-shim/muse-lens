//! Strict records of the shared pace. The rules are in [`crate::pace`]. The number of the
//! Instagram account is only used to find its pace and is never stored or logged.
use super::{Timestamp, Validate};
use crate::pace::{Allowance, PERMIT_SECONDS, WaitReason, Wanted};
use chrono::DateTime;
use serde::{Deserialize, Serialize};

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
}
impl PaceAnswer {
    pub fn new(allowance: Allowance, wanted: Wanted, now: i64) -> Self {
        let rest = allowance.rest_at.map(|at| at - now);
        Self {
            granted: allowance.granted,
            wait: allowance.wait.map(|wait| PaceWait {
                reason: wait.reason,
                seconds: wait.until.map(|until| until - now),
                until: wait
                    .until
                    .and_then(|until| DateTime::from_timestamp(until, 0))
                    .map(Timestamp::from),
            }),
            use_within_seconds: rest
                .filter(|_| matches!(wanted, Wanted::Action | Wanted::List))
                .map(|rest| rest.min(PERMIT_SECONDS)),
            rest_in_seconds: rest,
            factor: allowance.factor,
            change: allowance.change,
            round: allowance.round,
        }
    }
}
impl Validate for PaceAnswer {
    const NAME: &'static str = "PaceAnswer";
}
