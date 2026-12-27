//! This computer's side of the shared pace. It asks the server for a permit before each
//! page and scroll, tells it what the pages asked of Instagram and how quickly they came,
//! and does nothing on Instagram during a wait. The rules are in [`muselens_core::pace`].
//!
//! It only ever makes the run slower. Without an answer there is no permit.
use crate::wake::Instant;
use crate::{
    api::ApiClient,
    bootstrap,
    cooldown::Hold,
    error::{Error, Kind, RateLimitSource, Result},
    lease::Cancellation,
    pipe::NativePipe,
    strict_json,
};
use chrono::Utc;
use futures_util::future::BoxFuture;
use muselens_core::situations::News;
use muselens_core::{
    contracts::{
        Validate,
        pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest},
    },
    pace::{PageLoads, WaitReason, Wanted},
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use uuid::Uuid;

/// How long a question is repeated when the server gives no answer.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// The job's lease goes on during this report, but the browser stands on the refused page.
const REPORT_PATIENCE: Duration = Duration::from_secs(45);
/// How often a long wait or one for a limit looks for a reason to end early.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// A permit that is almost over when its answer comes is not used.
const LEAST_PERMIT: Duration = Duration::from_secs(2);
/// Halfway down a list the page is kept through every limit of an hour. The job would
/// start at the top of the list again, and a long one would then never come to its end.
const KEEP_LIST_WAIT: u64 = 3_700;
/// Several answers with 429 so close together are one.
const SAME_SLOW_DOWN_MS: u64 = 10 * 60 * 1000;
/// Most that one question may report.
const MOST_BY_HAND: u64 = 1_000;
const MOST_REQUESTS: u64 = 1_000_000;
const LONGEST_RETRY_AFTER: u64 = 7 * 86_400;
const MOST_STORED: usize = 4 * 1024 * 1024;

/// The routes of the server. The key names one question, also when it is repeated.
pub(crate) trait Server: Send + Sync {
    fn ask(&self, key: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>>;
    fn slow_down(
        &self,
        key: Uuid,
        request: PaceSlowDownRequest,
    ) -> BoxFuture<'_, Result<PaceAnswer>>;
    fn go_on(&self, key: Uuid, request: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>>;
    /// Whether the server wants every job to pause, so that it can be replaced.
    fn updates(&self) -> BoxFuture<'_, bool>;
    /// A name for a login that nobody can turn back into its number without the
    /// credential of this app. Only this name is stored.
    fn mark(&self, login: &str) -> Result<String>;
}
/// What only the app around the engine sees.
pub(crate) trait Host: Send + Sync {
    fn facts(&self) -> BoxFuture<'_, Result<Facts>>;
    fn tell<'a>(&'a self, news: News, message: &'a str, warning: bool)
    -> BoxFuture<'a, Result<()>>;
    /// Whether the app wants to be replaced.
    fn updates(&self) -> bool;
    /// The screen counts this wait down.
    fn rest(&self, reason: WaitReason, seconds: u64) -> BoxFuture<'_, ()>;
}

/// Totals since the app was opened. A new `session` starts them again.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Facts {
    pub v: u8,
    pub session: Uuid,
    /// Number of the signed-in account. None when nobody is signed in.
    pub login: Option<String>,
    pub requests: u64,
    /// Pages and their data that were refused or got no answer. Photos and statistics are
    /// not among them. None when this app does not count them.
    #[serde(default)]
    pub failed: Option<u64>,
    pub by_hand: u64,
    pub slow_down: Option<SeenSlowDown>,
    /// The last page got no answer at all, and nothing did since.
    #[serde(default)]
    pub unreachable: bool,
}
/// The last 429 that a page of the app's browser received, by hand or not.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeenSlowDown {
    pub at_ms: u64,
    pub retry_after_at_ms: Option<u64>,
}

