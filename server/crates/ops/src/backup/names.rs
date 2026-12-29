//! What the name of a backup says: who asked for it, and when.
use chrono::{DateTime, NaiveDateTime, Utc};
use uuid::Uuid;

/// The sets that a program made by itself. Each kind is counted on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Scheduled,
    BeforeChange,
}

impl Kind {
    pub(super) const ALL: [Self; 2] = [Self::Scheduled, Self::BeforeChange];
    pub(super) fn prefix(self, database: &str) -> String {
        match self {
            Self::Scheduled => format!("{database}-scheduled-"),
            Self::BeforeChange => format!("{database}-before-change-"),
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

pub(super) fn is_scheduled_dump(name: &str, database: &str) -> bool {
    Kind::of(name, database) == Some(Kind::Scheduled)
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
