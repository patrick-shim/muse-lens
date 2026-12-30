//! What the name of a backup says: who asked for it, and when.
use chrono::{DateTime, NaiveDateTime, Utc};
use std::collections::HashSet;
use uuid::Uuid;

/// The sets that a program made by itself. Each kind is counted on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Scheduled,
    BeforeChange,
    /// Before a new version of the server is installed.
    BeforeUpdate,
}

impl Kind {
    pub(super) const ALL: [Self; 3] = [Self::Scheduled, Self::BeforeChange, Self::BeforeUpdate];
    pub(super) fn prefix(self, database: &str) -> String {
        match self {
            Self::Scheduled => format!("{database}-scheduled-"),
            Self::BeforeChange => format!("{database}-before-change-"),
            Self::BeforeUpdate => format!("{database}-before-update-"),
        }
    }
    pub(super) fn name(self, database: &str, created_at: DateTime<Utc>) -> String {
        format!(
            "{}{}-{}.dump",
            self.prefix(database),
            created_at.format("%Y%m%dT%H%M%SZ"),
            Uuid::new_v4()
        )
    }
    /// Which `count` of these sets stay, `sets` being all of this kind with the best one first.
    /// Of the daily ones a second set of a day goes before the only one of another: many on one
    /// day do not push out the history.
    pub(super) fn staying<'a>(
        self,
        database: &str,
        sets: impl IntoIterator<Item = &'a str>,
        count: usize,
    ) -> HashSet<&'a str> {
        let start = self.prefix(database).len();
        let mut days = HashSet::new();
        let (first, more): (Vec<_>, Vec<_>) = sets.into_iter().partition(|name| {
            self != Self::Scheduled || days.insert(name.get(start..start + "20260101".len()))
        });
        first.into_iter().chain(more).take(count).collect()
    }
    pub(super) fn of(name: &str, database: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| is_dump(name, &kind.prefix(database)))
    }
}

/// The dump that a file of a set belongs to.
pub(super) fn set_of(name: &str) -> &str {
    name.strip_suffix(".manifest.json")
        .or_else(|| name.strip_suffix(".sha256"))
        .unwrap_or(name)
}

pub(super) fn is_dump(name: &str, prefix: &str) -> bool {
    let Some((timestamp, identity)) = name
        .strip_prefix(prefix)
        .and_then(|tail| tail.strip_suffix(".dump"))
        .and_then(|tail| tail.split_once('-'))
    else {
        return false;
    };
    timestamp.len() == 16
        && NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ").is_ok()
        && Uuid::parse_str(identity).is_ok_and(|value| value.to_string() == identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: Kind, time: &str) -> String {
        let id = Uuid::nil();
        format!("{}{time}Z-{id}.dump", kind.prefix("db_dev"))
    }
    fn stay(kind: Kind, times: &[&str], count: usize) -> Vec<String> {
        let names: Vec<_> = times.iter().map(|time| at(kind, time)).collect();
        let staying = kind.staying("db_dev", names.iter().map(String::as_str), count);
        let mut times = times.to_vec();
        times.retain(|time| staying.contains(at(kind, time).as_str()));
        times.into_iter().map(String::from).collect()
    }

    #[test]
    fn many_sets_of_one_day_leave_the_other_days_alone() {
        let times = [
            "20261230T182000",
            "20261230T090000",
            "20261230T080000",
            "20261229T182000",
            "20261228T182000",
        ];
        let days = ["20261230T182000", "20261229T182000", "20261228T182000"];
        assert_eq!(stay(Kind::Scheduled, &times, 3), days);
        // As many as there is room for, and never fewer than before.
        assert_eq!(stay(Kind::Scheduled, &times, 4).len(), 4);
        assert_eq!(stay(Kind::Scheduled, &times[..3], 2), times[..2]);
        // Of the others the newest count, whatever the day.
        assert_eq!(stay(Kind::BeforeUpdate, &times, 3), times[..3]);
        assert_eq!(stay(Kind::Scheduled, &[], 3), [""; 0]);
    }
}
