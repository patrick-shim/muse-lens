//! The server draws five profiles for each computer, at random from all that are registered and
//! on. A computer collects from them one at a time. When each of the five had its turn, it gets
//! the next five, without the last ones. No profile is at two computers.
//!
//! Nothing here rests or counts: the pace does. A turn is over when the long rest of its computer
//! began since, when a job of its profile ended that this computer worked on in the turn, or when
//! the app says that the profile cannot be had. The first two are read from what is there, so
//! nothing has to be told twice and nothing is lost with an app that broke down. The night, a
//! 429, a lost network, a full disk, a crash and Stop leave no such trace, so the turn goes on
//! after them. Neither does a job that the server ended for another reason: one that never began,
//! one of another computer, or one that this computer left behind in an earlier turn.
//!
//! No clock and no chance in here: the time and a seed come with each question.
use crate::{
    Result,
    contracts::rota::{RotaAfter, RotaAsk, RotaBecame, RotaNext, RotaState, RotaWhy},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// So many profiles a computer has at a time.
pub const FIVE: usize = 5;
/// A computer that did not ask for so long keeps nothing from the others, and work that it began
/// and did not touch for so long, without asking either, is no longer its own. The night, a wait
/// of a day after a 429 and a pause of two days are shorter.
pub const GONE: i64 = super::chosen::LATE;
/// A computer for which nothing is free asks again after so long.
pub const AGAIN: i64 = 600;
/// A profile of which a visit found nothing to collect, or that could not be had, is not drawn again
/// for so long. Else few profiles would be looked at all day long. One that was looked at in the
/// evening is there again in the morning.
pub const NOTHING_NEW: i64 = 11 * 60 * 60;

pub type Why = RotaWhy;

/// The profile that a computer is at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub profile: i64,
    /// Counted over all computers and never given twice, so that an app can say which turn it
    /// means.
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub since: i64,
    /// The job of this profile that this computer had ended last when the turn began. Only
    /// another one ends the turn.
    #[serde(default)]
    pub job: Option<Uuid>,
    /// When the long rest began that this computer was known to have when the turn began.
    #[serde(default)]
    pub rest: Option<i64>,
}

/// What one computer has. Times are seconds of the database's clock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Five {
    /// In the order of their turns.
    #[serde(default)]
    pub profiles: Vec<i64>,
    /// Those of them whose turn is over.
    #[serde(default)]
    pub had: BTreeSet<i64>,
    /// Those that were put behind the others since a turn last came to its end.
    #[serde(default)]
    pub put_back: BTreeSet<i64>,
    /// The five before these.
    #[serde(default)]
    pub last: Vec<i64>,
    #[serde(default)]
    pub turn: Option<Turn>,
    /// Why the turn before that one ended. A reason that a later server wrote is passed over.
    #[serde(default, deserialize_with = "known")]
    pub before: Option<Why>,
    /// When this computer asked last.
    #[serde(default)]
    pub asked: i64,
}
fn known<'a, D: Deserializer<'a>>(stored: D) -> std::result::Result<Option<Why>, D::Error> {
    let stored = Option::<serde_json::Value>::deserialize(stored)?;
    Ok(stored.and_then(|why| serde_json::from_value(why).ok()))
}
impl Five {
    pub fn silent(&self, now: i64) -> bool {
        now - self.asked >= GONE
    }
    /// The next of them whose turn is not over.
    fn next(&self) -> Option<i64> {
        let mut left = self.profiles.iter().filter(|id| !self.had.contains(id));
        left.next().copied()
    }
}

/// The one record of all computers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rota {
    #[serde(default)]
    pub on: bool,
    /// When it was turned on or off last.
    #[serde(default)]
    pub since: i64,
    #[serde(default)]
    pub computers: BTreeMap<Uuid, Five>,
    /// When the last turn of each profile ended, at whichever computer.
    #[serde(default)]
    pub ended: BTreeMap<i64, i64>,
    /// When a turn of these found nothing to collect.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub empty: BTreeMap<i64, i64>,
    /// The number of the last turn that began anywhere. A computer that was removed and came
    /// back goes on from here.
    #[serde(default)]
    pub turns: u64,
}

