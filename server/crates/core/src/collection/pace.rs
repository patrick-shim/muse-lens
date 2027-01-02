//! The shared pace on Instagram: how much all computers together may ask of it, when they
//! rest and how long they wait after a 429, with whatever account of the owner each of them is
//! signed in. No IO and no clock of its own. The server keeps one [`LoginPace`] and decides
//! with its own clock.
//!
//! This only ever reduces the load. Nothing here imitates a person or hides the program.
mod ahead;
mod developing;
mod limits;
mod logins;
mod looking;
mod page_loads;
mod run_order;
mod shown;
mod slices;
mod stages;
mod together;
mod turns;

use crate::{
    Error, Result,
    base::{hours::Hours, limits::rate_limit_wait},
    contracts::web::ProfilePriority,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use uuid::Uuid;

pub use crate::contracts::pace::{Limited, Lowered, Opened, Speed, Used, WaitReason, Wanted};
pub use ahead::*;
pub use developing::*;
use limits::*;
pub use logins::*;
use looking::*;
pub use page_loads::*;
pub use run_order::*;
pub use slices::*;
pub use stages::*;

/// Seconds of work, and the seconds in which the program then does nothing.
pub const WORK: i64 = 50 * 60;
pub const REST: i64 = 10 * 60;
pub const FACTOR_MOST: i64 = 8;
pub const FACTOR_AFTER_429: i64 = 4;
/// The factor is halved after this much work without a sign, down to its floor.
pub const FACTOR_FALLS_AFTER: i64 = 60 * 60;
/// The floor is halved after this many days with work and without a sign.
pub const FLOOR_FALLS_AFTER_DAYS: i64 = 7;
/// An app keeps its job during a wait up to this long and gives it back for a longer one.
pub const KEEP_JOB_WAIT: i64 = 10 * 60;

/// An action has to start this soon after its permit was asked for. The limits count it as
/// if it started at the last moment.
pub const PERMIT_SECONDS: i64 = 30;
/// So shortly before the rest no page or scroll begins. Its permit would be over before the app
/// uses it, and would still count.
const LEAST_PERMIT: i64 = 10;
/// Actions are counted in groups of this many seconds.
const GROUP: i64 = 10;
/// Of what a day or a window allows, for the profiles that computers collect from by themselves.
const CHOSEN_PERCENT: i64 = 80;
/// A longer gap between two actions is not work, for example a computer that was off.
const WORK_GAP: i64 = 30 * 60;
const DAY: i64 = 86_400;
const COUNTED_DAYS: i64 = 30;
const LONGEST_RETRY_AFTER: i64 = 7 * DAY;
const VERSION: i64 = 1;

/// Seconds of the server's clock. Without a time only the owner ends the wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    pub reason: WaitReason,
    pub until: Option<i64>,
}
/// What one computer says with a question. Each part is about the time since its last one.
#[derive(Debug, Clone, Copy, Default)]
pub struct Report {
    /// Pages and scrolls of the owner in the app's browser.
    pub by_hand: i64,
    /// Requests that the open pages made.
    pub requests: i64,
    /// [`PageLoads`] saw a sign since this [`Allowance::change`].
    pub sign: Option<i64>,
    /// Real progress since this [`Allowance::round`].
    pub progress: Option<i64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance {
    /// May do what it wanted. Otherwise `wait` says why not.
    pub granted: bool,
    pub wait: Option<Wait>,
    /// When the program has to stop everything on Instagram until it has asked again.
    pub rest_at: Option<i64>,
    /// Multiplies the waits of the app. Includes the gentler setting.
    pub factor: i64,
    /// Number of the last change of the factor.
    pub change: i64,
    /// Number of the last 429.
    pub round: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Day {
    day: i64,
    actions: i64,
    by_hand: i64,
    requests: i64,
    signs: i64,
    slow_downs: i64,
    #[serde(default)]
    lists: i64,
    /// The most posts and the most lists of an hour until any moment of this day.
    #[serde(default)]
    busiest_hour: Opened,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Computer {
    asked_at: i64,
    question: Uuid,
    wait: Option<Wait>,
}

/// Start of a group and its number, oldest first.
pub type Counted = VecDeque<(i64, i64)>;

/// Everything the server knows about the use of Instagram. It holds no name and no credential.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginPace {
    version: i64,
    /// The server's clock at the last question.
    seen_at: i64,
    /// Start of a group and its number of actions, oldest first.
    actions: Counted,
    /// The same for lists. Stored in a record of its own, because an earlier server refuses
    /// a login with a field that it does not know.
    #[serde(skip)]
    lists: Counted,
    /// The owner's choice, which belongs to no login.
    #[serde(skip)]
    speed: Speed,
    #[serde(skip, default = "Hours::off")]
    hours: Hours,
    /// The owner let the day be counted anew from here. No limit of an hour begins anew.
    #[serde(skip)]
    counted_from: Option<i64>,
    /// The posts among `actions` that were opened for profiles which a computer collects from
    /// by itself. Whoever asks now is at one of them, or not.
    #[serde(skip)]
    of_chosen: Counted,
    #[serde(skip)]
    for_chosen: bool,
    /// The computers that are at a long list. Stored apart for the same reason as the lists.
    #[serde(skip)]
    long_lists: LongLists,
    /// Until then the owner develops. Stored apart, and an earlier server forgets it.
    #[serde(skip)]
    developing: Option<i64>,
    /// How far each computer is until its next long rest. Stored apart like the lists.
    #[serde(skip)]
    slices: Option<Slices>,
    /// Whose question this is.
    #[serde(skip)]
    asks: Option<Uuid>,
    work_started_at: Option<i64>,
    last_action_at: Option<i64>,
    factor: i64,
    floor: i64,
    change: i64,
    /// Work since the last change or sign.
    calm_seconds: i64,
    /// Days with work since the last sign or change of the floor.
    calm_days: i64,
    calm_day_started_at: Option<i64>,
    round: i64,
    /// Waits after a 429 since the last real progress.
    resumes: usize,
    /// An action or photos were allowed since the last 429. Work that was only finished during the
    /// wait is no progress after it.
    resumed: bool,
    wait_until: Option<i64>,
    stopped: bool,
    /// Only numbers, to correct the limits with them later.
    days: Vec<Day>,
    computers: BTreeMap<Uuid, Computer>,
}

impl LoginPace {
    /// A login that the server sees for the first time.
    pub fn new(now: i64) -> Self {
        Self {
            version: VERSION,
            seen_at: now,
            actions: Counted::new(),
            lists: Counted::new(),
            speed: Speed::default(),
            hours: Hours::off(),
            counted_from: None,
            of_chosen: Counted::new(),
            for_chosen: false,
            long_lists: LongLists::new(),
            developing: None,
            slices: None,
            asks: None,
            work_started_at: None,
            last_action_at: None,
            factor: 1,
            floor: 1,
            change: 0,
            calm_seconds: 0,
            calm_days: 0,
            calm_day_started_at: None,
            round: 0,
            resumes: 0,
            resumed: false,
            wait_until: None,
            stopped: false,
            days: Vec::new(),
            computers: BTreeMap::new(),
        }
    }
    /// Add what is stored apart from the login.
    pub fn with(mut self, speed: Speed, hours: Hours, lists: Counted) -> Self {
        self.speed = speed;
        self.hours = hours;
        self.lists = lists;
        self
    }
    /// The same pace with the day and the rest of one computer, for what that one is told.
    #[must_use]
    pub fn as_told_to(&self, computer: Uuid) -> Self {
        Self {
            hours: self.hours.clone().of(computer),
            asks: Some(computer),
            ..self.clone()
        }
    }
    /// The posts and lists before this second no longer fill a day.
    pub fn counted_from(mut self, from: Option<i64>) -> Self {
        self.counted_from = from;
        self
    }
    /// Chosen profiles come first, but the others get their part of every day too. A clock that
    /// was set back makes nothing later than now.
    pub fn with_chosen(mut self, mut opened: Counted, asks: bool, now: i64) -> Self {
        for (at, _) in &mut opened {
            *at = (*at).min(now);
        }
        opened.retain(|(at, _)| free_at(*at, DAY) > now);
        self.of_chosen = opened;
        self.for_chosen = asks;
        self
    }
    pub fn of_chosen(&self) -> &Counted {
        &self.of_chosen
    }
    /// Up to 0.00.14 lists were counted among the posts. What cannot be a post becomes a list:
    /// everything beyond the times when a post was `opened` and what the owner opened by hand.
    /// Nothing is lost, so the login did as much as before.
    pub fn with_lists_apart(mut self, mut opened: Vec<i64>) -> Self {
        let mut posts = vec![0; self.actions.len()];
        let mut keep = |up_to: i64| {
            let groups = self.actions.iter().zip(&mut posts).rev();
            let mut groups = groups.filter(|((at, _), _)| *at <= up_to);
            if let Some((_, kept)) = groups.find(|((_, count), kept)| **kept < *count) {
                *kept += 1;
            }
        };
        opened.sort_unstable();
        opened.into_iter().for_each(&mut keep);
        let first = (self.seen_at - DAY).div_euclid(DAY);
        let days = self.days.iter().filter(|day| day.day >= first);
        for _ in 0..days.map(|day| day.by_hand).sum::<i64>() {
            keep(i64::MAX);
        }
        for ((at, count), kept) in std::mem::take(&mut self.actions).into_iter().zip(posts) {
            for (groups, count) in [(&mut self.actions, kept), (&mut self.lists, count - kept)] {
                if count > 0 {
                    groups.push_back((at, count));
                }
            }
        }
        self
    }
    pub fn lists(&self) -> &Counted {
        &self.lists
    }
    pub fn used(&self, now: i64) -> Used {
        let now = now.max(self.seen_at);
        let last_hour = self.opened(now, 3_600);
        Used {
            last_hour,
            last_24_hours: self.opened(now, DAY),
            busiest_hour: self
                .days
                .iter()
                .map(|day| day.busiest_hour)
                // A server from before kept the hour with the most of both together.
                .fold(last_hour, Opened::most),
        }
    }
    fn opened(&self, now: i64, span: i64) -> Opened {
        let sum = |groups: &Counted| {
            let recent = groups.iter().rev().take_while(|(at, _)| now - at < span);
            recent.map(|(_, count)| count).sum()
        };
        Opened {
            posts: sum(&self.actions),
            lists: sum(&self.lists),
        }
    }
    /// Refuse a stored record that another version wrote. Up to 0.00.11 a new login started
    /// at 2 for a week; without a 429 since, nothing else keeps the floor above 1.
    pub fn checked(mut self) -> Result<Self> {
        let factors = 1..=FACTOR_MOST;
        if self.version == VERSION
            && factors.contains(&self.factor)
            && factors.contains(&self.floor)
            && self.actions.iter().all(|(_, count)| *count > 0)
        {
            if self.round == 0 {
                self.floor = 1;
                // A sign has raised it since the start. Calm work lowers it as always.
                if self.change == 0 {
                    self.factor = 1;
                }
            }
            Ok(self)
        } else {
            Err(Error::broken("The stored pace of this login is invalid."))
        }
    }

    /// One question of a computer. Repeating it after a lost answer costs another permit,
    /// but its report counts once.
    pub fn ask(
        &mut self,
        now: i64,
        (computer, question): (Uuid, Uuid),
        wanted: Wanted,
        gentler: bool,
        report: Report,
    ) -> Allowance {
        self.move_to(now);
        self.asked_by(computer);
        if self.computers.get(&computer).map(|c| c.question) != Some(question) {
            self.take(now, report);
        }
        let mut allowance = self.look(now, wanted, gentler);
        if allowance.granted
            && wanted == Wanted::Action
            && self.limits(gentler, now).spread
            && let Some(wait) = self.gives_way(now)
        {
            allowance.granted = false;
            allowance.wait = Some(wait);
        }
        if allowance.granted {
            if self.work_started_at.is_none() {
                self.work_started_at = Some(now);
            }
            match wanted {
                Wanted::Action => {
                    count(&mut self.actions, now, 1);
                    if self.for_chosen {
                        count(&mut self.of_chosen, now, 1);
                    }
                    self.day(now).actions += 1;
                    self.slice_on(now);
                }
                Wanted::List => {
                    count(&mut self.lists, now, 1);
                    self.day(now).lists += 1;
                }
                Wanted::Photos | Wanted::Nothing => {}
            }
            if matches!(wanted, Wanted::Action | Wanted::List) {
                self.busiest(now);
                self.work(now);
            }
            self.resumed = true;
            allowance = Allowance {
                // The apps hold on to the time that they heard last, so there always is one.
                rest_at: match self.limits(gentler, now).spread {
                    true => self.work_started_at.map(|start| start + WORK),
                    false => Some(now + WORK),
                },
                factor: self.factor_for(gentler),
                change: self.change,
                ..allowance
            };
        }
        let wait = allowance.wait;
        self.read_on(now, computer, wanted, wait);
        self.remember(now, computer, question, wait);
        allowance
    }

    /// Instagram answered a computer with 429. `round` is the one the computer knew, so
    /// several computers, a repeated or a late message count one 429 once.
    pub fn slow_down(
        &mut self,
        now: i64,
        (computer, question): (Uuid, Uuid),
        round: i64,
        retry_after: Option<i64>,
        progress: bool,
    ) -> Allowance {
        self.move_to(now);
        self.asked_by(computer);
        self.end_developing();
        let asked = retry_after.map(|seconds| now + seconds.clamp(0, LONGEST_RETRY_AFTER));
        // A higher round than the server's comes from before a lost record. It is new too.
        let new = round >= self.round;
        if new && !self.stopped && self.wait_until.is_some() && !self.resumed {
            // Met by hand during the wait. It is no resume of the program. After a late
            // message with its own time the program may still have been at work.
            self.round = round.saturating_add(1);
            self.day(now).slow_downs += 1;
            let shortest = rate_limit_wait(0).map(|wait| now + wait.as_secs() as i64);
            self.wait_until = self.wait_until.max(shortest);
        } else if new && !self.stopped {
            if progress && self.resumed {
                self.resumes = 0;
            }
            self.resumed = false;
            self.round = round.saturating_add(1);
            self.day(now).slow_downs += 1;
            self.floor = FACTOR_AFTER_429;
            self.factor = self.factor.max(FACTOR_AFTER_429);
            self.changed();
            self.calm_days = 0;
            self.calm_day_started_at = None;
            match rate_limit_wait(self.resumes) {
                Some(wait) => {
                    self.resumes += 1;
                    self.wait_until = self.wait_until.max(Some(now + wait.as_secs() as i64));
                }
                None => self.stopped = true,
            }
        }
        // Even when the message was late: Instagram named this time itself.
        self.wait_until = self.wait_until.max(asked).filter(|until| *until > now);
        let allowance = self.look(now, Wanted::Nothing, false);
        self.remember(now, computer, question, allowance.wait);
        allowance
    }

    /// The owner wants to go on after the program had stopped. A wait that Instagram asked
    /// for stays, and so does the slower pace.
    pub fn go_on(&mut self, now: i64, (computer, question): (Uuid, Uuid), round: i64) -> Allowance {
        self.move_to(now);
        self.asked_by(computer);
        if self.stopped && round >= self.round {
            self.stopped = false;
            self.resumes = 0;
        }
        let allowance = self.look(now, Wanted::Nothing, false);
        self.remember(now, computer, question, allowance.wait);
        allowance
    }

    /// The owner wants the full limits again before calm work has brought them back. No wait gets
    /// shorter, nothing counted is lost, and the next 429 slows down as the first one did.
    pub fn lift_slowdown(&mut self) -> bool {
        let slowed = self.factor > 1 || self.floor > 1;
        if slowed {
            self.factor = 1;
            self.floor = 1;
            self.calm_days = 0;
            self.calm_day_started_at = None;
            // A computer that saw signs before this one does not slow down for them again.
            self.changed();
        }
        slowed
    }

    /// Computers whose last question ended in a wait that is not over.
    pub fn waiting(&self, now: i64) -> impl Iterator<Item = (Uuid, Wait)> + '_ {
        self.asked(now)
            .filter_map(|(id, _, wait)| Some((id, wait?)))
    }

    /// Every computer with the time of its last question and what it still waits for. One
    /// computer may have asked for several logins; only its newest question is current.
    pub fn asked(&self, now: i64) -> impl Iterator<Item = (Uuid, i64, Option<Wait>)> + '_ {
        // As in `move_to`, for a clock that was set back since.
        let now = now.max(self.seen_at);
        self.computers.iter().map(move |(id, computer)| {
            let mut wait = computer.wait;
            // The owner went on from another computer since this one asked.
            if !self.stopped && wait.is_some_and(|w| w.reason == WaitReason::Stopped) {
                wait = self.wait_until.map(|until| Wait {
                    reason: WaitReason::SlowDown,
                    until: Some(until),
                });
            }
            let wait = wait.filter(|w| w.until.is_none_or(|until| until > now));
            (*id, computer.asked_at, wait)
        })
    }

