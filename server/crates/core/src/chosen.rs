//! Profiles that a computer collects from by itself, again and again. A computer has a few sets of
//! them, each with its own rhythm. A profile is in one set of one computer only, and a run of all
//! profiles leaves them out.
//!
//! The turn of a set comes on a day. Whether it is over is read from what was collected since, whoever
//! did it, so nothing has to be told twice and nothing is lost with an app that broke down. The
//! next turn is counted from the day on which the last of them was done.
use crate::{
    Error, Result,
    contracts::chosen::{Chosen, ChosenChange, ChosenLeft, ChosenNow, ChosenPassed},
    refusals::Refusal,
};
use chrono::{DateTime, Days, Months, NaiveTime, Utc};
use chrono_tz::Asia::Seoul;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Of one set.
pub const MOST: usize = 10;
/// Of one computer.
pub const SETS: usize = 3;
/// After so long without any work on them others may do it.
pub const LATE: i64 = 3 * 86_400;
/// A computer says every hour what its owner picked. One that is silent for longer keeps nobody
/// from picking the same.
pub const SILENT: i64 = 2 * 3_600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Week,
    #[default]
    TwoWeeks,
    Month,
}
impl Every {
    /// The beginning of that day in Korea. A month after the 31st is the last day of the next.
    fn after(self, done: i64) -> i64 {
        let done_at = DateTime::<Utc>::from_timestamp(done, 0).unwrap_or_default();
        let day = done_at.with_timezone(&Seoul).date_naive();
        let next = match self {
            Self::Week => day.checked_add_days(Days::new(7)),
            Self::TwoWeeks => day.checked_add_days(Days::new(14)),
            Self::Month => day.checked_add_months(Months::new(1)),
        };
        next.and_then(|day| {
            day.and_time(NaiveTime::MIN)
                .and_local_timezone(Seoul)
                .earliest()
        })
        .map_or(done, |at| at.timestamp())
    }
}

/// What is stored for one set. Times are seconds of the database's clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Its number on its computer. There was only one before.
    #[serde(default = "first")]
    pub set: u8,
    pub profiles: Vec<i64>,
    pub every: Every,
    pub due: i64,
    #[serde(default)]
    pub done: Option<i64>,
    /// Those that could not be had in this turn, and when that was told.
    #[serde(default)]
    pub passed: BTreeMap<i64, i64>,
}

fn first() -> u8 {
    1
}

/// What the library knows of a profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Known {
    /// It is not switched off, put away or deleted.
    pub on: bool,
    /// The end of the last collection that came to its end.
    pub done: Option<i64>,
    /// When the computer that has it last worked on it.
    pub worked: Option<i64>,
}
/// Of all the profiles that are chosen anywhere.
pub type Facts = BTreeMap<i64, Known>;

/// How the turn of one set stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turn {
    /// It came, and these are not done. Nothing: it comes later.
    pub left: Vec<i64>,
    pub late: bool,
}

impl Plan {
    /// A new one begins at once.
    pub fn new(set: u8, profiles: Vec<i64>, every: Every, now: i64) -> Self {
        Self {
            set,
            profiles,
            every,
            due: now,
            done: None,
            passed: BTreeMap::new(),
        }
    }

    fn left(&self, facts: &Facts) -> Vec<i64> {
        let owed = |id: &i64| {
            facts
                .get(id)
                .is_some_and(|known| known.on && known.done.is_none_or(|done| done < self.due))
                && !self.passed.contains_key(id)
        };
        self.profiles.iter().copied().filter(owed).collect()
    }

    /// Ends every turn that is over. The clock may have been set back, and then no turn is
    /// further away than it can be.
    pub fn settle(&mut self, facts: &Facts, now: i64) {
        self.done = self.done.map(|done| done.min(now));
        self.due = self.due.min(self.every.after(now));
        while self.due <= now && self.left(facts).is_empty() {
            let done = |id: &i64| facts.get(id).and_then(|known| known.done);
            let ended = self.profiles.iter().filter_map(done);
            let ended = ended.chain(self.passed.values().copied()).max();
            // Where all are switched off nothing was done, and the turn is over all the same.
            let ended = ended.filter(|at| *at >= self.due).unwrap_or(now).min(now);
            self.done = Some(ended);
            self.due = self.every.after(ended);
            self.passed.clear();
        }
    }