impl ApiClient {
    async fn pace(&self, route: &str, key: Uuid, body: Value) -> Result<PaceAnswer> {
        let value = self
            .request(
                Method::POST,
                &format!("/api/v1/pace/{route}"),
                Some(&body),
                Some(key),
                false,
            )
            .await
            .map_err(|error| {
                error.at_operation(match route {
                    "ask" => "pace.ask",
                    "slow-down" => "pace.slow_down",
                    _ => "pace.go_on",
                })
            })?
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        PaceAnswer::decode(value).map_err(Into::into)
    }
}
fn encoded(request: impl Serialize) -> Result<Value> {
    serde_json::to_value(request).map_err(crate::error::protocol)
}
impl Server for ApiClient {
    fn ask(&self, key: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("ask", key, encoded(request)?).await })
    }
    fn slow_down(
        &self,
        key: Uuid,
        request: PaceSlowDownRequest,
    ) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("slow-down", key, encoded(request)?).await })
    }
    fn go_on(&self, key: Uuid, request: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("go-on", key, encoded(request)?).await })
    }
    fn updates(&self) -> BoxFuture<'_, bool> {
        // An older server does not know the question, and a lost answer costs nothing.
        Box::pin(async move {
            let updates = crate::make_way::updates(self).await;
            updates.is_ok_and(|updates| updates.make_way)
        })
    }
    fn mark(&self, login: &str) -> Result<String> {
        self.login_mark(login)
    }
}
impl Host for NativePipe {
    fn facts(&self) -> BoxFuture<'_, Result<Facts>> {
        Box::pin(async move {
            let reply = self.request(0, "pace_facts", json!({}), 15.0).await?;
            let facts: Facts = serde_json::from_value(strict_json::parse(reply.as_bytes(), 4096)?)
                .map_err(crate::error::protocol)?;
            let number = |login: &String| {
                (1..=20).contains(&login.len())
                    && !login.starts_with('0')
                    && login.bytes().all(|byte| byte.is_ascii_digit())
            };
            if facts.v != 1 || facts.login.as_ref().is_some_and(|login| !number(login)) {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(facts)
        })
    }
    fn tell<'a>(
        &'a self,
        news: News,
        message: &'a str,
        warning: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.news(news, None, message, warning))
    }
    fn updates(&self) -> bool {
        self.app_waits()
    }
    fn rest(&self, reason: WaitReason, seconds: u64) -> BoxFuture<'_, ()> {
        Box::pin(self.show_pause(reason.into(), Duration::from_secs(seconds)))
    }
}

/// A time that is over as soon as one of two clocks says so. The first one cannot be set
/// but may stand still while the computer sleeps. The second one is the opposite.
#[derive(Clone, Copy)]
pub(crate) struct Until {
    steady: Instant,
    wall: SystemTime,
}
impl Until {
    fn since(sent: Sent, seconds: i64) -> Self {
        let time = Duration::from_secs(seconds.max(0) as u64);
        Self {
            steady: sent.0 + time,
            wall: sent.1 + time,
        }
    }
    fn left(self) -> Duration {
        self.steady.saturating_duration_since(Instant::now()).min(
            self.wall
                .duration_since(SystemTime::now())
                .unwrap_or_default(),
        )
    }
    pub(crate) fn over(self) -> bool {
        self.left().is_zero()
    }
}

/// A 429 that the server does not know yet. Nothing is asked before it does.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlowDown {
    key: Uuid,
    /// None while this computer has to ask for the last one first.
    round: Option<i64>,
    retry_after_at_ms: Option<u64>,
    progress: bool,
}
/// Kept for each login that was used here.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    /// When the server last answered about this login. Another computer may have met a 429
    /// after that.
    answered_at_ms: u64,
    round: i64,
    change: i64,
    loads: PageLoads,
    /// Not reported yet, like the two after it.
    by_hand: u64,
    requests: u64,
    sign: Option<i64>,
    /// A post was finished since the round.
    progress: bool,
    slow_down: Option<SlowDown>,
    /// The last one that the server knows: its round and the time that Instagram named.
    told: Option<(i64, u64)>,
    /// The owner saw that nothing continues by itself since this round.
    stopped_shown: Option<i64>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    /// The totals of the app that are already counted.
    session: Option<Uuid>,
    requests: u64,
    by_hand: u64,
    /// The last 429 that is already reported.
    slow_down_at_ms: u64,
    /// Whose wait ended the last run. Only this login may continue by itself.
    held: Option<String>,
    logins: BTreeMap<String, Login>,
}
/// The signed-in account now.
#[derive(Clone)]
struct Current {
    number: String,
    mark: String,
}
#[derive(Clone, Copy)]
struct Live {
    factor: i64,
    rest: Option<Until>,
}

