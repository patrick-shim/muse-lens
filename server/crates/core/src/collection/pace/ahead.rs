//! How far a long list gets at a time. It begins at its top whenever its page was left, so one
//! that is cut off before it shows anything new was read for nothing.
use super::*;
use crate::contracts::pace::ListsAhead;

/// Halfway down a list an app keeps its page through every limit of an hour. The job would start at
/// the top of the list again, and a long one would then never come to its end.
pub const KEEP_PAGE: i64 = 60 * 60;
/// About how long one load of a list takes, with the scrolls before it.
const A_LOAD: i64 = 10;
const A_LOAD_SLOWED: i64 = 35;
/// So far ahead, and so many times at most.
const AHEAD: i64 = 2 * DAY;
const TIMES: usize = 8;
/// A computer that says nothing for so long is not at its list any more.
const SILENT: i64 = 10 * 60;

/// A computer at a long list, which begins at its top again when it is cut off. The others are
/// told how far theirs get without the lists that this one still needs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LongList {
    /// So many more until it shows something new.
    lists: i64,
    until: i64,
}
pub type LongLists = BTreeMap<Uuid, LongList>;

/// The first time from which a list gets so far. When there is none, the first that is nearly as
/// good as the best one, since others who read a little every day would put off the best for ever.
pub fn when_it_fits(ahead: &[ListsAhead], lists: i64) -> Option<ListsAhead> {
    let enough = ahead.iter().find(|time| time.lists >= lists);
    let most = ahead.iter().map(|time| time.lists).max()?;
    let nearly = ahead.iter().find(|time| 4 * time.lists >= 3 * most);
    enough.or(nearly).copied()
}

impl LoginPace {
    pub fn with_long_lists(mut self, long_lists: LongLists) -> Self {
        self.long_lists = long_lists;
        self
    }
    pub fn long_lists(&self) -> &LongLists {
        &self.long_lists
    }
    /// What an app hears before it begins a long list. When it says how many `lists` that needs and
    /// this is the time for them, they are kept from the other computers.
    pub fn tell_ahead(
        &mut self,
        now: i64,
        computer: Uuid,
        gentler: bool,
        lists: Option<i64>,
    ) -> Vec<ListsAhead> {
        // A clock that was set back makes nobody wait longer.
        self.long_lists
            .retain(|_, one| (now + 1..=now + KEEP_PAGE + SILENT).contains(&one.until));
        let ahead: Vec<_> = (self.lists_ahead(now, gentler, computer).into_iter())
            .map(|(from, lists)| ListsAhead {
                in_seconds: from - now,
                lists,
            })
            .collect();
        if let Some(lists) = lists
            && when_it_fits(&ahead, lists).is_some_and(|time| time.in_seconds == 0)
        {
            let until = now + SILENT;
            self.long_lists.insert(computer, LongList { lists, until });
        }
        ahead
    }
    /// A computer asked for something, and may have to wait for it.
    pub(super) fn read_on(&mut self, now: i64, computer: Uuid, wanted: Wanted, wait: Option<Wait>) {
        if !matches!(wanted, Wanted::List | Wanted::Action) {
            return;
        }
        let Some(one) = self.long_lists.get_mut(&computer) else {
            return;
        };
        let waits = wait.map_or(Some(0), |wait| wait.until.map(|until| until - now));
        let stays = waits.is_some_and(|seconds| seconds <= KEEP_PAGE);
        one.until = now + waits.unwrap_or(0) + SILENT;
        if wanted == Wanted::List && wait.is_none() {
            one.lists -= 1;
        }
        // It opens posts only after it left the list.
        if wanted == Wanted::Action || !stays || one.lists <= 0 {
            self.long_lists.remove(&computer);
        }
    }
    /// The times from which a computer may read a list, and how many lists that is without a wait
    /// that would end it. Each is told as if nobody asked until then, but for the computers that
    /// are at a long list now.
    pub fn lists_ahead(&self, now: i64, gentler: bool, computer: Uuid) -> Vec<(i64, i64)> {
        let mut pace = Self {
            asks: Some(computer),
            ..self.clone()
        };
        let others = self.long_lists.iter().filter(|(id, _)| **id != computer);
        let theirs = others.map(|(_, one)| one.lists).sum::<i64>();
        if theirs > 0 {
            count(&mut pace.lists, now, theirs);
        }
        let mut times = Vec::new();
        // Nothing begins in the long rest, also not when little is left of it.
        let rested = pace.rests_until(now).filter(|_| !pace.develops(now));
        let mut from = Some(rested.unwrap_or(now));
        while let Some(start) = from.filter(|start| *start <= now + AHEAD && times.len() < TIMES) {
            let (lists, next) = pace.lists_from(start, gentler);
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
            let asked = (self.asks.unwrap_or_default(), Uuid::nil());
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