    /// `there`: since when the server and its archive have been there without a break. Nobody
    /// could work before that. `worked`: when its computer last worked on any of its sets, as it
    /// does one after the other.
    pub fn turn(&self, facts: &Facts, now: i64, there: i64, worked: Option<i64>) -> Turn {
        if now < self.due {
            return Turn::default();
        }
        let left = self.left(facts);
        let since = self.due.max(there.min(now)).max(worked.unwrap_or(self.due));
        Turn {
            late: !left.is_empty() && now - since >= LATE,
            left,
        }
    }

    pub fn pass(&mut self, profile: i64, due: i64, now: i64) {
        if due == self.due && due <= now && self.profiles.contains(&profile) {
            self.passed.entry(profile).or_insert(now);
        }
    }
}

/// What the owner picked on one computer to be collected from at once, and is not done yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub profiles: Vec<i64>,
    /// When the computer said so last.
    pub at: i64,
}
impl Pick {
    pub fn silent(&self, now: i64) -> bool {
        now - self.at >= SILENT
    }
}
/// Its sets can be taken over by others then, as its app does not run.
pub const AWAY: i64 = 600;

/// What becomes of the sets of a computer that has no use for them any more.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Leaves {
    /// They wait for it. The profiles of one that was removed are free all the same.
    #[default]
    Stay,
    End,
    /// They go on there as they are, with their rhythm and what is left of their turn.
    To(Uuid),
}

/// Keeps the owner from picking the same on two computers. Which of them may collect from a
/// profile is still decided when its work begins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picks(pub BTreeMap<Uuid, Pick>);
impl Picks {
    /// Those of a computer that says nothing for long are forgotten.
    pub fn settle(&mut self, now: i64) {
        self.0.retain(|_, pick| {
            // The clock may have been set back.
            pick.at = pick.at.min(now);
            now - pick.at < LATE && !pick.profiles.is_empty()
        });
    }
    /// All that this computer has to do now.
    pub fn say(&mut self, computer: Uuid, profiles: &[i64], now: i64) -> Result<()> {
        let different: BTreeSet<i64> = profiles.iter().copied().collect();
        if different.len() != profiles.len() || profiles.len() > MOST {
            return Err(Error::invalid("These profiles cannot be chosen together."));
        }
        let profiles = profiles.to_vec();
        self.0.insert(computer, Pick { profiles, at: now });
        self.settle(now);
        Ok(())
    }
    /// Another computer that collects from this profile now.
    fn holder(&self, computer: Uuid, profile: i64, now: i64) -> Option<Uuid> {
        let mut others = self.0.iter().filter(|(id, _)| **id != computer);
        let holds = |pick: &Pick| !pick.silent(now) && pick.profiles.contains(&profile);
        others.find(|(_, pick)| holds(pick)).map(|(id, _)| *id)
    }
}

/// Where a profile is that was wanted for somewhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub profile: i64,
    pub computer: Uuid,
    /// Nothing: its owner picked it there for now.
    pub set: Option<u8>,
}

/// Who has which profiles: the sets of each computer by their numbers, and none that is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "BTreeMap<Uuid, Value>", try_from = "BTreeMap<Uuid, Value>")]
pub struct Plans(pub BTreeMap<Uuid, Vec<Plan>>);

/// The first set is stored as the only one was before, and the others are in it under this name.
/// So the choice of before is read as it is, and an earlier server still finds the first one.
const MORE: &str = "more";
impl From<Plans> for BTreeMap<Uuid, Value> {
    fn from(plans: Plans) -> Self {
        let stored = |(computer, sets): (Uuid, Vec<Plan>)| {
            let mut sets = sets.into_iter();
            let mut first = json!(sets.next()?);
            if sets.len() > 0 {
                first[MORE] = json!(sets.collect::<Vec<_>>());
            }
            Some((computer, first))
        };
        plans.0.into_iter().filter_map(stored).collect()
    }
}
impl TryFrom<BTreeMap<Uuid, Value>> for Plans {
    type Error = serde_json::Error;

    fn try_from(stored: BTreeMap<Uuid, Value>) -> std::result::Result<Self, Self::Error> {
        let read = |(computer, mut first): (Uuid, Value)| {
            let more = first.as_object_mut().and_then(|first| first.remove(MORE));
            let mut sets = vec![serde_json::from_value(first)?];
            if let Some(more) = more {
                sets.extend(serde_json::from_value::<Vec<Plan>>(more)?);
            }
            Ok((computer, sets))
        };
        stored
            .into_iter()
            .map(read)
            .collect::<std::result::Result<_, _>>()
            .map(Self)
    }
}

