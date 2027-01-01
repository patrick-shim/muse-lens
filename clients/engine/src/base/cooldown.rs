//! A wait of the shared pace, and what the run does about it: sit out a short one with its
//! job, or give the job back and let the app resume later.
use muselens_core::{
    collection::pace::{KEEP_JOB_WAIT, WaitReason},
    contracts::pace::PaceWait,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hold {
    pub reason: WaitReason,
    /// Without them only the owner ends the wait.
    pub seconds: Option<u64>,
}
impl Hold {
    /// What is left of the wait some seconds after the question was sent.
    pub(crate) fn left(wait: &PaceWait, since: u64) -> Self {
        Self {
            reason: wait.reason,
            seconds: match wait.reason {
                WaitReason::Stopped => None,
                _ => wait
                    .seconds
                    .map(|seconds| (seconds.max(0) as u64).saturating_sub(since)),
            },
        }
    }
    pub(crate) fn keeps_job(self) -> bool {
        self.seconds
            .is_some_and(|seconds| seconds <= KEEP_JOB_WAIT as u64)
    }
    /// The reason that the server stores when the job is given back.
    pub(crate) fn release_reason(self) -> &'static str {
        match self.reason {
            WaitReason::Limit => "shared_pace_limit",
            WaitReason::Rest => "shared_pace_rest",
            WaitReason::SlowDown => "instagram_rate_limit",
            WaitReason::Stopped => "instagram_rate_limit_stopped",
        }
    }
    pub(crate) fn message(self) -> &'static str {
        match (self.reason, self.seconds) {
            (WaitReason::Stopped, _) => {
                "Instagram asked to slow down again after the last automatic resume, so nothing continues by itself. Your progress is preserved. Resume when you want to go on; it stays slower."
            }
            (_, None) => "The shared pace asks to wait. Your progress is preserved.",
            (WaitReason::Limit, _) => {
                "Enough was opened on Instagram for now. Your progress is preserved and the run continues by itself."
            }
            (WaitReason::Rest, _) => {
                "Resting after many posts or a longer time of work. Your progress is preserved and the run continues by itself."
            }
            (WaitReason::SlowDown, _) => {
                "Instagram asked to slow down. Your progress is preserved."
            }
        }
    }
    /// Shown while the run keeps its job.
    pub(crate) fn notice(self) -> String {
        let seconds = self.seconds.unwrap_or(0);
        let what = match self.reason {
            WaitReason::Limit => "enough was opened on Instagram for now",
            WaitReason::Rest => "resting after many posts or a longer time of work",
            WaitReason::SlowDown => "Instagram asked to slow down",
            WaitReason::Stopped => "stopped",
        };
        format!("Shared pace: {what}; continuing in {seconds} seconds.")
    }
    /// Closed facts of the run's result. The app plans its resume with them.
    pub fn report(self, summary: &mut BTreeMap<String, u64>) {
        let flag = match self.reason {
            WaitReason::Limit => "pace_limit",
            WaitReason::Rest => "pace_rest",
            WaitReason::SlowDown => "pace_slow_down",
            WaitReason::Stopped => "pace_stopped",
        };
        summary.insert(flag.to_owned(), 1);
        if let Some(seconds) = self.seconds {
            summary.insert("pace_wait_seconds".to_owned(), seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait(reason: WaitReason, seconds: Option<i64>) -> PaceWait {
        PaceWait {
            reason,
            seconds,
            until: None,
        }
    }
    #[test]
    fn a_run_keeps_its_job_for_ten_minutes_and_never_for_the_owner() {
        assert!(Hold::left(&wait(WaitReason::Rest, Some(600)), 0).keeps_job());
        assert!(!Hold::left(&wait(WaitReason::Limit, Some(601)), 0).keeps_job());
        assert!(Hold::left(&wait(WaitReason::Limit, Some(601)), 1).keeps_job());
        assert!(!Hold::left(&wait(WaitReason::Stopped, None), 0).keeps_job());
    }
    #[test]
    fn the_result_names_one_reason_and_a_time_only_when_there_is_one() {
        let mut summary = BTreeMap::new();
        Hold::left(&wait(WaitReason::SlowDown, Some(28_800)), 5).report(&mut summary);
        assert_eq!(
            summary,
            BTreeMap::from([
                ("pace_slow_down".to_owned(), 1),
                ("pace_wait_seconds".to_owned(), 28_795)
            ])
        );
        let mut summary = BTreeMap::new();
        Hold::left(&wait(WaitReason::Stopped, None), 0).report(&mut summary);
        assert_eq!(summary, BTreeMap::from([("pace_stopped".to_owned(), 1)]));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CooldownReadiness {
    Ready,
    PendingProcessing,
    TemporarilyUnverified,
    Blocked,
}