    /// Forget what is over. When the server's clock was set back, everything moves with it,
    /// so the time between two events stays and no wait gets shorter. The time since the
    /// last question cannot be known and is lost: waits and work last that much longer.
    fn move_to(&mut self, now: i64) {
        let back = (self.seen_at - now).max(0);
        self.seen_at = now;
        if back > 0 {
            for (at, _) in self.actions.iter_mut().chain(&mut self.lists) {
                *at -= back;
            }
            for at in [
                &mut self.work_started_at,
                &mut self.last_action_at,
                &mut self.calm_day_started_at,
                &mut self.wait_until,
            ]
            .into_iter()
            .flatten()
            {
                *at -= back;
            }
            for computer in self.computers.values_mut() {
                computer.asked_at -= back;
                if let Some(until) = computer.wait.as_mut().and_then(|w| w.until.as_mut()) {
                    *until -= back;
                }
            }
        }
        self.move_slices(now, back);
        for groups in [&mut self.actions, &mut self.lists] {
            while groups
                .front()
                .is_some_and(|(at, _)| free_at(*at, DAY) <= now)
            {
                groups.pop_front();
            }
        }
        self.wait_until = self.wait_until.filter(|until| *until > now);
        self.work_started_at = self
            .work_started_at
            .filter(|start| start + WORK + REST > now);
        self.computers
            .retain(|_, computer| computer.asked_at + COUNTED_DAYS * DAY > now);
    }
    fn take(&mut self, now: i64, report: Report) {
        if report.by_hand > 0 {
            count(&mut self.actions, now, report.by_hand);
            self.busiest(now);
        }
        let day = self.day(now);
        day.by_hand += report.by_hand;
        day.requests += report.requests;
        if self.resumed && report.progress.is_some_and(|round| round >= self.round) {
            self.resumes = 0;
        }
        // Another computer may have changed the factor since. Its loads start again.
        if let Some(change) = report.sign.filter(|change| *change >= self.change) {
            self.change = change;
            self.day(now).signs += 1;
            self.factor = (self.factor * 2).min(FACTOR_MOST);
            self.changed();
            self.calm_days = 0;
            self.calm_day_started_at = None;
        }
    }
    fn busiest(&mut self, now: i64) {
        let hour = self.opened(now, 3_600);
        let day = self.day(now);
        day.busiest_hour = day.busiest_hour.most(hour);
    }
    fn work(&mut self, now: i64) {
        if let Some(last) = self.last_action_at.replace(now)
            && now - last <= WORK_GAP
        {
            self.calm_seconds += now - last;
        }
        match self.calm_day_started_at {
            Some(start) if now - start < DAY => {}
            started => {
                self.calm_day_started_at = Some(now);
                self.calm_days += i64::from(started.is_some());
                if self.calm_days >= FLOOR_FALLS_AFTER_DAYS {
                    self.calm_days = 0;
                    self.floor = (self.floor / 2).max(1);
                }
            }
        }
        if self.calm_seconds >= FACTOR_FALLS_AFTER {
            self.calm_seconds = 0;
            let lower = (self.factor / 2).max(self.floor);
            if lower < self.factor {
                self.factor = lower;
                self.changed();
            }
        }
    }
    fn changed(&mut self) {
        self.change = self.change.saturating_add(1);
        self.calm_seconds = 0;
    }
    fn day(&mut self, now: i64) -> &mut Day {
        let today = now.div_euclid(DAY);
        self.days
            .retain(|day| (today - day.day).abs() < COUNTED_DAYS);
        let at = match self.days.iter().position(|day| day.day == today) {
            Some(at) => at,
            None => {
                self.days.push(Day {
                    day: today,
                    ..Day::default()
                });
                self.days.len() - 1
            }
        };
        &mut self.days[at]
    }
    fn remember(&mut self, now: i64, computer: Uuid, question: Uuid, wait: Option<Wait>) {
        self.computers.insert(
            computer,
            Computer {
                asked_at: now,
                question,
                wait,
            },
        );
    }
}

#[cfg(test)]
mod tests;