impl Plans {
    /// Every set with its computer.
    pub fn all(&self) -> impl Iterator<Item = (Uuid, &Plan)> {
        let each = |(id, sets): (&Uuid, _)| (*id, sets);
        self.0
            .iter()
            .map(each)
            .flat_map(|(id, sets): (_, &Vec<Plan>)| sets.iter().map(move |plan| (id, plan)))
    }
    pub fn of(&self, computer: Uuid) -> &[Plan] {
        self.0.get(&computer).map_or(&[], Vec::as_slice)
    }
    pub fn settle(&mut self, facts: &Facts, now: i64) {
        for plan in self.0.values_mut().flatten() {
            plan.settle(facts, now);
        }
    }
    /// When this computer last worked on what it has.
    pub fn worked(&self, computer: Uuid, facts: &Facts) -> Option<i64> {
        let ids = self.of(computer).iter().flat_map(|plan| &plan.profiles);
        ids.filter_map(|id| facts.get(id)?.worked).max()
    }
    pub fn pass(&mut self, computer: Uuid, profile: i64, due: i64, now: i64) {
        for plan in self.0.get_mut(&computer).into_iter().flatten() {
            plan.pass(profile, due, now);
        }
    }

    /// Those that this computer may not pick now, because another one has them. What is in a set
    /// of its own it may.
    pub fn refuses(&self, computer: Uuid, profiles: &[i64], held: &Others<'_>) -> Vec<Held> {
        let own = |id: &i64| {
            self.of(computer)
                .iter()
                .any(|plan| plan.profiles.contains(id))
        };
        let holder = |id: i64| {
            let mut sets = self
                .all()
                .filter(|(other, _)| !held.removed.contains(other));
            let set = sets.find(|(_, plan)| plan.profiles.contains(&id));
            let set = set.map(|(computer, plan)| (computer, Some(plan.set)));
            let (computer, set) = set.or_else(|| Some((held.picks(computer, id)?, None)))?;
            Some(Held {
                profile: id,
                computer,
                set,
            })
        };
        let wanted = profiles.iter().filter(|id| !own(id)).copied();
        wanted.filter_map(holder).collect()
    }

    /// One set of this computer, or all of them without `set`, go to another or end. All of them
    /// or none. Gives back how many. The same once more finds none.
    pub fn leave(&mut self, from: Uuid, set: Option<u8>, leaves: Leaves) -> Result<usize> {
        let goes = |plan: &Plan| set.is_none_or(|set| plan.set == set);
        let going: Vec<Plan> = self
            .of(from)
            .iter()
            .filter(|plan| goes(plan))
            .cloned()
            .collect();
        if leaves == Leaves::Stay || leaves == Leaves::To(from) || going.is_empty() {
            return Ok(0);
        }
        if let Leaves::To(to) = leaves {
            let mut there = self.of(to).to_vec();
            if there.len() + going.len() > SETS {
                return Err(Error::refused(
                    Refusal::SetsFull,
                    "That computer has no room for these sets.",
                ));
            }
            for plan in &going {
                let free = |set: &u8| there.iter().all(|plan| plan.set != *set);
                let set = (1..=SETS as u8).find(free).unwrap_or(plan.set);
                there.push(Plan {
                    set,
                    ..plan.clone()
                });
            }
            there.sort_by_key(|plan| plan.set);
            self.0.insert(to, there);
        }
        if let Some(sets) = self.0.get_mut(&from) {
            sets.retain(|plan| !goes(plan));
        }
        self.0.retain(|_, sets| !sets.is_empty());
        Ok(going.len())
    }

    /// Whether this set is still as the owner saw it who changes it from `computer`, or already as
    /// wanted: an answer may have been lost.
    pub fn unchanged(&self, computer: Uuid, change: &ChosenChange) -> Result<()> {
        let of = change.computer.unwrap_or(computer);
        let sets = self.of(of);
        let set = change
            .set
            .or_else(|| sets.first().map(|plan| plan.set))
            .unwrap_or(1);
        let plan = sets.iter().find(|plan| plan.set == set);
        let is = |profiles: &[i64], every: Every| match plan {
            Some(plan) => plan.profiles == profiles && plan.every == every,
            None => profiles.is_empty(),
        };
        let there = of == computer || plan.is_some() || change.profiles.is_empty();
        let seen = change
            .was
            .as_ref()
            .is_none_or(|was| is(&was.profiles, was.every));
        if there && (seen || is(&change.profiles, change.every)) {
            return Ok(());
        }
        Err(Error::refused(
            Refusal::SetChanged,
            "This set was changed elsewhere meanwhile.",
        ))
    }

