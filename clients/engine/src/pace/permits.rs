//! This computer's side of the shared pace. It asks the server for a permit before each
//! page and scroll, tells it what the pages asked of Instagram and how quickly they came,
//! and does nothing on Instagram during a wait. The rules are in [`muselens_core::collection::pace`].
//!
//! It only ever makes the run slower. Without an answer there is no permit.
mod kept;
mod parties;
mod telling;
mod waiting;
use crate::waiting::wake::Instant;
use crate::{
    app::{bootstrap, pipe::NativePipe},
    base::{
        cooldown::Hold,
        error::{Error, Kind, RateLimitSource, Result},
        shown::Pause,
        strict_json,
    },
    server::api::ApiClient,
    waiting::cancellation::Cancellation,
};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use muselens_core::base::situations::News;
use muselens_core::{
    collection::pace::{KEEP_PAGE, PageLoads, WaitReason, Wanted, when_it_fits},
    contracts::{
        Validate,
        pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest, PaceWait},
    },
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use uuid::Uuid;

pub(crate) use kept::Until;
use kept::*;
pub(crate) use parties::*;
use telling::*;
use waiting::*;

/// How long a question is repeated when the server gives no answer.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// More than a list ever needs.
const MOST_LOADS: i64 = 10_000;
/// The job's lease goes on during this report, but the browser stands on the refused page.
const REPORT_PATIENCE: Duration = Duration::from_secs(45);
/// How often a long wait or one for a limit looks for a reason to end early.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// How often a long wait down a list asks for the list again, as it may end early.
const ASK_AGAIN: Duration = Duration::from_secs(60);
/// Ends of a wait so close together are the same one.
const SAME_END: Duration = Duration::from_secs(10);
/// The time between two posts of an hour is no news, also at the slowest pace.
const BETWEEN_POSTS: u64 = 10 * 60;
/// So soon a rest between two posts ends when the app wants to be replaced.
const HEARS_THE_APP: Duration = Duration::from_secs(5);
/// A permit that is almost over when its answer comes is not used.
const LEAST_PERMIT: Duration = Duration::from_secs(2);
/// The server counts on [`KEEP_PAGE`]. A little more is for the way of its answer.
const KEEP_LIST_WAIT: u64 = KEEP_PAGE as u64 + 100;
/// The rest after a page that asked to try again later without a reason, in seconds, and how long
/// a second one then counts as a refusal.
const UNCLEAR_REST: u64 = 10 * 60;
const UNCLEAR_COUNTS: Duration = Duration::from_secs(2 * 60 * 60);
/// Several answers with 429 so close together are one.
const SAME_SLOW_DOWN_MS: u64 = 10 * 60 * 1000;
/// Most that one question may report.
const MOST_BY_HAND: u64 = 1_000;
const MOST_REQUESTS: u64 = 1_000_000;
const LONGEST_RETRY_AFTER: u64 = 7 * 86_400;
const MOST_STORED: usize = 4 * 1024 * 1024;

/// When a list is left to another visit instead of waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leaves {
    Never,
    /// Only when no day is enough for it. Every other list needs somebody who waits for it.
    OutOfReach,
    /// Also when the wait is long.
    ForLong,
}
/// The page of a list is not kept for so long, and the job would be given back.
pub(crate) fn is_long(seconds: u64) -> bool {
    seconds > KEEP_LIST_WAIT
}

/// What an app asks the server.
#[derive(Clone, Copy)]
struct Question {
    wants: Wanted,
    gentler: bool,
    /// It is about to begin a list that shows something new after so many loads.
    long_list: Option<i64>,
}
impl Question {
    const fn of(wants: Wanted, gentler: bool) -> Self {
        Self {
            wants,
            gentler,
            long_list: None,
        }
    }
}

/// Who began a run.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Begun {
    /// The owner, just now.
    Asked,
    /// The app, after a wait and for the same login.
    Resumed,
    /// The app, for example on the day of a set of profiles or after it was opened again.
    Unasked,
}

