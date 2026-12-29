//! Work of the server on the whole archive, at set times or when the owner asks, such as the
//! check of all photos. No computer with the app takes part in it. Every such chore keeps to
//! the same rules: here is when one runs and how a run ends.
use crate::Error;
use chrono::{DateTime, Duration, Utc};

/// Korea has no summer time.
const OFFSET: i64 = 9 * 3_600;

/// The same times on each day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rhythm {
    every: i64,
    first: i64,
}
impl Rhythm {
    /// `first`: minutes since midnight in Korea, from which the others are counted.
    pub fn hourly(hours: u8, first: u16) -> Self {
        Self {
            every: i64::from(hours.max(1)) * 3_600,
            first: i64::from(first) * 60,
        }
    }
    pub fn daily(first: u16) -> Self {
        Self::hourly(24, first)
    }
    /// The last time at which a run was planned, now at the latest.
    pub fn last(self, now: DateTime<Utc>) -> DateTime<Utc> {
        let into = (now.timestamp() + OFFSET - self.first).rem_euclid(self.every);
        DateTime::from_timestamp(now.timestamp() - into, 0).unwrap_or(now)
    }
    pub fn next(self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.last(now) + Duration::seconds(self.every)
    }
    /// A planned run that did not begin. One that was missed comes once, however many times
    /// passed. `since`: when the owner set these times, which plan nothing before that.
    pub fn is_due(
        self,
        since: DateTime<Utc>,
        last_run: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> bool {
        let planned = self.last(now);
        planned > since && last_run.is_none_or(|run| run < planned)
    }
}

/// How a run ended, with what it found.
#[derive(Debug)]
pub enum Ended<T> {
    Done(T),
    /// It gave way to something else and is taken up again later.
    Cut(T),
    Failed(Error),
}