pub struct Pace {
    server: Box<dyn Server>,
    host: Arc<dyn Host>,
    /// None only in tests of the browser work.
    path: Option<PathBuf>,
    /// Also puts the questions of this computer in order.
    stored: tokio::sync::Mutex<Stored>,
    current: Mutex<Option<Current>>,
    live: Mutex<Live>,
    /// The server does not count lists on their own.
    without_lists: AtomicBool,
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
            live: Mutex::new(Live {
                factor: 1,
                rest: None,
            }),
            without_lists: AtomicBool::new(false),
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
        let bytes = serde_json::to_vec(stored).map_err(crate::error::protocol)?;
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
    /// on for another login, and never after the last automatic resume.
    pub(crate) async fn start(
        &self,
        automatic: bool,
        has_job: bool,
        cancel: &Cancellation,
    ) -> Result<()> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        if automatic && stored.held.as_ref() != Some(&login.mark) {
            return Err(Error::new(Kind::Login));
        }
        let (mut answer, mut sent) = self
            .question(&mut stored, &login, Wanted::Nothing, false, cancel)
            .await?;
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if !automatic && is_stopped(&answer) && known.stopped_shown == Some(answer.round) {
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
        // Without a job the app has nothing to resume later. The first action then waits.
        if hold.keeps_job() || (!has_job && hold.seconds.is_some()) {
            return Ok(());
        }
        Err(self.leave(&mut stored, &login, hold)?)
    }