/// Work on a profile that was begun and is not over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub computer: Uuid,
    /// When that computer last worked on it.
    pub worked: i64,
}
/// A job that ended, and whose last run was of the computer that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub job: Uuid,
    /// When this computer last worked on it.
    pub worked: i64,
    /// Its profile was looked through, and no post was collected.
    pub nothing: bool,
}

/// What is there when a computer asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub now: i64,
    /// Every registered profile that is neither switched off, put away nor deleted, with the
    /// work on it that is begun.
    pub profiles: BTreeMap<i64, Option<Work>>,
    /// The computers that are connected.
    pub computers: BTreeSet<Uuid>,
    /// What the owners of other computers picked there to be collected from now.
    pub picked: BTreeSet<i64>,
    /// Of the profiles that the computer that asks has or had last: the job of each that it
    /// worked on last and that ended.
    pub ended: BTreeMap<i64, Ended>,
    /// When the last long rest of the computer that asks began, while the pace remembers it.
    pub rest: Option<i64>,
}

/// What a question changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Step {
    /// The turn that was there is over.
    pub ended: Option<Why>,
    /// So many were drawn as the next five.
    pub drawn: Option<usize>,
    /// Another turn began.
    pub began: bool,
}

impl Turn {
    /// The long rest ends it only when `computer` worked on its profile within the turn. Else other
    /// posts filled the fifty, as those of a profile that the owner chose, and its turn is to come.
    fn over(&self, computer: Uuid, facts: &Facts) -> Option<Why> {
        let worked = |ended: &&Ended| Some(ended.job) != self.job && ended.worked >= self.since;
        if facts.ended.get(&self.profile).filter(worked).is_some() {
            return Some(Why::Job);
        }
        let rested = |began: i64| Some(began) != self.rest && began >= self.since;
        let begun = facts.profiles.get(&self.profile).and_then(Option::as_ref);
        let at_it = |work: &Work| work.computer == computer && work.worked >= self.since;
        (facts.rest.is_some_and(rested) && begun.is_some_and(at_it)).then_some(Why::Rest)
    }
}

impl Rota {
    /// Gives back whether that changed anything.
    pub fn switch(&mut self, on: bool, now: i64) -> bool {
        let changed = self.on != on;
        if changed {
            (self.on, self.since) = (on, now);
            // What happened while nobody drew ends no turn, and each has its turn from now.
            self.computers
                .values_mut()
                .for_each(|five| five.turn = None);
        }
        changed
    }

    /// The profiles of all computers that still ask, without those of `but`, each with its
    /// computer. A run of all leaves them out, and no other computer is given one of them.
    pub fn held(&self, but: Option<Uuid>, now: i64) -> BTreeMap<i64, Uuid> {
        let others = self.computers.iter().filter(|(id, _)| Some(**id) != but);
        let asking = others.filter(|(_, five)| !five.silent(now));
        let mut held = BTreeMap::new();
        for (id, five) in asking {
            held.extend(five.profiles.iter().map(|one| (*one, *id)));
        }
        held
    }

    /// Nobody else has begun it and still works on it or asks. A claim by another computer would
    /// throw that one's place in the list away.
    fn free_for(&self, computer: Uuid, profile: i64, facts: &Facts) -> bool {
        let theirs = |work: &Work| {
            let asked = self.computers.get(&work.computer).map(|five| five.asked);
            let last = asked.map_or(work.worked, |asked| asked.max(work.worked));
            work.computer != computer
                && facts.computers.contains(&work.computer)
                && facts.now - last < GONE
        };
        let known = facts.profiles.get(&profile);
        known.is_some_and(|work| !work.as_ref().is_some_and(theirs))
    }