    /// Changes one set of this computer. Gives back those that stay where they are.
    pub fn choose(
        &mut self,
        computer: Uuid,
        change: &ChosenChange,
        held: &Others<'_>,
    ) -> Result<Vec<Held>> {
        let wanted: BTreeSet<i64> = change.profiles.iter().copied().collect();
        let first = || self.of(computer).first().map_or(1, |plan| plan.set);
        let set = change.set.unwrap_or_else(first);
        if wanted.len() != change.profiles.len()
            || wanted.len() > MOST
            || !(1..=SETS).contains(&usize::from(set))
            || !change.take.iter().all(|id| wanted.contains(id))
        {
            return Err(Error::invalid("These profiles cannot be chosen together."));
        }
        let now = held.now;
        let had: BTreeSet<i64> = self
            .of(computer)
            .iter()
            .flat_map(|plan| plan.profiles.iter().copied())
            .collect();
        let mut elsewhere: Vec<Held> = Vec::new();
        let mut moved = None;
        for (other, plan) in self
            .0
            .iter_mut()
            .flat_map(|(id, sets)| sets.iter_mut().map(move |plan| (*id, plan)))
            .filter(|(id, plan)| (*id, plan.set) != (computer, set))
        {
            let free = other != computer && held.removed.contains(&other);
            plan.profiles.retain(|id| {
                if !wanted.contains(id) {
                    return true;
                }
                let taken = free || change.take.contains(id);
                if taken {
                    // The turn of one that moves goes on where it was.
                    moved = Some(moved.map_or(plan.due, |due: i64| due.min(plan.due)));
                } else {
                    elsewhere.push(Held {
                        profile: *id,
                        computer: other,
                        set: Some(plan.set),
                    });
                }
                !taken
            });
            plan.passed.retain(|id, _| plan.profiles.contains(id));
        }
        // What this computer has already it keeps, whoever collects from it now.
        for id in wanted
            .iter()
            .filter(|id| !had.contains(id) && !change.take.contains(id))
        {
            if elsewhere.iter().all(|one| one.profile != *id)
                && let Some(other) = held.picks(computer, *id)
            {
                elsewhere.push(Held {
                    profile: *id,
                    computer: other,
                    set: None,
                });
            }
        }
        let kept = |id: &i64| !elsewhere.iter().any(|one| one.profile == *id);
        let profiles: Vec<i64> = change.profiles.iter().copied().filter(kept).collect();
        let sets = self.0.entry(computer).or_default();
        match sets.iter_mut().find(|plan| plan.set == set) {
            Some(plan) => {
                if plan.every != change.every && plan.due > now {
                    // The turn that was counted from the last one is counted anew.
                    plan.due = change.every.after(plan.done.unwrap_or(now));
                }
                plan.every = change.every;
                plan.passed.retain(|id, _| profiles.contains(id));
                plan.profiles = profiles;
            }
            None => {
                let mut plan = Plan::new(set, profiles, change.every, now);
                plan.due = moved.unwrap_or(now);
                sets.push(plan);
                sets.sort_by_key(|plan| plan.set);
            }
        }
        self.0.retain(|_, sets| {
            sets.retain(|plan| !plan.profiles.is_empty());
            !sets.is_empty()
        });
        Ok(elsewhere)
    }
}

/// What else decides who may have a profile.
pub struct Others<'a> {
    pub picked: &'a Picks,
    /// Computers that have none any more.
    pub removed: &'a BTreeSet<Uuid>,
    pub now: i64,
}
impl Others<'_> {
    fn picks(&self, computer: Uuid, profile: i64) -> Option<Uuid> {
        let holder = self.picked.holder(computer, profile, self.now)?;
        (!self.removed.contains(&holder)).then_some(holder)
    }
}

#[async_trait::async_trait]
pub trait ChosenStore: Send + Sync {
    /// `None`: whoever asks is no computer with an app.
    async fn chosen(&self, computer: Option<Uuid>) -> Result<Chosen>;
    async fn choose(&self, computer: Uuid, change: &ChosenChange) -> Result<Chosen>;
    async fn passed(&self, computer: Uuid, passed: &ChosenPassed) -> Result<Chosen>;
    /// Takes over or ends a set of another computer that is away.
    async fn left(&self, computer: Uuid, left: &ChosenLeft) -> Result<Chosen>;
    /// Without those that the library does not know.
    async fn picked(&self, computer: Uuid, picked: &ChosenNow) -> Result<Chosen>;
}

#[cfg(test)]
mod tests;
