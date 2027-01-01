//! Developer mode. For a short time the owner tries things out without the waits that spread the
//! work over a day. What keeps the account from being refused stays: the night, the limits of an hour and of
//! three, the slow factor and every wait after a 429. The first 429 ends it. Everything is counted as always,
//! so a day that was filled meanwhile is full afterwards.
use super::*;
use crate::{base::refusals::Refusal, contracts::web::DevelopingState};

/// It ends by itself after this long, by the clock of the server.
pub const DEVELOPING: i64 = 2 * 3_600;
/// In an hour and in three, for all computers together and whatever speed is chosen. The owner can
/// begin it again and again, so the three hours are what ends a long run.
const POSTS: [(i64, i64); 2] = [(3_600, 100), (10_800, 250)];
/// About what the rows and rests of [`Speed::Fast`] leave of an hour. Without them nothing else
/// would hold back the lists of several computers.
const LISTS_AN_HOUR: i64 = 250;

impl Hours {
    /// The timetable and the limit of a day are set aside as well. The night is not.
    pub fn while_developing(mut self, until: Option<i64>) -> Self {
        self.free_until = self.free_until.max(until);
        self.day_free_until = self.day_free_until.max(until);
        self
    }
}

impl LoginPace {
    /// Add until when it goes on, after the hours. A time that it cannot have comes from a clock
    /// that was set back since, and is over.
    pub fn with_developing(mut self, until: Option<i64>, now: i64) -> Self {
        self.developing = until.filter(|until| (now + 1..=now + DEVELOPING).contains(until));
        self.hours = self.hours.while_developing(self.developing);
        self
    }
    pub fn developing(&self) -> Option<i64> {
        self.developing
    }
    /// Begin, or begin again with the whole time.
    pub fn develop(&mut self, now: i64) -> Result<()> {
        if self.stopped || self.wait_until.is_some_and(|until| until > now) {
            return Err(Error::refused(
                Refusal::DevelopingWaits,
                "Developer mode cannot begin before the wait after a refusal is over.",
            ));
        }
        self.developing = Some(now + DEVELOPING);
        Ok(())
    }
    pub fn end_developing(&mut self) {
        self.developing = None;
    }
    pub(super) fn develops(&self, now: i64) -> bool {
        self.developing.is_some_and(|until| until > now)
    }
    pub(super) fn posts_while_developing(&self) -> [(i64, i64); 2] {
        POSTS.map(|(span, most)| (span, (most / self.factor).max(1)))
    }
    pub(super) fn lists_while_developing(&self) -> (i64, i64) {
        (3_600, (LISTS_AN_HOUR / self.factor).max(1))
    }
    /// For the screens.
    pub fn developing_state(&self) -> Option<DevelopingState> {
        let until = chrono::DateTime::from_timestamp(self.developing?, 0)?;
        Some(DevelopingState {
            until: until.into(),
            posts_an_hour: self.posts_while_developing()[0].1,
        })
    }
}
