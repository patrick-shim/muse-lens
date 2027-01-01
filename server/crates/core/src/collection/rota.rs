//! The server draws five profiles for each computer, at random from all that are registered and
//! on. A computer collects from them one at a time. When each of the five had its turn, it gets
//! the next five, without the last ones. No profile is at two computers.
//!
//! Nothing here rests or counts: the pace does. A turn is over when the long rest of its computer
//! began since, when a job of its profile ended since, or when the app says that the profile
//! cannot be had. The first two are read from what is there, whoever did it, so nothing has to be
//! told twice and nothing is lost with an app that broke down. The night, a 429, a lost network, a
//! full disk, a crash and Stop leave no such trace, so the turn goes on after them.
//!
//! No clock and no chance in here: the time and a seed come with each question.
use crate::{
    Result,
    contracts::rota::{RotaAfter, RotaAsk, RotaBecame, RotaNext, RotaState},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// So many profiles a computer has at a time.
pub const FIVE: usize = 5;
/// A computer that did not ask for so long keeps nothing from the others, and the work that one
/// began which was not heard of for so long is no longer its own.
pub const GONE: i64 = super::chosen::LATE;

/// The profile that a computer is at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub profile: i64,
    /// Counted for each computer, so that an app can say which turn it means.
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub since: i64,
    /// The job of this profile that had ended last when the turn began. Another one: a job
    /// ended since.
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
    /// The number of the last turn that began here.
    #[serde(default)]
    pub turns: u64,
    /// When this computer asked last.
    #[serde(default)]
    pub asked: i64,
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
}

/// What the library knows of a profile that is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Profile {
    /// The job of it that ended last, if any did.
    pub ended: Option<Uuid>,
    /// The computer whose work on it was begun and is not over.
    pub open: Option<Uuid>,
}

/// What is there when a computer asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub now: i64,
    /// Every registered profile that is neither switched off, put away nor deleted.
    pub profiles: BTreeMap<i64, Profile>,
    /// The computers that are connected, and when each was heard of last.
    pub computers: BTreeMap<Uuid, i64>,
    /// When the long rest of the computer that asks began, while the pace remembers it.
    pub rest: Option<i64>,
}
impl Facts {
    /// Nobody else has begun it. A claim by another computer would throw that one's place in the
    /// list away.
    fn free_for(&self, computer: Uuid, profile: i64) -> bool {
        let there = |other: &Uuid| {
            let heard = self.computers.get(other);
            heard.is_some_and(|heard| self.now - heard < GONE)
        };
        let begun = |other: Uuid| other != computer && there(&other);
        let known = self.profiles.get(&profile);
        known.is_some_and(|known| !known.open.is_some_and(begun))
    }
}

/// Why a turn is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The long rest of the computer began.
    Rest,
    /// A job of the profile ended.
    Job,
    /// The app says that the profile cannot be had.
    Unavailable,
    /// The run waits for lists only. The profile comes again behind the others.
    Lists,
    /// The profile is off or deleted, or another computer has it by now.
    Away,
}
impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Job => "job",
            Self::Unavailable => "unavailable",
            Self::Lists => "lists",
            Self::Away => "away",
        }
    }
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
    fn over(&self, facts: &Facts) -> Option<Why> {
        let ended = facts.profiles.get(&self.profile).and_then(|one| one.ended);
        if ended.is_some() && ended != self.job {
            return Some(Why::Job);
        }
        let rested = |began: i64| Some(began) != self.rest && began >= self.since;
        facts.rest.is_some_and(rested).then_some(Why::Rest)
    }
}

impl Rota {
    /// Gives back whether that changed anything.
    pub fn switch(&mut self, on: bool, now: i64) -> bool {
        let changed = self.on != on;
        if changed {
            (self.on, self.since) = (on, now);
        }
        changed
    }

    /// The profiles of all computers that still ask, without those of `but`. A run of all
    /// leaves them out, and no other computer is given one of them.
    pub fn held(&self, but: Option<Uuid>, now: i64) -> BTreeSet<i64> {
        let others = self.computers.iter().filter(|(id, _)| Some(**id) != but);
        let asking = others.filter(|(_, five)| !five.silent(now));
        asking
            .flat_map(|(_, five)| &five.profiles)
            .copied()
            .collect()
    }

    /// Forgets the computers that were removed and the profiles that are not on, and moves with
    /// a clock that was set back.
    fn settle(&mut self, facts: &Facts) {
        let now = facts.now;
        self.computers
            .retain(|id, _| facts.computers.contains_key(id));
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
        let free = |id: &i64| facts.free_for(computer, *id) && !others.contains(id);
        let mut mine = self.computers.remove(&computer).unwrap_or_default();
        mine.asked = now;
        // What was switched off or deleted meanwhile, and what another one got while this one
        // was silent for long, is not taken back.
        mine.profiles.retain(free);
        let kept = |id: &i64| mine.profiles.contains(id);
        mine.had.retain(kept);
        mine.put_back.retain(kept);
        let mut over = match &mine.turn {
            Some(turn) if !kept(&turn.profile) => Some(Why::Away),
            Some(turn) => turn.over(facts),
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
                }
            }
        }
        if mine.turn.is_none() {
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
                mine.turns += 1;
                mine.turn = Some(Turn {
                    profile,
                    number: mine.turns,
                    since: now,
                    job: facts.profiles.get(&profile).and_then(|one| one.ended),
                    rest: facts.rest,
                });
                step.began = true;
            }
        }
        self.computers.insert(computer, mine);
        step
    }

    /// The next five of `computer`, which is not among `self.computers` meanwhile. The profile
    /// that waited longest since its last turn is always one of them, so none waits for ever.
    /// The others are taken at random from those that waited longest, and the order of the
    /// turns is random. With few profiles each computer that asks gets its part of them.
    fn draw(&self, computer: Uuid, last: &[i64], facts: &Facts, seed: u64) -> Vec<i64> {
        let now = facts.now;
        let others = self.held(None, now);
        let asking = self.computers.values().filter(|five| !five.silent(now));
        let most = facts.profiles.len().div_ceil(asking.count() + 1);
        let most = most.clamp(1, FIVE);
        let free = |id: &&i64| facts.free_for(computer, **id) && !others.contains(id);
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
