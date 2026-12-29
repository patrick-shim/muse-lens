//! The shared pace on Instagram: how much all computers together may ask of it, when they
//! rest and how long they wait after a 429, with whatever account of the owner each of them is
//! signed in. No IO and no clock of its own. The server keeps one [`LoginPace`] and decides
//! with its own clock.
//!
//! This only ever reduces the load. Nothing here imitates a person or hides the program.
mod looking;
mod page_loads;
mod run_order;
mod together;
use crate::{
    Error, Result, contracts::web::ProfilePriority, hours::Hours, limits::rate_limit_wait,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use uuid::Uuid;

// Every value to correct after the first weeks of normal use is here. The waits after a
// 429 are in `limits.rs`.

use looking::*;
pub use page_loads::*;
pub use run_order::*;

/// Seconds, and how much may be done in them.
pub type Limits = [(i64, i64); 3];
/// What one of the speeds allows, as the owner chose the days: 100, 300 and 500 posts. In the
/// records of real runs a 429 came mostly after 320 to 1,138 posts in 24 hours, and after every
/// hour above 200. The best day without one had 508.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    pub posts: Limits,
    /// Starts of profiles and scrolls that load more of a list, counted beside the posts. An
    /// estimate.
    pub lists_a_day: i64,
    /// So many of them in a row, and then [`LIST_REST`] seconds without one. The owner chose
    /// five minutes after 1,000 posts, and one of them shows about 12.
    pub lists_in_a_row: i64,
    /// About how long 100 posts take, from a simulation with 12 seconds for a post. To correct
    /// with real runs.
    pub minutes_for_100_posts: u32,
}
const SLOW: Stage = Stage {
    posts: [(600, 15), (3_600, 60), (86_400, 100)],
    lists_a_day: 250,
    lists_in_a_row: 42,
    minutes_for_100_posts: 140,
};
const NORMAL: Stage = Stage {
    posts: [(600, 25), (3_600, 100), (86_400, 300)],
    lists_a_day: 400,
    lists_in_a_row: 70,
    minutes_for_100_posts: 60,
};
const FAST: Stage = Stage {
    posts: [(600, 35), (3_600, 150), (86_400, 500)],
    lists_a_day: LISTS_A_DAY,
    lists_in_a_row: 84,
    minutes_for_100_posts: 30,
};
/// The most of any speed. The apps judge with it whether a list can be read in one day.
pub const LISTS_A_DAY: i64 = 500;
pub const LIST_REST: i64 = 5 * 60;
/// Multiplies the waits of the apps at [`Speed::Slow`].
pub const SLOW_FACTOR: i64 = 2;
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

/// How fast the owner wants to collect, for all computers. None of them passes a wait after
/// a 429, the rests or the slow factor.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Slow,
    Normal,
    /// Up to build 203 this was called the normal one, and there was nothing faster for a day.
    #[default]
    Fast,
}
impl Speed {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];
    pub const fn stage(self) -> Stage {
        match self {
            Self::Slow => SLOW,
            Self::Normal => NORMAL,
            Self::Fast => FAST,
        }
    }
    /// Posts in 24 hours.
    pub const fn posts_a_day(self) -> i64 {
        self.stage().posts[2].1
    }
    /// What was chosen under this name with a server up to build 203. Its normal and its fast
    /// one both had 500 posts in a day, and the owner keeps them.
    pub const fn from_before(self) -> Self {
        match self {
            Self::Slow => Self::Slow,
            Self::Normal | Self::Fast => Self::Fast,
        }
    }
    /// The name under which such a server allows the nearest to this one.
    pub const fn for_before(self) -> Self {
        match self {
            Self::Slow | Self::Normal => Self::Slow,
            Self::Fast => Self::Normal,
        }
    }
}
/// What was opened in some time.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Opened {
    /// Posts, and everything that the owner opened by hand.
    pub posts: i64,
    /// Starts of profiles, and times their list was loaded further.
    pub lists: i64,
}
/// To see whether the limits fit. Holds nothing that names the login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Used {
    pub last_hour: Opened,
    pub last_24_hours: Opened,
    /// The hour with the most of both in the last 30 days.
    pub busiest_hour: Opened,
}

