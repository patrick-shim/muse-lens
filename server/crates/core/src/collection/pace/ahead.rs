//! How far a long list gets at a time. It begins at its top whenever its page was left, so one
//! that is cut off before it shows anything new was read for nothing.
use super::*;

/// An app keeps the page of a list during a wait up to this long.
const KEEP_PAGE: i64 = 60 * 60;
/// About how long one load of a list takes, with the scrolls before it.
const A_LOAD: i64 = 10;
const A_LOAD_SLOWED: i64 = 35;
/// So far ahead, and so many times at most.
const AHEAD: i64 = 2 * DAY;
const TIMES: usize = 8;

impl LoginPace {
    /// The times from which a list may be read, and how many lists that is without a wait that
    /// would end it. Each is told as if nothing else asked until then.
    pub fn lists_ahead(&self, now: i64, gentler: bool) -> Vec<(i64, i64)> {
        let mut times = Vec::new();
        let mut from = Some(now);
        while let Some(start) = from.filter(|start| *start <= now + AHEAD && times.len() < TIMES) {
            let (lists, next) = self.lists_from(start, gentler);
            if lists > 0 {
                times.push((start, lists));
            }
            from = next;
        }
        times
    }
    /// The lists until the first long wait, and when that is over.
    fn lists_from(&self, start: i64, gentler: bool) -> (i64, Option<i64>) {
        let mut pace = self.clone();
        let (mut now, mut lists) = (start, 0);
        while lists < LISTS_A_DAY {
            let asked = (Uuid::nil(), Uuid::nil());
            let answer = pace.ask(now, asked, Wanted::List, gentler, Report::default());
            match answer.wait {
                None => {
                    lists += 1;
                    now += if answer.factor > 1 {
                        A_LOAD_SLOWED
                    } else {
                        A_LOAD
                    };
                }
                Some(Wait {
                    until: Some(until), ..
                }) if until - now <= KEEP_PAGE => now = until.max(now + 1),
                Some(wait) => return (lists, wait.until),
            }
        }
        (lists, None)
    }
}