    /// Forgets the computers that were removed and the profiles that are not on, and moves with
    /// a clock that was set back.
    fn settle(&mut self, facts: &Facts) {
        let now = facts.now;
        self.computers.retain(|id, _| facts.computers.contains(id));
        for five in self.computers.values_mut() {
            five.asked = five.asked.min(now);
            if let Some(turn) = &mut five.turn {
                turn.since = turn.since.min(now);
            }
        }
        self.ended.retain(|id, at| {
            *at = (*at).min(now);
            facts.profiles.contains_key(id)
        });
        self.empty.retain(|id, at| {
            *at = (*at).min(now);
            facts.profiles.contains_key(id) && now - *at < NOTHING_NEW
        });
    }

    /// What `computer` collects from now: its turn while that lasts, else the next of its five,
    /// else the first of five that are drawn now. The same question once more changes nothing
    /// and finds the same turn.
    pub fn next(
        &mut self,
        computer: Uuid,
        after: Option<&RotaAfter>,
        facts: &Facts,
        seed: u64,
    ) -> Step {
        let now = facts.now;
        let mut step = Step::default();
        self.settle(facts);
        let others = self.held(Some(computer), now);
        let mut mine = self.computers.remove(&computer).unwrap_or_default();
        mine.asked = now;
        // What was switched off or deleted meanwhile, and what another one got while this one
        // was silent for long, is not taken back.
        let free = |id: &i64| self.free_for(computer, *id, facts) && !others.contains_key(id);
        mine.profiles.retain(free);
        self.shares(&mut mine, computer, facts);
        let kept = |id: &i64| mine.profiles.contains(id);
        mine.had.retain(kept);
        mine.put_back.retain(kept);
        let mut over = match &mine.turn {
            Some(turn) if !kept(&turn.profile) => Some(Why::Away),
            Some(turn) => turn.over(computer, facts),
            None => None,
        };
        if let (None, Some(turn), Some(after)) = (over, &mine.turn, after)
            && after.turn == turn.number
        {
            over = match after.became {
                RotaBecame::Unavailable => Some(Why::Unavailable),
                // One pass through the others, and then it waits where it is.
                RotaBecame::Lists => {
                    let others = |id: &i64| *id != turn.profile && !mine.had.contains(id);
                    let fresh = |id: &i64| others(id) && !mine.put_back.contains(id);
                    (mine.profiles.iter().any(fresh)).then_some(Why::Lists)
                }
            };
        }
        if let Some(why) = over
            && let Some(turn) = mine.turn.take()
        {
            step.ended = Some(why);
            mine.before = Some(why);
            match why {
                Why::Lists => {
                    mine.profiles.retain(|id| *id != turn.profile);
                    mine.profiles.push(turn.profile);
                    mine.put_back.insert(turn.profile);
                }
                Why::Away => {}
                Why::Rest | Why::Job | Why::Unavailable => {
                    mine.had.insert(turn.profile);
                    mine.put_back.clear();
                    self.ended.insert(turn.profile, now);
                    let job = facts.ended.get(&turn.profile);
                    let nothing = why == Why::Job && job.is_some_and(|job| job.nothing);
                    if nothing || why == Why::Unavailable {
                        self.empty.insert(turn.profile, now);
                    }
                }
            }
        }
        if let Some(turn) = &mut mine.turn {
            // A rest that did not end it does not do so later either, once its work began.
            turn.rest = facts.rest.or(turn.rest);
        } else {
            if mine.next().is_none() {
                if !mine.profiles.is_empty() {
                    mine.last = std::mem::take(&mut mine.profiles);
                }
                mine.had.clear();
                mine.put_back.clear();
                mine.profiles = self.draw(computer, &mine.last, facts, seed);
                step.drawn = Some(mine.profiles.len());
            }
            if let Some(profile) = mine.next() {
                self.turns += 1;
                mine.turn = Some(Turn {
                    profile,
                    number: self.turns,
                    since: now,
                    job: facts.ended.get(&profile).map(|ended| ended.job),
                    rest: facts.rest,
                });
                step.began = true;
            }
        }
        self.computers.insert(computer, mine);
        step
    }

