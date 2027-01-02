//! The hours of the day in which the owner wants to collect. A timetable for all computers,
//! read with the server's clock in the time zone of the server. It never allows more than the pace does.
//! Nothing is collected at night, whatever the owner chose for the day.
use super::zone::{Zone, here};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

const DAY: i64 = 86_400;
const MOST_WINDOWS: usize = 6;
/// The owner's choice, which nothing sets aside: no developer mode, no timetable that is off and no
/// hour without a rest.
pub const BY_DAY: Window = Window {
    from: 8 * 60,
    to: 22 * 60,
};
/// Each computer begins its day within so many minutes of that, so that they do not all begin at once.
pub const BEGINS_WITHIN: i64 = 2 * 60;
/// So much of the last hours of a day is left, however late it begins.
const LEFT: i64 = 60;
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
impl Window {
    /// Whether all of it lies by day.
    pub fn is_by_day(&self) -> bool {
        BY_DAY.from <= self.from && self.to <= BY_DAY.to
    }
}
/// Whose day it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    /// From the first minute at which any computer may begin.
    Any,
    Of(Uuid),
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
    /// The second at which the owner let a computer begin its day at once. It counts on that day
    /// only. An earlier server does not know it, and the computer begins at its own time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub early: BTreeMap<Uuid, i64>,
    /// Keeps them to the day. The server always does, see [`Hours::by_day`] and [`Hours::of`].
    #[serde(skip)]
    pub day: Option<Day>,
    /// The clock on the wall that they are read by.
    #[serde(skip, default = "here")]
    pub zone: Zone,
}
impl Default for Hours {
    /// The owner's choice: all day.
    fn default() -> Self {
        Self {
            on: true,
            windows: vec![BY_DAY],
            free_until: None,
            day_free_until: None,
            early: BTreeMap::new(),
            day: None,
            zone: here(),
        }
    }
}
impl Hours {
    /// No timetable. The night stays closed once it is [`Hours::by_day`] or [`Hours::of`] a computer.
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
    /// Nothing at night, as any computer may begin.
    pub fn by_day(mut self) -> Self {
        self.day = Some(Day::Any);
        self
    }
    /// The same for one computer, which begins each day at a time of its own.
    pub fn of(mut self, computer: Uuid) -> Self {
        self.day = Some(Day::Of(computer));
        self
    }
    /// Whether the timetable counts at this time.
    fn timetable(&self, now: i64) -> bool {
        self.on && self.free_until.is_none_or(|until| until <= now)
    }
    /// Whether any hours count at this time.
    fn count(&self, now: i64) -> bool {
        self.day.is_some() || self.timetable(now)
    }
    /// What of the windows lies by day. One that has nothing there leaves the whole day.
    pub fn by_daylight(&self) -> Vec<Window> {
        let day = self.windows.iter().map(|w| Window {
            from: w.from.max(BY_DAY.from),
            to: w.to.min(BY_DAY.to),
        });
        let day: Vec<_> = day.filter(|w| w.from < w.to).collect();
        if day.is_empty() { vec![BY_DAY] } else { day }
    }
    /// The windows of the day that begins with this midnight, as they count at this time.
    fn windows_of(&self, midnight: i64, now: i64) -> Vec<Window> {
        let Some(day) = self.day else {
            return self.windows.clone();
        };
        let mut windows = match self.timetable(now) {
            true => self.by_daylight(),
            false => vec![BY_DAY],
        };
        if let (Day::Of(computer), Some(last)) = (day, windows.last()) {
            let latest = last.from.max(last.to - LEFT);
            let own = (BY_DAY.from + begins_after(computer, midnight)).min(latest);
            let begins = (self.begun_early(computer, midnight)).map_or(own, |early| own.min(early));
            windows.retain(|w| w.to > begins);
            for window in &mut windows {
                window.from = window.from.max(begins);
            }
        }
        windows
    }
    /// The minute of the day that begins with this midnight at which the owner let it begin.
    fn begun_early(&self, computer: Uuid, midnight: i64) -> Option<i64> {
        let wall = self.zone.wall(*self.early.get(&computer)?);
        (wall - wall.rem_euclid(DAY) == midnight).then(|| wall.rem_euclid(DAY) / 60)
    }
    /// The same after the owner let this computer begin its day now. Nothing else is set aside by
    /// it: where it still rests then, as at night or outside of chosen hours, nothing changes.
    pub fn begun_now(&self, computer: Uuid, now: i64) -> Option<Self> {
        let waits = |hours: &Self| hours.clone().of(computer).opens(now) > now;
        let mut hours = self.clone();
        let today = hours.midnight(now);
        (hours.early).retain(|_, at| self.midnight(*at) == today);
        hours.early.insert(computer, now);
        (waits(self) && !waits(&hours)).then_some(hours)
    }
    /// Whether the computer whose hours these are waits for nothing but its own beginning.
    pub fn can_begin(&self, now: i64) -> bool {
        match self.day {
            Some(Day::Of(computer)) => self.begun_now(computer, now).is_some(),
            _ => false,
        }
    }
    /// What counts of a choice of any screen or command, also one from before the night was closed.
    /// A server of before, if the owner goes back to it, finds the same and keeps to the day, too.
    pub fn kept_to_the_day(mut self) -> Self {
        self.windows = self.counting_windows();
        self.on = true;
        self
    }
    /// The windows that count without [`Hours::free_until`]: without a timetable the whole day.
    pub fn counting_windows(&self) -> Vec<Window> {
        match self.on {
            true => self.by_daylight(),
            false => vec![BY_DAY],
        }
    }
    /// Whether it is day, as any computer may begin.
    pub fn is_day(&self, now: i64) -> bool {
        let wall = self.zone.wall(now).rem_euclid(DAY) / 60;
        (BY_DAY.from..BY_DAY.to).contains(&wall)
    }
    /// Whether it is the night that these hours keep closed.
    pub(crate) fn is_night(&self, now: i64) -> bool {
        self.day.is_some() && !self.is_day(now)
    }
    /// Whether the posts of 24 hours are limited at this time.
    pub fn day_counts(&self, now: i64) -> bool {
        // A later time comes from a clock that was set back since.
        !self
            .day_free_until
            .is_some_and(|until| (now + 1..=now + LONGEST_DAY_FREE).contains(&until))
    }
    /// The last midnight as the clock on the wall shows it.
    fn midnight(&self, now: i64) -> i64 {
        let wall = self.zone.wall(now);
        wall - wall.rem_euclid(DAY)
    }
    /// Start and end of the window that is open at this time.
    fn window(&self, now: i64) -> Option<(i64, i64)> {
        let midnight = self.midnight(now);
        let when = |minutes: i64| self.zone.when(midnight + minutes * 60);
        self.windows_of(midnight, now)
            .iter()
            .map(|w| (when(w.from), when(w.to)))
            .find(|(from, to)| (*from..*to).contains(&now))
    }
    /// This time, or when the next window opens after it.
    pub fn opens(&self, now: i64) -> i64 {
        if !self.count(now) || self.window(now).is_some() {
            return now;
        }
        let midnight = self.midnight(now);
        let opens = [0, DAY]
            .into_iter()
            .flat_map(|day| {
                self.windows_of(midnight + day, now)
                    .into_iter()
                    .map(move |w| self.zone.when(midnight + day + w.from * 60))
            })
            .find(|from| *from > now)
            .unwrap_or(now);
        // The timetable may count again before that.
        match self.free_until.filter(|until| self.on && *until > now) {
            Some(until) if until <= opens => self.opens(until),
            _ => opens,
        }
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
        let (_, to) = self.window(now).filter(|_| self.timetable(now))?;
        let midnight = self.midnight(now);
        let windows = self.windows_of(midnight, now);
        let length = |windows: &mut dyn Iterator<Item = &Window>| -> i64 {
            windows.map(|w| w.to - w.from).sum()
        };
        let all = length(&mut windows.iter());
        let until = length(
            &mut windows
                .iter()
                .filter(|w| self.zone.when(midnight + w.to * 60) <= to),
        );
        let steps = (STEPS * until + all / 2) / all;
        // Even the shortest window opens something.
        Some((self.zone.when(midnight), to, (a_day * steps / STEPS).max(1)))
    }
}
/// The minutes after which this computer begins that day: always the same ones, and others on
/// another day and for another computer.
fn begins_after(computer: Uuid, midnight: i64) -> i64 {
    let mut digest = Sha256::new();
    digest.update(computer.as_bytes());
    digest.update(midnight.div_euclid(DAY).to_be_bytes());
    let digest: [u8; 32] = digest.finalize().into();
    let number = u64::from_be_bytes(std::array::from_fn(|at| digest[at]));
    (number % (BEGINS_WITHIN as u64 + 1)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(from: i64, to: i64) -> Window {
        Window {
            from: from * 60,
            to: to * 60,
        }
    }
    fn split() -> Hours {
        Hours {
            windows: vec![window(10, 13), window(17, 22)],
            ..Hours::default()
        }
    }

    /// 2026-12-28, a time in Korea.
    fn at(hour: i64, minute: i64) -> i64 {
        1_798_383_600 + hour * 3_600 + minute * 60
    }
    #[test]
    fn the_windows_open_and_close_in_the_time_of_korea() {
        let hours = split();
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
            ..split()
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
    #[test]
    fn nothing_sets_the_night_aside() {
        let free = |hours: Hours| Hours {
            free_until: Some(at(100, 0)),
            day_free_until: Some(at(20, 0)),
            ..hours
        };
        for hours in [
            Hours::default(),
            Hours::off(),
            free(Hours::default()),
            free(Hours::off()),
            Hours {
                windows: vec![window(0, 24)],
                ..Hours::default()
            },
            // Nothing of it is left by day.
            Hours {
                windows: vec![window(0, 2)],
                ..Hours::default()
            },
        ] {
            let hours = hours.by_day();
            for (now, opens) in [
                (at(0, 0), at(8, 0)),
                (at(7, 59), at(8, 0)),
                (at(8, 0), at(8, 0)),
                (at(21, 59), at(21, 59)),
                (at(22, 0), at(32, 0)),
                (at(23, 59), at(32, 0)),
            ] {
                assert_eq!(hours.opens(now), opens, "{hours:?}");
            }
        }
    }
    #[test]
    fn the_hours_of_before_go_on_without_their_part_of_the_night() {
        let hours = Hours {
            windows: vec![window(7, 10), window(13, 15), window(18, 24)],
            ..Hours::default()
        }
        .by_day();
        for (now, opens) in [
            (at(7, 0), at(8, 0)),
            (at(9, 30), at(9, 30)),
            (at(10, 0), at(13, 0)),
            (at(21, 59), at(21, 59)),
            (at(22, 0), at(32, 0)),
        ] {
            assert_eq!(hours.opens(now), opens);
        }
        assert_eq!(
            hours.by_daylight(),
            [window(8, 10), window(13, 15), window(18, 22)]
        );
    }
    #[test]
    fn each_computer_begins_each_day_at_a_time_of_its_own() {
        let mut begun = std::collections::BTreeSet::new();
        for computer in (1..=5).map(Uuid::from_u128) {
            let hours = Hours::default().of(computer);
            for day in 0..40 {
                let midnight = at(24 * day, 0);
                let opens = hours.opens(midnight);
                let begins = (opens - midnight) / 60;
                assert!((8 * 60..=10 * 60).contains(&begins), "{begins}");
                // It is the same whenever it is asked for, also after a new start of the server.
                assert_eq!(hours.opens(opens - 1), opens);
                assert_eq!(hours.opens(opens), opens);
                assert_eq!(hours.opens(midnight - 2 * 3_600), opens);
                begun.insert(begins);
            }
        }
        assert!(begun.len() > 60, "{}", begun.len());
        assert!(begun.iter().any(|at| *at < 8 * 60 + 15));
        assert!(begun.iter().any(|at| *at > 9 * 60 + 45));
    }
    #[test]
    fn a_late_beginning_leaves_something_of_every_day() {
        for computer in (1..=20).map(Uuid::from_u128) {
            let hours = Hours {
                windows: vec![window(8, 9)],
                ..Hours::default()
            }
            .of(computer);
            assert_eq!(hours.opens(at(0, 0)), at(8, 0));
            let hours = split().of(computer);
            let opens = hours.opens(at(0, 0));
            assert_eq!(opens, at(10, 0));
            assert_eq!(hours.opens(at(13, 0)), at(17, 0));
        }
    }
    #[test]
    fn the_day_is_the_one_of_the_servers_clock_also_when_that_is_set() {
        let at = |text: &str| {
            chrono::DateTime::parse_from_rfc3339(text)
                .unwrap()
                .timestamp()
        };
        let hours = Hours {
            zone: Zone::named("Europe/Berlin").unwrap(),
            ..Hours::off()
        };
        for (closes, opens) in [
            ("2026-07-01T22:00:00+02:00", "2026-07-02T08:00:00+02:00"),
            // The night is an hour shorter, and in autumn an hour longer.
            ("2026-03-28T22:00:00+01:00", "2026-03-29T08:00:00+02:00"),
            ("2026-10-24T22:00:00+02:00", "2026-10-25T08:00:00+01:00"),
        ] {
            let (closes, opens) = (at(closes), at(opens));
            let any = hours.clone().by_day();
            assert_eq!(any.opens(closes - 1), closes - 1);
            assert_eq!(any.opens(closes), opens);
            assert_eq!(any.opens(opens - 1), opens);
            assert!(any.is_day(closes - 1) && !any.is_day(closes));
            assert!(any.is_day(opens) && !any.is_day(opens - 1));
            for computer in (1..=5).map(Uuid::from_u128) {
                let own = hours.clone().of(computer).opens(closes);
                assert!((opens..=opens + 2 * 3_600).contains(&own));
            }
        }
    }
    #[test]
    fn a_new_start_of_the_server_changes_no_beginning() {
        let computer = Uuid::from_u128(7);
        let stored = serde_json::to_value(Hours::default()).unwrap();
        // Nothing of the day is stored, so that a server of before reads it.
        assert_eq!(
            stored,
            serde_json::json!({"on":true,"windows":[{"from":480,"to":1320}],
                "free_until":null,"day_free_until":null})
        );
        let again: Hours = serde_json::from_value(stored).unwrap();
        let hours = Hours::default().of(computer);
        for day in 0..10 {
            let midnight = at(24 * day, 0);
            let opens = hours.opens(midnight);
            assert_eq!(again.clone().of(computer).opens(midnight), opens);
            // What the owner changes of the windows does not change it either.
            assert_eq!(Hours::off().of(computer).opens(midnight), opens);
        }
        // So these are not to change with a version: a day that has begun would close again.
        let begins = [0, 1, 2].map(|day| (hours.opens(at(24 * day, 0)) - at(24 * day, 0)) / 60);
        assert_eq!(begins, [487, 523, 551]);
    }
    #[test]
    fn the_owner_lets_one_computer_begin_at_once_on_that_day_only() {
        let (computer, other) = (Uuid::from_u128(7), Uuid::from_u128(8));
        let hours = Hours::default();
        let own = |hours: &Hours, now| hours.clone().of(computer).opens(now);
        // On the third day it begins at 09:11 by itself.
        let (day, begins) = (48, at(48, 551));
        assert_eq!(own(&hours, at(day, 0)), begins);
        for now in [
            at(day, 0),
            at(day, 479),
            begins,
            at(day, 1_319),
            at(day, 1_320),
        ] {
            assert_eq!(hours.begun_now(computer, now), None, "{now}");
        }
        for now in [at(day, 480), at(day, 500) + 31, begins - 1] {
            assert!(hours.clone().of(computer).can_begin(now));
            assert!(!hours.clone().by_day().can_begin(now));
            let begun = hours.begun_now(computer, now).unwrap();
            assert_eq!(own(&begun, now), now);
            assert_eq!(own(&begun, at(day, 1_319)), at(day, 1_319));
            assert!(!begun.clone().of(computer).can_begin(now));
            assert_eq!(begun.begun_now(computer, now + 1), None);
            // The night, the next day and the other computers stay as they are.
            let night = at(day, 1_320);
            assert_eq!(own(&begun, night), own(&hours, night));
            assert_eq!(own(&begun, at(day, 0) - 7_200), now - now.rem_euclid(60));
            let others = |hours: &Hours| hours.clone().of(other).opens(at(day, 0));
            assert_eq!(others(&begun), others(&hours));
            // It is kept over a new start, and is gone with the next day's.
            let stored = serde_json::to_value(&begun).unwrap();
            assert_eq!(serde_json::from_value::<Hours>(stored).unwrap(), begun);
            let next = begun.begun_now(other, at(day + 24, 480)).unwrap();
            assert_eq!(next.early.len(), 1);
        }
    }
    #[test]
    fn a_beginning_at_once_leaves_chosen_hours_and_shares_the_day_anew() {
        let computer = Uuid::from_u128(7);
        let chosen = |windows| Hours {
            windows,
            ..Hours::default()
        };
        // It waits for the chosen hours, not for itself.
        let late = chosen(vec![window(13, 18)]);
        assert_eq!(late.begun_now(computer, at(48, 600)), None);
        let split = chosen(vec![window(9, 13), window(17, 22)]);
        assert_eq!(split.begun_now(computer, at(48, 530)), None);
        assert_eq!(split.begun_now(computer, at(48, 900)), None);
        let begun = split.begun_now(computer, at(48, 545)).unwrap().of(computer);
        assert_eq!(begun.opens(at(48, 545)), at(48, 545));
        assert_eq!(begun.reopens(at(48, 545)), Some(at(48, 1_020)));
        assert_eq!(
            begun.share(at(48, 545), 500),
            Some((at(48, 0), at(48, 780), 225))
        );
        // By the clock on the wall, also on the day on which it is set.
        let zone = Zone::named("Europe/Berlin").unwrap();
        let hours = Hours {
            zone,
            ..Hours::default()
        };
        let now = chrono::DateTime::parse_from_rfc3339("2026-03-29T08:00:00+02:00");
        let now = now.unwrap().timestamp();
        assert_eq!(hours.begun_now(computer, now - 1), None);
        let begun = hours.begun_now(computer, now).unwrap().of(computer);
        assert_eq!(begun.opens(now), now);
    }
    #[test]
    fn hours_that_were_set_aside_count_again_from_then_on() {
        let hours = Hours {
            windows: vec![window(17, 22)],
            free_until: Some(at(23, 30)),
            ..Hours::default()
        }
        .by_day();
        assert_eq!(hours.opens(at(12, 0)), at(12, 0));
        // The next morning lies after it.
        assert_eq!(hours.opens(at(22, 0)), at(41, 0));
        let hours = Hours {
            free_until: Some(at(12, 0)),
            ..hours
        };
        assert_eq!(hours.opens(at(7, 0)), at(8, 0));
        assert_eq!(hours.opens(at(12, 0)), at(17, 0));
    }
    #[test]
    fn any_choice_is_kept_to_the_day() {
        let kept = |on, windows: &[(i64, i64)]| {
            let windows = windows.iter().map(|&(from, to)| window(from, to));
            let hours = Hours {
                on,
                windows: windows.collect(),
                ..Hours::default()
            }
            .kept_to_the_day();
            assert!(hours.on && hours.windows.iter().all(Window::is_by_day));
            assert_eq!(hours.clone().checked().unwrap(), hours);
            hours.windows
        };
        assert_eq!(kept(false, &[(10, 13)]), [BY_DAY]);
        assert_eq!(kept(true, &[(0, 24)]), [BY_DAY]);
        assert_eq!(kept(true, &[(0, 2), (22, 24)]), [BY_DAY]);
        assert_eq!(
            kept(true, &[(7, 10), (13, 15), (18, 24)]),
            [window(8, 10), window(13, 15), window(18, 22)]
        );
    }
    #[test]
    fn hours_are_chosen_by_day_only() {
        for (from, to, fits) in [
            (8, 22, true),
            (7, 10, false),
            (21, 23, false),
            (0, 24, false),
        ] {
            assert_eq!(window(from, to).is_by_day(), fits);
        }
    }
}
