//! Work of the server on the whole archive, at set times or when the owner asks, such as the
//! check of all photos. No computer with the app takes part in it. Every such chore keeps to
//! the same rules: here is when one runs and how a run ends.
use crate::{
    Error,
    base::zone::{Zone, here},
};
use chrono::{DateTime, Utc};

/// The same times on each day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rhythm {
    every: i64,
    first: i64,
}
impl Rhythm {
    /// `first`: minutes since midnight in the time zone of the server, from which the others are counted.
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
        self.planned(here(), now).0
    }
    pub fn next(self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.planned(here(), now).1
    }
    /// The one before and the one after, by the clock on the wall. When it is put back an hour, a
    /// time that it shows twice counts once.
    fn planned(self, zone: Zone, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let at = now.timestamp();
        let wall = zone.wall(at);
        let shown = wall - (wall - self.first).rem_euclid(self.every);
        let times = [-1, 0, 1, 2].map(|step| zone.when(shown + step * self.every));
        let time = |found: Option<i64>| {
            found
                .and_then(|at| DateTime::from_timestamp(at, 0))
                .unwrap_or(now)
        };
        (
            time(times.into_iter().rev().find(|time| *time <= at)),
            time(times.into_iter().find(|time| *time > at)),
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_night_in_which_the_clock_changes_has_one_run_a_day() {
        let berlin = Zone::named("Europe/Berlin").unwrap();
        let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().to_utc();
        let daily = Rhythm::daily(3 * 60);
        for (now, last, next) in [
            // The clock goes back at three, so three comes a day and an hour later.
            (
                "2027-10-31T02:00:00+01:00",
                "2027-10-30T03:00:00+02:00",
                "2027-10-31T03:00:00+01:00",
            ),
            // It goes on to three at two.
            (
                "2027-03-28T01:59:00+01:00",
                "2027-03-27T03:00:00+01:00",
                "2027-03-28T03:00:00+02:00",
            ),
        ] {
            assert_eq!(daily.planned(berlin, at(now)), (at(last), at(next)));
        }
        let (last, next) = Rhythm::hourly(1, 30).planned(berlin, at("2027-10-31T02:10:00+01:00"));
        assert_eq!(last, at("2027-10-31T02:30:00+02:00"));
        assert_eq!(next, at("2027-10-31T03:30:00+01:00"));
    }
}
