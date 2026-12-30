//! The clock on the wall of the owner. The hours of collecting, the turns of the schedules and
//! the photos of today are counted by it, whatever the clock of the computer says.
use crate::{Error, Result};
use chrono::{DateTime, Offset, TimeZone, Utc};
use chrono_tz::{Asia::Seoul, Tz};
use std::sync::LazyLock;

/// The setting of the server.
pub const NAME: &str = "MUSELENS_TIME_ZONE";
/// Of servers from before the setting.
const BEFORE: Tz = Seoul;

static HERE: LazyLock<Zone> = LazyLock::new(|| {
    let set = std::env::var(NAME).unwrap_or_default();
    Zone::named(&set).unwrap_or(Zone(BEFORE))
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zone(pub Tz);

/// The one of this server. [`checked`] refuses a wrong one at the start.
pub fn here() -> Zone {
    *HERE
}
/// Without a value it is the one from before.
pub fn checked(value: Option<&str>) -> Result<()> {
    match value.unwrap_or_default() {
        "" => Ok(()),
        name => Zone::named(name).map(drop),
    }
}

impl Zone {
    pub fn named(name: &str) -> Result<Self> {
        name.parse()
            .map(Self)
            .map_err(|_| Error::invalid("There is no such time zone. Name it like Asia/Seoul."))
    }
    /// Its name has letters, digits and `/_+-` only.
    pub fn name(self) -> &'static str {
        self.0.name()
    }
    /// What the clock shows then, in seconds that begin at a midnight of it.
    pub(crate) fn wall(self, at: i64) -> i64 {
        let time = DateTime::<Utc>::from_timestamp(at, 0).unwrap_or_default();
        let offset = self.0.offset_from_utc_datetime(&time.naive_utc());
        at + i64::from(offset.fix().local_minus_utc())
    }
    /// When the clock shows this: the first time where it does so twice, and an hour later
    /// where summer time leaves it out.
    pub(crate) fn when(self, wall: i64) -> i64 {
        let read = DateTime::<Utc>::from_timestamp(wall, 0).unwrap_or_default();
        let found = self.0.from_local_datetime(&read.naive_utc());
        found.earliest().map_or_else(
            || wall - (self.wall(wall - 86_400) - (wall - 86_400)),
            |time| time.timestamp(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        DateTime::parse_from_rfc3339(text).unwrap().timestamp()
    }

    #[test]
    fn a_clock_with_summer_time_is_read_as_it_hangs_there() {
        let berlin = Zone::named("Europe/Berlin").unwrap();
        for (time, shown) in [
            ("2026-03-29T01:59:00+01:00", "2026-03-29T01:59:00Z"),
            ("2026-03-29T03:00:00+02:00", "2026-03-29T03:00:00Z"),
            ("2026-10-25T10:00:00+01:00", "2026-10-25T10:00:00Z"),
        ] {
            assert_eq!(berlin.wall(at(time)), at(shown));
            assert_eq!(berlin.when(at(shown)), at(time));
        }
        // 02:30 is left out, and comes twice in autumn.
        let left_out = berlin.when(at("2026-03-29T02:30:00Z"));
        assert_eq!(left_out, at("2026-03-29T03:30:00+02:00"));
        let twice = berlin.when(at("2026-10-25T02:30:00Z"));
        assert_eq!(twice, at("2026-10-25T02:30:00+02:00"));
    }

    #[test]
    fn a_wrong_name_is_refused_and_none_is_the_one_from_before() {
        assert!(checked(Some("Mars/Olympus")).is_err());
        assert!(checked(None).is_ok() && checked(Some("")).is_ok());
        assert_eq!(here().name(), "Asia/Seoul");
    }
}
