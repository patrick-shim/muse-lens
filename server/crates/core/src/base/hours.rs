//! The hours of the day in which the owner wants to collect. A timetable for all computers,
//! read with the server's clock in the time zone of the server. It never allows more than the pace does.
use super::zone::here;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
const MOST_WINDOWS: usize = 6;
/// The hours may be set aside for at most this long.
pub const LONGEST_FREE: i64 = 14 * DAY;
/// The posts of 24 hours may be left unlimited for at most this long.
pub const LONGEST_DAY_FREE: i64 = DAY;

/// Minutes since midnight in the time zone of the server. It ends on the same day, at the latest at midnight.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub from: i64,
    pub to: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub on: bool,
    pub windows: Vec<Window>,
    /// Until this second of the server's clock the hours do not count.
    #[serde(default)]
    pub free_until: Option<i64>,
    /// Until this second the owner lets more posts be opened than those of 24 hours. An
    /// earlier server does not know it and keeps the limit.
    #[serde(default)]
    pub day_free_until: Option<i64>,
}
impl Default for Hours {
    /// The owner's choice: 10 to 13 and 17 to 22 o'clock.
    fn default() -> Self {
        let window = |from: i64, to: i64| Window {
            from: from * 60,
            to: to * 60,
        };
        Self {
            on: true,
            windows: vec![window(10, 13), window(17, 22)],
            free_until: None,
            day_free_until: None,
        }
    }
}
impl Hours {
    /// No hours at all.
    pub fn off() -> Self {
        Self {
            on: false,
            ..Self::default()
        }
    }
    pub fn checked(self) -> Result<Self> {
        let fits = (1..=MOST_WINDOWS).contains(&self.windows.len())
            && self
                .windows
                .iter()
                .all(|w| 0 <= w.from && w.from < w.to && w.to <= DAY / 60)
            && self.windows.windows(2).all(|two| two[0].to < two[1].from);
        if fits {
            Ok(self)
        } else {
            Err(Error::invalid(
                "The hours have to follow each other within one day.",
            ))
        }
    }
    /// Whether the timetable counts at this time.
    pub fn count(&self, now: i64) -> bool {
        self.on && self.free_until.is_none_or(|until| until <= now)
    }
    /// Whether the posts of 24 hours are limited at this time.
    pub fn day_counts(&self, now: i64) -> bool {
        // A later time comes from a clock that was set back since.
        !self
            .day_free_until
            .is_some_and(|until| (now + 1..=now + LONGEST_DAY_FREE).contains(&until))
    }
    /// The last midnight as the clock on the wall shows it.
    fn midnight(now: i64) -> i64 {
        let wall = here().wall(now);
        wall - wall.rem_euclid(DAY)
    }
    /// Start and end of the window that is open at this time.
    fn window(&self, now: i64) -> Option<(i64, i64)> {
        let midnight = Self::midnight(now);
        let when = |minutes: i64| here().when(midnight + minutes * 60);
        self.windows
            .iter()
            .map(|w| (when(w.from), when(w.to)))
            .find(|(from, to)| (*from..*to).contains(&now))
    }
    /// This time, or when the next window opens after it.
    pub fn opens(&self, now: i64) -> i64 {
        if !self.count(now) || self.window(now).is_some() {
            return now;
        }
        let midnight = Self::midnight(now);
        [0, DAY]
            .into_iter()
            .flat_map(|day| {
                self.windows
                    .iter()
                    .map(move |w| here().when(midnight + day + w.from * 60))
            })
            .find(|from| *from > now)
            .unwrap_or(now)
    }
    /// When the next window opens after the one that is open at this time.
    pub(crate) fn reopens(&self, now: i64) -> Option<i64> {
        let (_, to) = self.window(now).filter(|_| self.count(now))?;
        Some(self.opens(to)).filter(|opens| *opens > to)
    }
    /// The last midnight, when the open window ends, and what of a day may be used until then:
    /// by the length of the windows, in steps of a twentieth. So 10 to 13 o'clock gets 40% and
    /// leaves the rest to 17 to 22 o'clock, and what it did not use is there for them too.
    pub(crate) fn share(&self, now: i64, a_day: i64) -> Option<(i64, i64, i64)> {
        const STEPS: i64 = 20;
        let (_, to) = self.window(now).filter(|_| self.count(now))?;
        let midnight = Self::midnight(now);
        let length = |windows: &mut dyn Iterator<Item = &Window>| -> i64 {
            windows.map(|w| w.to - w.from).sum()
        };
        let all = length(&mut self.windows.iter());
        let until = length(
            &mut self
                .windows
                .iter()
                .filter(|w| here().when(midnight + w.to * 60) <= to),
        );
        let steps = (STEPS * until + all / 2) / all;
        // Even the shortest window opens something.
        Some((here().when(midnight), to, (a_day * steps / STEPS).max(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-28, a time in Korea.
    fn at(hour: i64, minute: i64) -> i64 {
        1_798_383_600 + hour * 3_600 + minute * 60
    }
    #[test]
    fn the_windows_open_and_close_in_the_time_of_korea() {
        let hours = Hours::default();
        for (now, opens) in [
            (at(0, 0), at(10, 0)),
            (at(9, 59), at(10, 0)),
            (at(10, 0), at(10, 0)),
            (at(12, 59), at(12, 59)),
            (at(13, 0), at(17, 0)),
            (at(21, 59), at(21, 59)),
            (at(22, 0), at(34, 0)),
        ] {
            assert_eq!(hours.opens(now), opens);
        }
        assert_eq!(
            hours.share(at(11, 0), 500),
            Some((at(0, 0), at(13, 0), 200))
        );
        assert_eq!(
            hours.share(at(18, 0), 500),
            Some((at(0, 0), at(22, 0), 500))
        );
        assert_eq!(hours.share(at(14, 0), 500), None);
    }
    #[test]
    fn hours_that_are_off_or_set_aside_do_not_count() {
        assert_eq!(Hours::off().opens(at(3, 0)), at(3, 0));
        assert_eq!(Hours::off().share(at(11, 0), 500), None);
        let free = Hours {
            free_until: Some(at(13, 0)),
            ..Hours::default()
        };
        assert_eq!(free.opens(at(3, 0)), at(3, 0));
        assert_eq!(free.share(at(11, 0), 500), None);
        assert_eq!(free.opens(at(13, 0)), at(17, 0));
    }
    #[test]
    fn windows_that_overlap_or_leave_the_day_are_refused() {
        let hours = |windows: &[(i64, i64)]| Hours {
            windows: windows
                .iter()
                .map(|&(from, to)| Window { from, to })
                .collect(),
            ..Hours::default()
        };
        assert!(hours(&[(0, 1440)]).checked().is_ok());
        for windows in [
            &[][..],
            &[(600, 600)],
            &[(600, 1441)],
            &[(-1, 60)],
            &[(600, 780), (780, 900)],
            &[(900, 960), (600, 780)],
        ] {
            assert!(hours(windows).checked().is_err());
        }
    }
}