/// What is left of the posts of a day while Instagram is asked more gently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Lowered {
    pub posts_a_day: i64,
    /// Instagram answered with 429. Otherwise its pages only became slow or failed.
    pub refused: bool,
}
impl Lowered {
    /// The same share of another number for a whole day.
    pub fn share(self, whole: i64, speed: Speed) -> i64 {
        whole * self.posts_a_day / speed.posts_a_day()
    }
}

/// The logins that were used in the last day, as the owner sees them.
#[derive(Debug, Clone, Default)]
pub struct Logins {
    pub used: Vec<Used>,
    /// The lowest limit among them.
    pub lowered: Option<Lowered>,
    /// When the next post may be opened. Only for a single login, as it differs between them.
    pub posts_from: Option<i64>,
    pub counted: Counting,
}
/// What fills the limits of a day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counting {
    pub opened: Opened,
    /// The posts that may be opened by now, with the hours of the day so far.
    pub posts: i64,
    /// The owner let it begin anew here, within the last 24 hours.
    pub from: Option<i64>,
}
impl Logins {
    pub fn new(logins: impl IntoIterator<Item = LoginPace>, now: i64) -> Self {
        let logins: Vec<_> = logins.into_iter().collect();
        let counted = logins.first().map(|pace| pace.counting(now));
        let logins = logins.into_iter().filter_map(|pace| {
            let used = pace.used(now);
            (used.last_24_hours != Opened::default()).then_some((used, pace))
        });
        let (used, paces): (Vec<_>, Vec<_>) = logins.unzip();
        Self {
            used,
            counted: counted.unwrap_or_default(),
            lowered: paces
                .iter()
                .filter_map(LoginPace::lowered)
                .min_by_key(|lowered| lowered.posts_a_day),
            posts_from: match &paces[..] {
                [pace] => pace.posts_from(now),
                _ => None,
            },
        }
    }
}

/// What an app wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wanted {
    /// Open one post. Needs one permit each time. Apps up to 0.00.14 also ask this for a
    /// profile or a scroll.
    Action,
    /// Open a profile, or scroll once for more of its list. Needs one permit each time, from its own limits.
    List,
    /// Change slides and fetch photos of the open page. Not counted.
    Photos,
    /// Nothing. Only report, and hear whether an action would have to wait.
    Nothing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// Enough actions for now.
    Limit,
    /// Ten minutes after fifty minutes of work.
    Rest,
    /// Instagram asked to slow down.
    SlowDown,
    /// Instagram asked again after the last automatic resume. The owner decides.
    Stopped,
}
/// Which limit makes the posts wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Limited {
    /// The posts of a day are all opened.
    Day,
    /// So are the fewer that a refusal by Instagram leaves.
    DayLowered,
    /// The owner's hours are closed.
    Hours,
}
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
    /// The hour with the most until any moment of this day.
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
        Used {
            last_hour: self.opened(now, 3_600),
            last_24_hours: self.opened(now, DAY),
            busiest_hour: self
                .days
                .iter()
                .map(|day| day.busiest_hour)
                .max_by_key(|hour| hour.posts + hour.lists)
                .unwrap_or_default(),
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
        if self.computers.get(&computer).map(|c| c.question) != Some(question) {
            self.take(now, report);
        }
        let mut allowance = self.look(now, wanted, gentler);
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
                rest_at: self.work_started_at.map(|start| start + WORK),
                factor: self.factor_for(gentler),
                change: self.change,
                ..allowance
            };
        }
        let wait = allowance.wait;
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
        if self.stopped && round >= self.round {
            self.stopped = false;
            self.resumes = 0;
        }
        let allowance = self.look(now, Wanted::Nothing, false);
        self.remember(now, computer, question, allowance.wait);
        allowance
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
        if hour.posts + hour.lists > day.busiest_hour.posts + day.busiest_hour.lists {
            day.busiest_hour = hour;
        }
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
