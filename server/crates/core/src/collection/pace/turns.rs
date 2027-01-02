//! Whose turn it is when several computers wait for the next post. All of them are told the same
//! time and come at the same second, so the one with the quickest way to the server would have
//! every post. It gives way to who had none for longer, and nothing is opened sooner by it.
use super::*;

/// So long a post is kept for the computer that is due, which comes within a second or two. One
/// that went away delays the others once by this.
const KEPT_FOR: i64 = 10;

impl LoginPace {
    /// Until when the computer that asks now leaves the next post to one that waits for it too.
    pub(super) fn gives_way(&self, now: i64) -> Option<Wait> {
        let (slices, asks) = (self.slices.as_ref()?, self.asks?);
        let had = |computer: &Uuid| slices.get(computer).map(Slice::last);
        let mine = (had(&asks), asks);
        let due = self.computers.iter().filter_map(|(id, other)| {
            let wait = other.wait.as_ref()?;
            let until = wait
                .until
                .filter(|_| wait.reason == WaitReason::Limit && (had(id), *id) < mine)?;
            (until - KEPT_FOR..until + KEPT_FOR)
                .contains(&now)
                .then_some(until + KEPT_FOR)
        });
        due.max().map(|until| Wait {
            reason: WaitReason::Limit,
            until: Some(until),
        })
    }
}
