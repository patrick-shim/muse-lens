//! That the database answers but takes no changes. Reading goes on then, so nothing else tells it.
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Its disk is full.
    Full,
    /// It recovers, stands by, or was told to.
    ReadOnly,
}
impl Refusal {
    fn of(sqlstate: &str) -> Option<Self> {
        match sqlstate {
            "53100" => Some(Self::Full),
            "25006" => Some(Self::ReadOnly),
            _ => None,
        }
    }
}

/// Longer than the pause between two attempts of an app that waits for the database.
const STANDS_FOR: Duration = Duration::from_secs(5 * 60);

/// Of the whole program: there is one database, and every failure of it passes through one place.
static LAST: Mutex<Option<(Refusal, Instant)>> = Mutex::new(None);

pub(crate) fn note(sqlstate: &str) {
    if let Some(refusal) = Refusal::of(sqlstate) {
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((refusal, Instant::now()));
    }
}
/// Why the database took no change just now, if it was asked for one.
pub fn lately() -> Option<Refusal> {
    let last = *LAST.lock().unwrap_or_else(PoisonError::into_inner);
    still(last, Instant::now())
}
fn still(last: Option<(Refusal, Instant)>, now: Instant) -> Option<Refusal> {
    last.filter(|&(_, at)| now.duration_since(at) < STANDS_FOR)
        .map(|(refusal, _)| refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_database_that_answers_refuses() {
        assert_eq!(Refusal::of("53100"), Some(Refusal::Full));
        assert_eq!(Refusal::of("25006"), Some(Refusal::ReadOnly));
        for other in ["08006", "57P03", "53300", "none"] {
            assert_eq!(Refusal::of(other), None, "{other}");
        }
    }
    #[test]
    fn a_refusal_ends_by_itself() {
        let at = Instant::now();
        let last = Some((Refusal::Full, at));
        assert_eq!(still(None, at), None);
        assert_eq!(still(last, at + STANDS_FOR / 2), Some(Refusal::Full));
        assert_eq!(still(last, at + STANDS_FOR), None);
    }
}