pub struct Pace {
    server: Box<dyn Server>,
    host: Arc<dyn Host>,
    /// None only in tests of the browser work.
    path: Option<PathBuf>,
    /// Also puts the questions of this computer in order.
    stored: tokio::sync::Mutex<Stored>,
    current: Mutex<Option<Current>>,
    /// The login that this run began with. Another one goes on only when the owner says so.
    began: Mutex<Option<String>>,
    live: Mutex<Live>,
    /// The end of the wait that the owner was told last.
    told: Mutex<Option<(WaitReason, Wanted, Instant)>>,
    /// When a page last asked to try again later without a reason.
    unclear: Mutex<Option<Instant>>,
    /// Without the time between two actions.
    #[cfg(all(test, unix))]
    pub(crate) hurried: bool,
    /// How many seconds a wait of more than ten minutes takes. The shorter ones take none.
    #[cfg(all(test, unix))]
    pub(crate) long_waits: Option<f64>,
}
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Pace {
    pub fn open(api: &ApiClient, pipe: Arc<NativePipe>, path: PathBuf) -> Result<Self> {
        Self::with(Box::new(api.clone()), pipe, path)
    }
    pub(crate) fn with(
        server: Box<dyn Server>,
        host: Arc<dyn Host>,
        path: PathBuf,
    ) -> Result<Self> {
        Ok(Self {
            server,
            host,
            stored: tokio::sync::Mutex::new(load(&path)?),
            path: Some(path),
            current: Mutex::new(None),
            began: Mutex::new(None),
            live: Mutex::new(Live {
                factor: 1,
                rest: None,
            }),
            told: Mutex::new(None),
            unclear: Mutex::new(None),
            #[cfg(all(test, unix))]
            hurried: false,
            #[cfg(all(test, unix))]
            long_waits: None,
        })
    }
    /// Requests of the pages that failed while the app was open this time. A scan compares
    /// it from before and after its way down, unless the first value changed meanwhile.
    /// None when this app does not count them.
    pub async fn failed_requests(&self) -> Result<Option<(Uuid, u64)>> {
        let facts = self.host.facts().await?;
        Ok(facts.failed.map(|failed| (facts.session, failed)))
    }
    /// Multiplies the app's own waits.
    pub(crate) fn factor(&self) -> f64 {
        locked(&self.live).factor.max(1) as f64
    }
    #[cfg(all(test, unix))]
    fn unsaved(mut self) -> Self {
        self.path = None;
        self
    }
    fn save(&self, stored: &Stored) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(stored).map_err(crate::base::error::protocol)?;
        bootstrap::atomic_private(path, &bytes, true)
    }

    /// The app is replaced now. Its next version may go on by itself for the same login.
    pub(crate) async fn leave_for_update(&self) -> Result<()> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        stored.held = Some(login.mark);
        self.save(&stored)
    }

    /// Before the first claim of a run. A run that the app resumed by itself never goes
    /// on for another login, and only one that the owner asked for goes on after the last
    /// automatic resume.
    pub(crate) async fn start(
        &self,
        begun: Begun,
        has_job: bool,
        cancel: &Cancellation,
    ) -> Result<()> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        let same = match &stored.held {
            Some(held) => *held == login.mark,
            // A wait from before 0.00.91. No other login was ever used here.
            None => stored.logins.len() == 1,
        };
        if begun == Begun::Resumed && !same {
            return Err(Error::new(Kind::OtherLogin));
        }
        *locked(&self.began) = Some(login.mark.clone());
        let (mut answer, mut sent) = self
            .question(
                &mut stored,
                &login,
                Question::of(Wanted::Nothing, false),
                cancel,
            )
            .await?;
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if begun == Begun::Asked && is_stopped(&answer) && known.stopped_shown == Some(answer.round)
        {
            // The owner started this run after the app had said that nothing continues.
            let key = Uuid::new_v4();
            (answer, sent) = self
                .send(PATIENCE, cancel, || {
                    self.server.go_on(
                        key,
                        PaceGoOnRequest {
                            login: login.number.clone(),
                            round: answer.round,
                        },
                    )
                })
                .await?;
            self.learn(&mut stored, &login, &answer, sent)?;
        }
        let Some(hold) = held(&answer, sent) else {
            return Ok(());
        };
        // Without a job the app has nothing to resume later. The first action then waits. It
        // does so for a limit, too: the list may still be read when no more posts may be
        // opened, and a job that an app left behind when it was killed is given back properly.
        if hold.keeps_job()
            || (hold.seconds.is_some() && (!has_job || hold.reason == WaitReason::Limit))
        {
            return Ok(());
        }
        Err(self.leave(&mut stored, &login, hold)?)
    }

    /// For a list of profiles: tell the server what happened by hand meanwhile, and learn
    /// the last round before the owner goes on. The list does not depend on it.
    pub async fn refresh(&self, cancel: &Cancellation) -> Result<()> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        let work = self.question(
            &mut stored,
            &login,
            Question::of(Wanted::Nothing, false),
            cancel,
        );
        match tokio::time::timeout(Duration::from_secs(10), work).await {
            Ok(result) => result.map(|_| ()),
            Err(_) => Err(Error::new(Kind::Transport)),
        }
    }

    /// One page or one scroll for more of a list, to start before the returned time. A list
    /// waits for a limit of up to an hour with its page and job.
    pub(crate) async fn permit(
        &self,
        wants: Wanted,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<Until> {
        let mut late = 0;
        loop {
            let (answer, sent) = self.ask(wants, gentler, cancel).await?;
            if answer.granted {
                *locked(&self.told) = None;
                let until = answer
                    .use_within_seconds
                    .map(|seconds| Until::since(sent, seconds))
                    .ok_or_else(|| Error::new(Kind::Protocol).at_operation("pace.ask"))?;
                if until.left() >= LEAST_PERMIT {
                    return Ok(until);
                }
                // The next rest cuts the last permits short. Ask again when it began.
                if let Some(rest) = answer
                    .rest_in_seconds
                    .filter(|seconds| *seconds <= LEAST_PERMIT.as_secs() as i64)
                {
                    let rest = Until::since(sent, rest).left();
                    cancel.wait(rest.as_secs_f64() + 1.0).await?;
                    continue;
                }
                late += 1;
                if late == 5 {
                    return Err(Error::new(Kind::Transport).at_operation("pace.ask"));
                }
                cancel.wait(f64::from(late)).await?;
                continue;
            }
            self.sit_out(&answer, sent, (wants, gentler), cancel)
                .await?;
        }
    }
    /// Before a list is read that shows something new only after so many loads. When it would be cut
    /// off before that, it waits for a time from which it gets that far, or for the best one. Then
    /// the server hears that it begins, and tells the other computers that these loads are taken. A
    /// server up to 0.00.94 knows none of it, and one of 0.00.95 does not keep them.
    /// The answer is false when it is left instead, which costs nothing.
    pub(crate) async fn list_fits(
        &self,
        loads: i64,
        leaves: Leaves,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<bool> {
        let mut asked = Question::of(Wanted::Nothing, gentler);
        loop {
            let (mut answer, sent) = self.ask_that(asked, cancel).await?;
            let ahead = answer.lists_ahead.take().unwrap_or_default();
            let Some(time) = when_it_fits(&ahead, loads) else {
                return Ok(true);
            };
            let never = ahead.iter().all(|time| time.lists < loads);
            let left = match leaves {
                Leaves::Never => false,
                Leaves::OutOfReach => never,
                Leaves::ForLong => never || is_long(time.in_seconds.unsigned_abs()),
            };
            if left {
                return Ok(false);
            }
            if time.in_seconds == 0 {
                if asked.long_list.is_some() || answer.keeps_long_lists != Some(true) {
                    return Ok(true);
                }
                asked.long_list = Some(loads.clamp(1, MOST_LOADS));
                continue;
            }
            answer.wait = Some(PaceWait {
                reason: WaitReason::Limit,
                seconds: Some(time.in_seconds),
                until: None,
            });
            self.sit_out(&answer, sent, (Wanted::List, gentler), cancel)
                .await?;
        }
    }
    /// True while slides and photos of the open page need no question.
    pub(crate) fn at_work(&self) -> bool {
        locked(&self.live).rest.is_some_and(|rest| !rest.over())
    }
    /// Before each slide and photo. Asks only when the rest began.
    pub(crate) async fn photos(&self, gentler: bool, cancel: &Cancellation) -> Result<()> {
        if self.at_work() {
            return Ok(());
        }
        self.photos_now(gentler, cancel).await
    }
    /// The same with a question in any case, which also tells what the app saw meanwhile.
    pub(crate) async fn photos_now(&self, gentler: bool, cancel: &Cancellation) -> Result<()> {
        loop {
            let (answer, sent) = self.ask(Wanted::Photos, gentler, cancel).await?;
            if answer.granted {
                return Ok(());
            }
            self.sit_out(&answer, sent, (Wanted::Photos, gentler), cancel)
                .await?;
        }
    }

    /// A page of Instagram answered after this time, or with an error. Reported with the
    /// next question.
    pub(crate) async fn page_answered(&self, time: Option<Duration>) {
        let Some(login) = locked(&self.current).clone() else {
            return;
        };
        let mut stored = self.stored.lock().await;
        let known = stored.logins.entry(login.mark).or_default();
        let milliseconds = time.map(|time| u32::try_from(time.as_millis()).unwrap_or(u32::MAX));
        if known
            .loads
            .answered(Utc::now().timestamp(), known.change, milliseconds)
        {
            known.sign = Some(known.change);
        }
    }
    /// A post was finished.
    pub(crate) async fn progressed(&self) {
        let Some(login) = locked(&self.current).clone() else {
            return;
        };
        let mut stored = self.stored.lock().await;
        stored.logins.entry(login.mark).or_default().progress = true;
        // Also when the app is closed before the next question. It is repeated otherwise.
        let _ = self.save(&stored);
    }

    /// A page asked to try again later and gave no reason. Rests, so that one more look may tell
    /// whether something of Instagram's own had failed. False when this is no longer the first:
    /// then it counts as a refusal.
    pub(crate) async fn rest_once(&self, cancel: &Cancellation) -> Result<bool> {
        let before = locked(&self.unclear).replace(Instant::now());
        if before.is_some_and(|before| before.elapsed() < UNCLEAR_COUNTS) {
            return Ok(false);
        }
        let text =
            "Instagram asks to try again later without a reason. Resting, then looking once more.";
        self.host.tell(News::NoticeUnclear, text, true).await?;
        self.host
            .rest(Pause::Rest, Wanted::Action, UNCLEAR_REST)
            .await;
        let seconds = UNCLEAR_REST as f64;
        #[cfg(all(test, unix))]
        let seconds = if self.hurried { 0.0 } else { seconds };
        cancel.wait(seconds).await?;
        Ok(true)
    }
    /// Instagram answered with 429. Gives the wait, or none when the server could not be
    /// told. It is then told before anything else is asked.
    pub(crate) async fn rate_limited(
        &self,
        source: Option<RateLimitSource>,
        cancel: &Cancellation,
    ) -> Option<Hold> {
        let mut stored = self.stored.lock().await;
        let login = match self.observe(&mut stored).await {
            Ok(login) => login,
            // Signed out by Instagram at the same moment, or no app to ask.
            Err(_) => locked(&self.current).clone()?,
        };
        let photo = match source {
            Some(RateLimitSource::Photo { retry_after_at_ms }) => retry_after_at_ms,
            _ => None,
        };
        let now = now_ms();
        stored.slow_down_at_ms = now;
        self.note_slow_down(&mut stored, &login, now, photo);
        stored.held = Some(login.mark.clone());
        // Kept first: the app may be closed at any time.
        self.save(&stored).ok()?;
        let answer =
            tokio::time::timeout(REPORT_PATIENCE, self.deliver(&mut stored, &login, cancel))
                .await
                .ok()?
                .ok()??;
        let hold = held(&after_slow_down(answer.0), answer.1)?;
        self.leave(&mut stored, &login, hold).ok()?;
        Some(hold)
    }

    async fn ask(
        &self,
        wants: Wanted,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<(PaceAnswer, Sent)> {
        self.ask_that(Question::of(wants, gentler), cancel).await
    }
    async fn ask_that(&self, asked: Question, cancel: &Cancellation) -> Result<(PaceAnswer, Sent)> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        if (locked(&self.began).as_ref()).is_some_and(|began| *began != login.mark) {
            return Err(Error::new(Kind::OtherLogin));
        }
        self.question(&mut stored, &login, asked, cancel).await
    }
    /// Take over what the app counted since the last look.
    async fn observe(&self, stored: &mut Stored) -> Result<Current> {
        let facts = self.host.facts().await?;
        let Some(number) = facts.login else {
            *locked(&self.current) = None;
            return Err(Error::new(Kind::Login));
        };
        let current = Current {
            mark: self.server.mark(&number)?,
            number,
        };
        if stored.session != Some(facts.session) {
            stored.session = Some(facts.session);
            stored.requests = 0;
            stored.by_hand = 0;
        }
        let known = stored.logins.entry(current.mark.clone()).or_default();
        known.requests += facts.requests.saturating_sub(stored.requests);
        known.by_hand += facts.by_hand.saturating_sub(stored.by_hand);
        stored.requests = facts.requests;
        stored.by_hand = facts.by_hand;
        if let Some(seen) = facts.slow_down
            && seen.at_ms != stored.slow_down_at_ms
            // The clock may have been ahead during the last one.
            && (seen.at_ms > stored.slow_down_at_ms || stored.slow_down_at_ms > now_ms())
        {
            let same = seen.at_ms.abs_diff(stored.slow_down_at_ms) <= SAME_SLOW_DOWN_MS;
            stored.slow_down_at_ms = seen.at_ms;
            if same {
                self.note_longer_wait(stored, &current, seen.retry_after_at_ms);
            } else {
                self.note_slow_down(stored, &current, seen.at_ms, seen.retry_after_at_ms);
            }
        }
        *locked(&self.current) = Some(current.clone());
        Ok(current)
    }
    async fn question(
        &self,
        stored: &mut Stored,
        login: &Current,
        asked: Question,
        cancel: &Cancellation,
    ) -> Result<(PaceAnswer, Sent)> {
        let limited = self.deliver(stored, login, cancel).await?.is_some();
        let (answer, sent) = self.report(stored, login, asked, cancel).await?;
        Ok(match limited {
            true => (after_slow_down(answer), sent),
            false => (answer, sent),
        })
    }
    /// Repeat one question until there is an answer. The limits of the answer count from
    /// the attempt that was answered.
    async fn send<'a>(
        &'a self,
        patience: Duration,
        cancel: &Cancellation,
        call: impl Fn() -> BoxFuture<'a, Result<PaceAnswer>>,
    ) -> Result<(PaceAnswer, Sent)> {
        let started = Instant::now();
        let mut pause = 1.0;
        let mut told = false;
        loop {
            cancel.check()?;
            let sent = (Instant::now(), crate::waiting::wake::now());
            let result = tokio::select! {
                result = call() => result,
                _ = cancel.cancelled() => {
                    cancel.check()?;
                    return Err(Error::new(Kind::Stopped));
                }
            };
            match result {
                Ok(answer) => return Ok((answer, sent)),
                Err(error) if error.retryable() && started.elapsed() < patience => {
                    if !std::mem::replace(&mut told, true) {
                        let _ = self
                            .host
                            .tell(
                                News::ServerAwaited,
                                "Waiting for the server before the next step on Instagram.",
                                true,
                            )
                            .await;
                    }
                    cancel.wait(pause).await?;
                    pause = f64::min(pause * 2.0, 30.0);
                }
                Err(error) => return Err(error),
            }
        }
    }
}
/// When the question went out, on both clocks.
type Sent = (Instant, DateTime<Utc>);

#[cfg(all(test, unix))]
pub(crate) mod tests;
