//! The check of the whole archive: when it runs by itself, and what one run leaves for the
//! next. What a difference means is decided in [`crate::archive::archive_plan`].
use crate::{
    Error, ErrorKind, Result,
    archive::chores::Rhythm,
    contracts::{
        Timestamp,
        archive_check::{ArchiveCheck, CheckKind, CheckReport, CheckSchedule, CheckStep},
    },
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

impl Default for CheckSchedule {
    /// Off until the owner wants it. The times are the ones that are offered.
    fn default() -> Self {
        Self {
            on: false,
            every_hours: 1,
            full_at: 3 * 60,
        }
    }
}
impl CheckSchedule {
    /// Only hours that divide a day, so that each day has the same times.
    pub fn checked(self) -> Result<Self> {
        if matches!(self.every_hours, 1 | 2 | 3 | 4 | 6 | 8 | 12 | 24) && self.full_at < 24 * 60 {
            Ok(self)
        } else {
            Err(Error::invalid("These times are not possible."))
        }
    }
    /// Both count from the time of the full one, which is also a quick one: so nothing runs
    /// twice, and once a day means once.
    pub fn rhythm(&self, kind: CheckKind) -> Rhythm {
        match kind {
            CheckKind::Full => Rhythm::daily(self.full_at),
            _ => Rhythm::hourly(self.every_hours, self.full_at),
        }
    }
    pub fn next(&self, kind: CheckKind, now: DateTime<Utc>) -> DateTime<Utc> {
        self.rhythm(kind).next(now)
    }
}

/// Where the reading of every file stands. It goes on in the next full run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reread {
    /// Everything up to this path was read.
    pub after: String,
    pub done: u64,
    pub of: u64,
    pub finished: bool,
}
/// A question that a run ended with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub until: Timestamp,
    pub files: u64,
    pub folders: Vec<String>,
    pub paths: Vec<String>,
}
/// What the task of a run holds, also while it goes on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Findings {
    pub step: CheckStep,
    pub done: u64,
    pub of: u64,
    pub report: CheckReport,
    /// When the complete listing of this run began. None: some folder could not be read.
    pub listed_at: Option<Timestamp>,
    pub asked: Option<Asked>,
    pub reread: Option<Reread>,
    /// Registered files that are not the photo any more that they were. They stay here until
    /// they change or are read again.
    pub damaged: Vec<String>,
}

/// The files changed since the owner saw the question.
pub fn another_question() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "another_question",
        "The question is not the one that was shown.",
    )
}

#[async_trait]
pub trait ArchiveCheckDesk: Send + Sync {
    async fn status(&self) -> Result<ArchiveCheck>;
    async fn run(&self, kind: CheckKind, who: &str) -> Result<()>;
    /// A Yes also starts a run that carries it out.
    async fn answer(&self, until: &Timestamp, yes: bool, who: &str) -> Result<()>;
    async fn schedule(&self, schedule: CheckSchedule, who: &str) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("2026-12-{text}+09:00"))
            .unwrap()
            .to_utc()
    }

    #[test]
    fn times_are_those_of_korea() {
        let plan = CheckSchedule {
            on: true,
            every_hours: 6,
            full_at: 3 * 60 + 30,
        };
        let now = at("28T03:29:59");
        assert_eq!(plan.rhythm(CheckKind::Quick).last(now), at("27T21:30:00"));
        assert_eq!(plan.next(CheckKind::Quick, now), at("28T03:30:00"));
        assert_eq!(plan.rhythm(CheckKind::Full).last(now), at("27T03:30:00"));
        assert_eq!(plan.next(CheckKind::Full, now), at("28T03:30:00"));
        let sharp = at("28T03:30:00");
        assert_eq!(plan.rhythm(CheckKind::Full).last(sharp), sharp);
    }

    #[test]
    fn once_a_day_is_once_at_the_time_of_the_full_one() {
        let plan = CheckSchedule {
            on: true,
            every_hours: 24,
            full_at: 3 * 60,
        };
        let since = at("20T12:00:00");
        // The full one of the night, which began a little late.
        let ran = Some(at("28T03:00:20"));
        for hour in 4..24 {
            let now = at(&format!("28T{hour:02}:00:00"));
            assert!(
                !plan.rhythm(CheckKind::Quick).is_due(since, ran, now),
                "{hour}"
            );
        }
        assert!(
            !plan
                .rhythm(CheckKind::Quick)
                .is_due(since, ran, at("29T02:59:59"))
        );
        assert!(
            plan.rhythm(CheckKind::Full)
                .is_due(since, ran, at("29T03:00:00"))
        );
    }

    #[test]
    fn a_missed_run_comes_once_and_nothing_runs_before_it_is_wanted() {
        let plan = CheckSchedule {
            on: true,
            ..CheckSchedule::default()
        };
        let due = |plan: CheckSchedule, since, last, now| {
            plan.rhythm(CheckKind::Full)
                .is_due(at(since), last, at(now))
        };
        let since = "20T12:00:00";
        assert!(due(plan, since, None, "28T09:00:00"));
        // It was off for days and has run once since.
        assert!(due(plan, since, Some(at("25T03:00:00")), "28T09:00:00"));
        assert!(!due(plan, since, Some(at("28T08:59:00")), "28T09:00:00"));
        // Set in the evening: the night before it does not count.
        assert!(!due(plan, "28T22:00:00", None, "28T23:00:00"));
        assert!(due(plan, "28T22:00:00", None, "29T03:00:00"));
    }

    #[test]
    fn only_times_that_every_day_has() {
        let plan = CheckSchedule::default();
        assert!(!plan.on && plan.checked().is_ok());
        for (every_hours, full_at) in [(0, 0), (5, 0), (25, 0), (1, 1440)] {
            let wrong = CheckSchedule {
                every_hours,
                full_at,
                ..plan
            };
            assert!(wrong.checked().is_err(), "{every_hours} {full_at}");
        }
    }
}