    /// For a list of profiles: tell the server what happened by hand meanwhile, and learn
    /// the last round before the owner goes on. The list does not depend on it.
    pub async fn refresh(&self, cancel: &Cancellation) -> Result<()> {
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        let work = self.question(&mut stored, &login, Wanted::Nothing, false, cancel);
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
                let until = answer
                    .use_within_seconds
                    .map(|seconds| Until::since(sent, seconds))
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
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
        let mut stored = self.stored.lock().await;
        let login = self.observe(&mut stored).await?;
        self.question(&mut stored, &login, wants, gentler, cancel)
            .await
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
    fn note_slow_down(
        &self,
        stored: &mut Stored,
        login: &Current,
        at_ms: u64,
        retry_after: Option<u64>,
    ) {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        // With an old round the server would take it for one that it knows.
        let recent = at_ms <= known.answered_at_ms.saturating_add(SAME_SLOW_DOWN_MS);
        let (round, progress) = (recent.then_some(known.round), known.progress);
        let waiting = known.slow_down.get_or_insert_with(|| SlowDown {
            key: Uuid::new_v4(),
            round,
            retry_after_at_ms: None,
            progress,
        });
        waiting.retry_after_at_ms = waiting.retry_after_at_ms.max(retry_after);
        known.progress = false;
        locked(&self.live).rest = None;
    }
    /// The same 429 again, but now Instagram named a later time. Its old round tells the
    /// server that only the wait is new.
    fn note_longer_wait(&self, stored: &mut Stored, login: &Current, retry_after: Option<u64>) {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if let Some(waiting) = &mut known.slow_down {
            waiting.retry_after_at_ms = waiting.retry_after_at_ms.max(retry_after);
        } else if let (Some((round, told)), Some(asked)) = (known.told, retry_after)
            && asked > told
        {
            known.slow_down = Some(SlowDown {
                key: Uuid::new_v4(),
                round: Some(round),
                retry_after_at_ms: Some(asked),
                progress: false,
            });
        }
    }
    /// Tell the server about a 429 that it does not know.
    async fn deliver(
        &self,
        stored: &mut Stored,
        login: &Current,
        cancel: &Cancellation,
    ) -> Result<Option<(PaceAnswer, Sent)>> {
        let waiting = stored
            .logins
            .get(&login.mark)
            .and_then(|known| known.slow_down.clone());
        let Some(waiting) = waiting else {
            return Ok(None);
        };
        let round = match waiting.round {
            Some(round) => round,
            None => {
                let (answer, _) = self
                    .report(stored, login, Wanted::Nothing, false, cancel)
                    .await?;
                answer.round
            }
        };
        if let Some(known) = stored.logins.get_mut(&login.mark)
            && let Some(waiting) = &mut known.slow_down
        {
            waiting.round = Some(round);
        }
        self.save(stored)?;
        let (answer, sent) = self
            .send(PATIENCE, cancel, || {
                // What is left of it when this message goes out.
                let left = waiting
                    .retry_after_at_ms
                    .map(|at| (at.saturating_sub(now_ms()).div_ceil(1000)).min(LONGEST_RETRY_AFTER))
                    .filter(|seconds| *seconds > 0);
                self.server.slow_down(
                    waiting.key,
                    PaceSlowDownRequest {
                        login: login.number.clone(),
                        round,
                        retry_after_seconds: left.map(|seconds| seconds as i64),
                        progress: waiting.progress,
                    },
                )
            })
            .await?;
        if let Some(known) = stored.logins.get_mut(&login.mark) {
            known.slow_down = None;
            known.told = Some((round, waiting.retry_after_at_ms.unwrap_or(0)));
        }
        self.learn(stored, login, &answer, sent)?;
        Ok(Some((answer, sent)))
    }
    async fn question(
        &self,
        stored: &mut Stored,
        login: &Current,
        wants: Wanted,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<(PaceAnswer, Sent)> {
        let limited = self.deliver(stored, login, cancel).await?.is_some();
        let (answer, sent) = self.report(stored, login, wants, gentler, cancel).await?;
        Ok(match limited {
            true => (after_slow_down(answer), sent),
            false => (answer, sent),
        })
    }
    async fn report(
        &self,
        stored: &mut Stored,
        login: &Current,
        wants: Wanted,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<(PaceAnswer, Sent)> {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        let by_hand = known.by_hand.min(MOST_BY_HAND);
        let requests = known.requests.min(MOST_REQUESTS);
        let mut request = PaceAskRequest {
            login: login.number.clone(),
            wants,
            gentler,
            by_hand: by_hand as i64,
            requests: requests as i64,
            sign_since_change: known.sign,
            progress_since_round: known.progress.then_some(known.round),
        };
        let key = Uuid::new_v4();
        if wants == Wanted::List && self.without_lists.load(Ordering::Relaxed) {
            request.wants = Wanted::Action;
        }
        let mut result = self
            .send(PATIENCE, cancel, || self.server.ask(key, request.clone()))
            .await;
        if request.wants == Wanted::List
            && result
                .as_ref()
                .is_err_and(|error| error.status == Some(422))
        {
            // A server up to 0.00.14 counts a scroll like a page.
            request.wants = Wanted::Action;
            let key = Uuid::new_v4();
            result = self
                .send(PATIENCE, cancel, || self.server.ask(key, request.clone()))
                .await;
            self.without_lists.store(result.is_ok(), Ordering::Relaxed);
        }
        let (answer, sent) = result?;
        let known = stored.logins.entry(login.mark.clone()).or_default();
        known.by_hand -= by_hand;
        known.requests -= requests;
        known.sign = None;
        known.progress = false;
        if answer.granted {
            stored.held = None;
        }
        self.learn(stored, login, &answer, sent)?;
        Ok((answer, sent))
    }
    fn learn(
        &self,
        stored: &mut Stored,
        login: &Current,
        answer: &PaceAnswer,
        sent: Sent,
    ) -> Result<()> {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        known.round = answer.round;
        known.change = answer.change;
        known.answered_at_ms = now_ms();
        {
            let mut live = locked(&self.live);
            live.factor = answer.factor;
            // A question that was not granted allows nothing, so it ends no rest either.
            if let Some(seconds) = answer.rest_in_seconds.filter(|_| answer.granted) {
                live.rest = Some(Until::since(sent, seconds));
            } else if answer
                .wait
                .as_ref()
                .is_some_and(|wait| wait.reason != WaitReason::Limit)
            {
                live.rest = None;
            }
        }
        self.save(stored)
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
            let sent = (Instant::now(), SystemTime::now());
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
    async fn sit_out(
        &self,
        answer: &PaceAnswer,
        sent: Sent,
        (wants, gentler): (Wanted, bool),
        cancel: &Cancellation,
    ) -> Result<()> {
        let hold = held(answer, sent).ok_or_else(|| Error::new(Kind::Protocol))?;
        let keeps_page = wants == Wanted::List
            && hold.reason == WaitReason::Limit
            && hold
                .seconds
                .is_some_and(|seconds| seconds <= KEEP_LIST_WAIT);
        if !hold.keeps_job() && !keeps_page {
            let mut stored = self.stored.lock().await;
            let login = locked(&self.current)
                .clone()
                .ok_or_else(|| Error::new(Kind::Login))?;
            return Err(self.leave(&mut stored, &login, hold)?);
        }
        self.host.tell(News::Rests, &hold.notice(), false).await?;
        let seconds = hold.seconds.unwrap_or(0).max(1);
        self.host.rest(hold.reason, seconds).await;
        let time = seconds as f64;
        #[cfg(all(test, unix))]
        let time = match self.long_waits {
            Some(_) if hold.keeps_job() => 0.0,
            Some(long) => long,
            None => time,
        };
        if !hold.keeps_job() {
            self.stay_on_the_page(time, cancel).await
        } else if wants == Wanted::Action && hold.reason == WaitReason::Limit {
            self.wait_for_the_limit(time, gentler, cancel).await
        } else {
            cancel.wait(time).await
        }
    }
    /// The owner may choose another speed meanwhile, which can end a wait for a limit.
    async fn wait_for_the_limit(
        &self,
        seconds: f64,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left <= LOOK_AGAIN {
                return cancel.wait(left.as_secs_f64()).await;
            }
            cancel.wait(LOOK_AGAIN.as_secs_f64()).await?;
            let (answer, _) = self.ask(Wanted::Nothing, gentler, cancel).await?;
            if answer
                .wait
                .is_none_or(|wait| wait.reason != WaitReason::Limit)
            {
                return Ok(());
            }
        }
    }
    /// Nothing else can happen while a job waits this long, so an update ends the wait and
    /// gives the job back. A 429 that the owner met meanwhile is reported at once.
    async fn stay_on_the_page(&self, seconds: f64, cancel: &Cancellation) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let look = LOOK_AGAIN.as_secs_f64().min(seconds / 8.0);
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_secs_f64();
            if left <= look {
                return cancel.wait(left).await;
            }
            cancel.wait(look).await?;
            if self.host.updates() {
                return Err(Error::new(Kind::AppUpdate));
            }
            tokio::select! {
                () = cancel.cancelled() => cancel.check()?,
                updates = self.server.updates() => if updates {
                    return Err(Error::new(Kind::ServerUpdate));
                },
            }
            let seen = self.host.facts().await?.slow_down;
            if seen.is_some_and(|seen| seen.at_ms > now_ms().saturating_sub(SAME_SLOW_DOWN_MS))
                && seen.map(|seen| seen.at_ms) != Some(self.stored.lock().await.slow_down_at_ms)
            {
                return Ok(());
            }
        }
    }
    /// The run ends here. Remember for whom, and what the owner was told.
    fn leave(&self, stored: &mut Stored, login: &Current, hold: Hold) -> Result<Error> {
        stored.held = Some(login.mark.clone());
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if hold.reason == WaitReason::Stopped {
            known.stopped_shown = Some(known.round);
        }
        self.save(stored)?;
        Ok(Error::held(hold))
    }
}
/// When the question went out, on both clocks.
type Sent = (Instant, SystemTime);
fn held(answer: &PaceAnswer, sent: Sent) -> Option<Hold> {
    answer
        .wait
        .as_ref()
        .map(|wait| Hold::left(wait, sent.0.elapsed().as_secs()))
}
/// The server names only the longest wait. When a 429 ended the work, it stays the reason,
/// also if a limit lasts longer.
fn after_slow_down(mut answer: PaceAnswer) -> PaceAnswer {
    if let Some(wait) = &mut answer.wait
        && wait.reason != WaitReason::Stopped
    {
        wait.reason = WaitReason::SlowDown;
    }
    answer
}
fn is_stopped(answer: &PaceAnswer) -> bool {
    answer
        .wait
        .as_ref()
        .is_some_and(|wait| wait.reason == WaitReason::Stopped)
}
fn now_ms() -> u64 {
    Utc::now().timestamp_millis().max(0) as u64
}
fn load(path: &std::path::Path) -> Result<Stored> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Stored {
            version: 1,
            ..Stored::default()
        }),
        Err(_) => Err(Error::new(Kind::Bootstrap)),
        Ok(_) => {
            let bytes = bootstrap::read_regular(path, MOST_STORED, true)?;
            let stored: Stored =
                serde_json::from_slice(&bytes).map_err(crate::error::filesystem)?;
            if stored.version != 1 {
                return Err(Error::new(Kind::Bootstrap));
            }
            Ok(stored)
        }
    }
}

#[cfg(all(test, unix))]
#[path = "pace_tests.rs"]
pub(crate) mod tests;
