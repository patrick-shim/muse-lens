//! Which profile of a run comes first.
use super::*;

/// One profile of a new run over all profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunProfile<Time> {
    pub id: i64,
    /// The owner's choice.
    pub priority: ProfilePriority,
    /// Its first complete pass, or another one that is owed.
    pub needs_complete_pass: bool,
    pub last_checked_at: Option<Time>,
}
/// The higher priority first. Within one priority those that need only new posts first, the
/// longest unchecked one first, and complete passes last. Equal ones keep their order.
pub fn run_order<Time: Ord>(mut profiles: Vec<RunProfile<Time>>) -> Vec<i64> {
    profiles.sort_by(|a, b| {
        b.priority.cmp(&a.priority).then_with(|| {
            (a.needs_complete_pass, &a.last_checked_at)
                .cmp(&(b.needs_complete_pass, &b.last_checked_at))
        })
    });
    profiles.into_iter().map(|profile| profile.id).collect()
}
