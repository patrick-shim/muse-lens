//! The limits that hold at a moment. They are put together here only, from the speed, the slow
//! factor and developer mode. Everything else reads them.
use super::*;

/// How the lists are limited.
pub(super) struct Lists {
    /// So many in a row, and then so many seconds without one. Only when the work is spread.
    pub in_a_row: i64,
    pub rest: i64,
    /// Seconds, and how many lists in them.
    pub most: (i64, i64),
}
pub(super) struct Limits {
    /// Posts in an hour, in three and in a day.
    pub posts: Spans,
    pub lists: Lists,
    /// The work is spread over the day: its posts are limited, one post follows another evenly, and
    /// there are rests. Developer mode sets all of that aside.
    pub spread: bool,
}

impl LoginPace {
    pub(super) fn limits(&self, gentler: bool, now: i64) -> Limits {
        let stage = self.stage(gentler);
        let mut limits = Limits {
            posts: self.post_limits(gentler),
            lists: Lists {
                in_a_row: stage.lists_in_a_row / self.factor,
                rest: LIST_REST * self.factor_for(gentler),
                most: (DAY, stage.lists_a_day / self.factor),
            },
            spread: !self.develops(now),
        };
        if !limits.spread {
            let [hour, three] = self.posts_while_developing();
            limits.posts[..2].copy_from_slice(&[hour, three]);
            limits.lists.most = self.lists_while_developing();
        }
        limits
    }
    /// What the chosen speed allows, divided while Instagram is asked more gently. An app that
    /// was set to be gentler gets the slow one.
    pub(super) fn post_limits(&self, gentler: bool) -> Spans {
        let stage = self.stage(gentler);
        stage
            .posts
            .map(|(span, most)| (span, (most / self.factor).max(1)))
    }
    fn stage(&self, gentler: bool) -> Stage {
        if gentler { Speed::Slow } else { self.speed }.stage()
    }
}
