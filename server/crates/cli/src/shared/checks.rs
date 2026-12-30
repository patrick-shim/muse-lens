//! What a report looks at, for the app and for the server: each thing with whether it is well, and
//! the errors that the programs wrote down.
use crate::shared::show;
use chrono::{DateTime, TimeDelta, Utc};
use muselens_core::base::security::for_report;
use muselens_language::say;
use muselens_logs::{Entry, Level, Query};
use serde_json::{Value, json};
use std::{fmt::Write as _, path::Path};

/// How many records of each program are read.
const RECORDS: usize = 3000;
/// How many kinds of errors are named.
const NAMED: usize = 5;

/// One thing that was looked at. `well` is left out where nobody can know.
pub(crate) struct Check {
    pub name: &'static str,
    pub well: Option<bool>,
    pub text: String,
}

impl Check {
    pub fn new(name: &'static str, well: Option<bool>, text: impl Into<String>) -> Self {
        let text = text.into();
        Self { name, well, text }
    }
    fn line(&self) -> String {
        let mark = match self.well {
            Some(true) => say!("OK"),
            Some(false) => say!("Needs a look"),
            None => say!("Unknown"),
        };
        format!("[{mark}] {}: {}", self.name, self.text)
    }
}

pub(crate) fn summary(checks: &[Check]) -> String {
    let lines: Vec<String> = checks.iter().map(Check::line).collect();
    lines.join("\n")
}

pub(crate) fn facts(checks: &[Check]) -> Vec<Value> {
    checks
        .iter()
        .map(|check| json!({"name": check.name, "well": check.well, "text": check.text}))
        .collect()
}

/// The records of the programs, and what is to say of the errors in them.
pub(crate) fn records(folder: &Path) -> (Vec<Entry>, Check) {
    match read(folder) {
        Ok(found) => {
            let errors = errors(&found);
            (found, errors)
        }
        Err(error) => {
            let why = say!(
                "The records could not be read: {why}",
                why = crate::shared::show::why(&error)
            );
            (Vec::new(), Check::new(say!("Recent errors"), None, why))
        }
    }
}

/// The errors of the last day, each kind once with how often and when it came last.
fn errors(records: &[Entry]) -> Check {
    let since = Utc::now() - TimeDelta::days(1);
    let mut kinds: Vec<(String, usize, DateTime<Utc>)> = Vec::new();
    let recent = records
        .iter()
        .filter(|entry| entry.level >= Level::Error && entry.time >= since);
    for entry in recent {
        let what = ["code", "message"]
            .iter()
            .filter_map(|name| entry.fields[*name].as_str())
            .map(|words| show::clean(words).chars().take(160).collect::<String>())
            .collect::<Vec<_>>()
            .join(" ");
        let what = format!("{} {what}", entry.source);
        match kinds.iter_mut().find(|(known, ..)| *known == what) {
            Some((_, times, last)) => (*times, *last) = (*times + 1, entry.time),
            None => kinds.push((what, 1, entry.time)),
        }
    }
    if kinds.is_empty() {
        return Check::new(say!("Recent errors"), Some(true), say!("None in 24 hours"));
    }
    kinds.sort_by_key(|(.., last)| std::cmp::Reverse(*last));
    let times: usize = kinds.iter().map(|(_, times, _)| times).sum();
    let mut words = say!(
        "{count} time in 24 hours|{count} times in 24 hours",
        count = times
    );
    for (what, times, last) in kinds.iter().take(NAMED) {
        let _ = write!(
            words,
            "\n    {}",
            say!(
                "{when}  {what} ({count} time)|{when}  {what} ({count} times)",
                when = show::when(*last),
                what,
                count = times
            )
        );
    }
    if kinds.len() > NAMED {
        let _ = write!(
            words,
            "\n    {}",
            say!(
                "and {count} other kind|and {count} other kinds",
                count = kinds.len() - NAMED
            )
        );
    }
    Check::new(say!("Recent errors"), Some(false), words)
}

/// What the programs of a folder wrote down, already without secrets.
fn read(folder: &Path) -> std::io::Result<Vec<Entry>> {
    let query = Query {
        since: None,
        level: Level::Info,
        source: None,
        job: None,
        text: None,
        last: RECORDS,
    };
    let mut records = muselens_logs::read(folder, &query)?;
    for entry in &mut records {
        entry.fields = for_report(&entry.fields);
    }
    Ok(records)
}