    /// As many as one computer gets while `others` ask, too.
    fn part(facts: &Facts, others: usize) -> usize {
        facts.profiles.len().div_ceil(others + 1).clamp(1, FIVE)
    }

    /// While another computer that asks has none, this one gives up what is more than its part:
    /// those whose turn is still to come and whose work it did not begin. It keeps its turn.
    fn shares(&self, mine: &mut Five, computer: Uuid, facts: &Facts) {
        let asking = || {
            self.computers
                .values()
                .filter(|five| !five.silent(facts.now))
        };
        if !asking().any(|five| five.profiles.is_empty()) {
            return;
        }
        let at = mine.turn.as_ref().map(|turn| turn.profile);
        let begun = |id: &i64| {
            let work = facts.profiles.get(id).and_then(Option::as_ref);
            work.is_some_and(|work| work.computer == computer)
        };
        let to_come = |id: &&i64| !mine.had.contains(id);
        let mut more = mine.profiles.iter().filter(to_come).count();
        more = more.saturating_sub(Self::part(facts, asking().count()));
        let mut kept = Vec::new();
        for id in mine.profiles.iter().rev() {
            if more > 0 && Some(*id) != at && !mine.had.contains(id) && !begun(id) {
                more -= 1;
            } else {
                kept.push(*id);
            }
        }
        kept.reverse();
        mine.profiles = kept;
    }

    /// The next five of `computer`, which is not among `self.computers` meanwhile. The profile
    /// that waited longest since its last turn is always one of them, so none waits for ever.
    /// The others are taken at random from those that waited longest, and the order of the
    /// turns is random. With few profiles each computer that asks gets its part of them.
    fn draw(&self, computer: Uuid, last: &[i64], facts: &Facts, seed: u64) -> Vec<i64> {
        let now = facts.now;
        let others = self.held(None, now);
        let asking = self.computers.values().filter(|five| !five.silent(now));
        let most = Self::part(facts, asking.count());
        let free = |id: &&i64| {
            self.free_for(computer, **id, facts)
                && !others.contains_key(id)
                && !facts.picked.contains(id)
                && !self.empty.contains_key(id)
        };
        let mut free: Vec<i64> = facts.profiles.keys().filter(free).copied().collect();
        let waited = |id: &i64| self.ended.get(id).copied().unwrap_or(i64::MIN);
        let before = |id: &i64| last.contains(id);
        // Those of the last five come only when there are too few others.
        free.sort_by_key(|id| (before(id), waited(id), mixed(seed, *id)));
        let new = free.iter().filter(|id| !before(id)).count();
        let (new, old) = free.split_at(new);
        let mut near: Vec<i64> = new.iter().take(2 * most).copied().collect();
        let mut drawn: Vec<i64> = near.drain(..near.len().min(1)).collect();
        near.sort_by_key(|id| mixed(seed ^ 1, *id));
        drawn.extend(near.into_iter().take(most - drawn.len()));
        let missing = most - drawn.len();
        drawn.extend(old.iter().take(missing));
        drawn.sort_by_key(|id| mixed(seed ^ 2, *id));
        drawn
    }
}

/// A number that depends on both in no simple way (SplitMix64).
fn mixed(seed: u64, id: i64) -> u64 {
    let mut number = seed ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    number = number.wrapping_add(0x9E37_79B9_7F4A_7C15);
    number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    number ^ (number >> 31)
}

#[async_trait::async_trait]
pub trait RotaStore: Send + Sync {
    /// What this computer collects from now.
    async fn next(&self, computer: Uuid, ask: &RotaAsk) -> Result<RotaNext>;
    async fn state(&self) -> Result<RotaState>;
    /// Turns it on or off. `by`: who did.
    async fn switch(&self, on: bool, by: &str) -> Result<RotaState>;
}

#[cfg(test)]
mod tests;
