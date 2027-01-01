//! What the limits allow at a moment.
use super::*;

/// When every limit allows one more, if not now.
fn limited_until<'a>(
    groups: impl DoubleEndedIterator<Item = &'a (i64, i64)> + Clone,
    limits: &[(i64, i64)],
    now: i64,
) -> Option<i64> {
    limits
        .iter()
        .filter_map(|(span, most)| {
            let mut room = most - 1;
            // From the newest back to the one that has to be over first.
            groups.clone().rev().find_map(|(at, count)| {
                room -= count;
                (room < 0).then(|| free_at(*at, *span))
            })
        })
        .max()
        .filter(|until| *until > now)
}
pub(super) fn count(groups: &mut Counted, now: i64, more: i64) {
    let group = now - now.rem_euclid(GROUP);
    match groups.back_mut() {
        // After the clock was set back the groups no longer start at round times.
        Some((at, count)) if *at + GROUP > now => *count += more,
        _ => groups.push_back((group, more)),
    }
}
/// When a group of actions no longer counts in a span, even if its last action started as
/// late as its permit allows.
pub(super) fn free_at(group: i64, span: i64) -> i64 {
    group + GROUP + PERMIT_SECONDS + span
}

impl LoginPace {
    pub(super) fn look(&self, now: i64, wanted: Wanted, gentler: bool) -> Allowance {
        let factor = self.factor_for(gentler);
        // What is open may go on until the rest begins.
        let least = match wanted {
            Wanted::Action | Wanted::List => LEAST_PERMIT,
            Wanted::Photos | Wanted::Nothing => 0,
        };
        let rest = self
            .work_started_at
            .filter(|start| start + WORK < now + least.max(1) && !self.develops(now))
            .map(|start| Wait {
                reason: WaitReason::Rest,
                // An app gives its work back for a longer wait. It asks once more then.
                until: Some((start + WORK + REST).min(now + REST)),
            });
        // Another list would only wait at its next scroll, so nothing else waits for it.
        let limit = match wanted {
            Wanted::Photos => None,
            Wanted::List => self.next_list(gentler, now),
            Wanted::Action | Wanted::Nothing if self.develops(now) => {
                limited_until(self.actions.iter(), &self.posts_while_developing(), now)
            }
            Wanted::Action | Wanted::Nothing => {
                let limits = self.post_limits(gentler);
                limited_until(self.actions.iter(), &limits[..2], now)
                    .max(self.day_until(gentler, now))
                    .max(self.even_until(gentler, now))
            }
        };
        let limit = limit.map(|until| Wait {
            reason: WaitReason::Limit,
            until: Some(until),
        });
        let slow_down = self.wait_until.map(|until| Wait {
            reason: WaitReason::SlowDown,
            until: Some(until),
        });
        let wait = if self.stopped {
            Some(Wait {
                reason: WaitReason::Stopped,
                until: None,
            })
        } else {
            [limit, rest, slow_down]
                .into_iter()
                .flatten()
                .max_by_key(|wait| wait.until)
        };
        // Nothing begins outside of the owner's hours. The open post is finished.
        let wait = match wait {
            Some(Wait {
                reason,
                until: Some(until),
            }) if wanted != Wanted::Photos || reason != WaitReason::Rest => {
                let opens = self.hours.opens(until);
                Some(Wait {
                    reason: match reason {
                        WaitReason::Rest if opens > until => WaitReason::Limit,
                        reason => reason,
                    },
                    until: Some(opens),
                })
            }
            None if wanted != Wanted::Photos && self.hours.opens(now) > now => Some(Wait {
                reason: WaitReason::Limit,
                until: Some(self.hours.opens(now)),
            }),
            wait => wait,
        };
        Allowance {
            granted: wait.is_none() && wanted != Wanted::Nothing,
            wait,
            rest_at: None,
            factor,
            change: self.change,
            round: self.round,
        }
    }
    /// When the next post is due, if not now. After a pause a few may follow each other at once.
    /// What the owner opened by hand delays it no longer than that.
    /// A group tells its posts apart by [`GROUP`] seconds only, so the last may be that much later.
    fn even_until(&self, gentler: bool, now: i64) -> Option<i64> {
        let (at_once, apart) = self.evenly(gentler);
        let whole = at_once * apart;
        let taken = self.actions.iter().fold(i64::MIN, |taken, (at, count)| {
            (taken.max(*at) + count * apart).min(at + GROUP + whole)
        });
        Some(taken.saturating_sub(whole - apart)).filter(|until| *until > now)
    }
    /// So many posts at once, and then seconds from one to the next. The posts of three hours are
    /// spread over the work in them, so that no limit is reached that ends the work for longer than
    /// the rest after it.
    pub(super) fn evenly(&self, gentler: bool) -> (i64, i64) {
        let [(_, hour), (_, three), _] = self.post_limits(gentler);
        let at_once = (POSTS_AT_ONCE / self.factor_for(gentler)).max(1);
        let one_by_one = (hour.min(three / 3) - at_once).max(1);
        let apart = WORK / one_by_one + i64::from(WORK % one_by_one > 0);
        (at_once, apart.min(KEEP_JOB_WAIT))
    }
    /// When the posts of a day allow one more, if not now.
    pub(super) fn day_until(&self, gentler: bool, now: i64) -> Option<i64> {
        // The owner may set the day aside for some hours. A login that Instagram slowed
        // down keeps it.
        if self.develops(now) || self.factor == 1 && !self.hours.day_counts(now) {
            return None;
        }
        let limits = self.post_limits(gentler);
        limited_until(self.of_the_day(&self.actions, now), &limits[2..], now)
            .max(self.share_used(&self.actions, limits[2].1, now))
            .max(self.chosen_until(limits[2], now))
    }
    /// The same for a chosen profile, which gets no more than its part of what the day, or the
    /// window that is open, allows.
    fn chosen_until(&self, (day, most): (i64, i64), now: i64) -> Option<i64> {
        if !self.for_chosen {
            return None;
        }
        let most = (most * CHOSEN_PERCENT / 100).max(1);
        limited_until(self.of_the_day(&self.of_chosen, now), &[(day, most)], now)
            .max(self.share_used(&self.of_chosen, most, now))
    }
    /// Those that fill a day: all, or the ones since the owner let it begin anew. The group in
    /// which that was counts.
    fn of_the_day<'a>(
        &self,
        groups: &'a Counted,
        now: i64,
    ) -> impl DoubleEndedIterator<Item = &'a (i64, i64)> + Clone + use<'a> {
        let from = self.anew(now);
        groups
            .iter()
            .filter(move |(at, _)| from.is_none_or(|from| at + GROUP > from))
    }
    /// A later time comes from a clock that was set back since, and an earlier one is over.
    fn anew(&self, now: i64) -> Option<i64> {
        self.counted_from
            .filter(|from| (now - DAY..=now).contains(from))
    }
    pub(super) fn counting(&self, now: i64) -> Counting {
        let now = now.max(self.seen_at);
        let sum = |groups| {
            let recent = self
                .of_the_day(groups, now)
                .filter(|(at, _)| now - at < DAY);
            recent.map(|(_, count)| count).sum()
        };
        let a_day = self.post_limits(false)[2].1;
        Counting {
            opened: Opened {
                posts: sum(&self.actions),
                lists: sum(&self.lists),
            },
            posts: self
                .hours
                .share(now, a_day)
                .map_or(a_day, |(.., most)| most),
            from: self.anew(now),
        }
    }
    /// What a [`WaitReason::Limit`] stands for, as long as it lasts: how much of it is left
    /// does not tell. It is the one that the posts wait for longest. None for the limits of an
    /// hour and of three, and for the lists.
    pub fn limited(&self, wait: &Wait, now: i64) -> Option<Limited> {
        let until = wait.until.filter(|_| wait.reason == WaitReason::Limit)?;
        let day = self.day_until(self.speed == Speed::Slow, now);
        // What is due only after the open window waits for the next one.
        let reopens = self.hours.reopens(now).filter(|opens| *opens == until);
        if day.is_some_and(|day| day >= until || reopens == Some(self.hours.opens(day))) {
            let refused = self.lowered().is_some_and(|lowered| lowered.refused);
            return Some(if refused {
                Limited::DayLowered
            } else {
                Limited::Day
            });
        }
        let opens = self.hours.opens(now);
        (reopens.is_some() || opens > now && opens >= until).then_some(Limited::Hours)
    }
    /// The end of the wait after a 429, while it lasts.
    pub fn refused_until(&self, now: i64) -> Option<i64> {
        self.wait_until.filter(|until| *until > now)
    }
    /// What the owner is told of a wait. A limit may last longer than the wait after a 429, but
    /// until that is over the refusal is the reason.
    pub fn told(&self, wait: Wait, now: i64) -> (Wait, Option<Limited>) {
        let limit = self.limited(&wait, now);
        let hidden = wait.reason == WaitReason::Limit && limit != Some(Limited::Hours);
        if hidden && self.refused_until(now).is_some() {
            let reason = WaitReason::SlowDown;
            return (Wait { reason, ..wait }, None);
        }
        (wait, limit)
    }
    /// The end of the open window, when what the day allows until then was opened since
    /// midnight. What an earlier window left is there for the later ones.
    fn share_used(&self, opened: &Counted, a_day: i64, now: i64) -> Option<i64> {
        let (midnight, to, most) = self.hours.share(now, a_day)?;
        let since = self.of_the_day(opened, now);
        let since = since.filter(|(at, _)| *at >= midnight);
        (since.map(|(_, count)| count).sum::<i64>() >= most).then_some(to)
    }
    /// Fewer posts than the chosen speed has, and why.
    pub fn lowered(&self) -> Option<Lowered> {
        let posts_a_day = self.post_limits(self.speed == Speed::Slow)[2].1;
        (posts_a_day < self.speed.posts_a_day()).then_some(Lowered {
            posts_a_day,
            refused: self.floor > 1,
        })
    }
    /// When the next post may be opened, if not now, and the limit that is the reason. A list may
    /// be read before that.
    pub fn posts_from(&self, now: i64) -> Option<(i64, Option<Limited>)> {
        let wait = self.look(now, Wanted::Action, self.speed == Speed::Slow);
        let wait = wait.wait?;
        Some((wait.until?, self.limited(&wait, now)))
    }
    pub(super) fn factor_for(&self, gentler: bool) -> i64 {
        self.times(gentler || self.speed == Speed::Slow)
    }
    pub(super) fn times(&self, slower: bool) -> i64 {
        let times = if slower { SLOW_FACTOR } else { 1 };
        (self.factor * times).min(FACTOR_MOST)
    }
    /// What the chosen speed allows, divided while Instagram is asked more gently. An app that
    /// was set to be gentler gets the slow one.
    pub(super) fn post_limits(&self, gentler: bool) -> Limits {
        let stage = self.stage(gentler);
        stage
            .posts
            .map(|(span, most)| (span, (most / self.factor).max(1)))
    }
    fn stage(&self, gentler: bool) -> Stage {
        if gentler { Speed::Slow } else { self.speed }.stage()
    }
    /// When the list may be read on, if not now. The factor makes the rows shorter and the
    /// rests longer. A row goes on over a shorter rest, also one that was long enough before
    /// the factor rose. After the clock was set back, a group may start before the rest ended
    /// and hold only what came after it.
    fn next_list(&self, gentler: bool, now: i64) -> Option<i64> {
        if self.develops(now) {
            return limited_until(self.lists.iter(), &self.lists_while_developing(), now);
        }
        let factor = self.factor_for(gentler);
        let stage = self.stage(gentler);
        let in_a_row = stage.lists_in_a_row / self.factor;
        let rested = |group: i64| group + GROUP + LIST_REST * factor;
        let mut row = 0;
        let mut last = None;
        for (at, count) in &self.lists {
            if last.is_some_and(|last| rested(last) < *at + GROUP) {
                row = 0;
            }
            row += count;
            last = Some(*at);
        }
        let rest = last.filter(|_| row >= in_a_row).map(rested);
        let day = [(DAY, stage.lists_a_day / self.factor)];
        rest.max(limited_until(self.of_the_day(&self.lists, now), &day, now))
            .filter(|until| *until > now)
    }
}
