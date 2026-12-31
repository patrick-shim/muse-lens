use super::*;
use muselens_core::base::situations::News;
use muselens_core::collection::pace::{LoginPace, Report, Speed};
use std::{
    collections::VecDeque,
    os::unix::fs::PermissionsExt,
    sync::atomic::{AtomicU64, Ordering},
};

mod lists_ahead;

pub(crate) const LOGIN: &str = "17841400000000001";
const START: i64 = 1_800_000_000;

/// The rules of the real server without its routes and database.
pub(crate) struct Rules {
    started: Instant,
    pace: LoginPace,
    pub asked: Vec<(Uuid, PaceAskRequest)>,
    pub slow_downs: Vec<(Uuid, PaceSlowDownRequest)>,
    pub go_ons: usize,
    pub granted: usize,
    /// Errors before the next answers. The question was counted when `true`.
    pub failures: VecDeque<(Error, bool)>,
    /// How long an answer takes.
    pub delay: Duration,
    /// Seconds of the next permits, when they are shorter than usual.
    pub permits: VecDeque<i64>,
    /// Added to the clock of the server.
    pub later: i64,
    /// The server waits to be replaced.
    pub updates: bool,
    /// A server up to 0.00.94, which does not tell how far a list gets.
    pub before_lists_ahead: bool,
    /// As the server of 0.00.95, which refuses a question with a long list.
    before_long_lists: bool,
}
#[derive(Clone)]
pub(crate) struct FakeServer {
    pub rules: Arc<Mutex<Rules>>,
    computer: Uuid,
}
impl FakeServer {
    pub(crate) fn new() -> Self {
        Self {
            rules: Arc::new(Mutex::new(Rules {
                started: Instant::now(),
                pace: LoginPace::new(START).with(
                    Speed::Fast,
                    muselens_core::base::hours::Hours::off(),
                    Default::default(),
                ),
                asked: Vec::new(),
                slow_downs: Vec::new(),
                go_ons: 0,
                granted: 0,
                failures: VecDeque::new(),
                delay: Duration::ZERO,
                permits: VecDeque::new(),
                later: 0,
                updates: false,
                before_lists_ahead: false,
                before_long_lists: false,
            })),
            computer: Uuid::new_v4(),
        }
    }
    /// Another computer with the same login.
    pub(crate) fn another(&self) -> Self {
        Self {
            rules: self.rules.clone(),
            computer: Uuid::new_v4(),
        }
    }
    fn answer(
        &self,
        work: impl FnOnce(&mut Rules, i64, Uuid) -> PaceAnswer + Send + 'static,
    ) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move {
            let (result, delay) = {
                let mut rules = locked(&self.rules);
                let now = START + rules.later + rules.started.elapsed().as_secs() as i64;
                let result = match rules.failures.pop_front() {
                    Some((error, false)) => Err(error),
                    Some((error, true)) => {
                        work(&mut rules, now, self.computer);
                        Err(error)
                    }
                    None => Ok(work(&mut rules, now, self.computer)),
                };
                (result, rules.delay)
            };
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            result
        })
    }
}
impl Server for FakeServer {
    fn ask(&self, key: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        self.answer(move |rules, now, computer| {
            let allowance = rules.pace.ask(
                now,
                (computer, key),
                request.wants,
                request.gentler,
                Report {
                    by_hand: request.by_hand,
                    requests: request.requests,
                    sign: request.sign_since_change,
                    progress: request.progress_since_round,
                },
            );
            let mut answer = PaceAnswer::new(allowance, request.wants, now);
            if request.wants == Wanted::Nothing && !rules.before_lists_ahead {
                let (gentler, lists) = (request.gentler, request.long_list);
                answer =
                    answer.with_lists_ahead(rules.pace.tell_ahead(now, computer, gentler, lists));
                if rules.before_long_lists {
                    assert_eq!(lists, None);
                    answer.keeps_long_lists = None;
                }
            }
            if matches!(request.wants, Wanted::Action | Wanted::List) && answer.granted {
                rules.granted += 1;
                if let Some(seconds) = rules.permits.pop_front() {
                    answer.use_within_seconds = Some(seconds);
                }
            }
            rules.asked.push((key, request));
            answer
        })
    }
    fn slow_down(
        &self,
        key: Uuid,
        request: PaceSlowDownRequest,
    ) -> BoxFuture<'_, Result<PaceAnswer>> {
        self.answer(move |rules, now, computer| {
            let allowance = rules.pace.slow_down(
                now,
                (computer, key),
                request.round,
                request.retry_after_seconds,
                request.progress,
            );
            rules.slow_downs.push((key, request));
            PaceAnswer::new(allowance, Wanted::Nothing, now)
        })
    }
    fn go_on(&self, key: Uuid, request: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        self.answer(move |rules, now, computer| {
            rules.go_ons += 1;
            let allowance = rules.pace.go_on(now, (computer, key), request.round);
            PaceAnswer::new(allowance, Wanted::Nothing, now)
        })
    }
    fn updates(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { locked(&self.rules).updates })
    }
    fn mark(&self, login: &str) -> Result<String> {
        Ok(format!("mark-{}", &login[login.len() - 2..]))
    }
}
impl Rules {
    /// Two signs: a list then rests twenty minutes after each 21 permits.
    pub(crate) fn slow_down_lists(&mut self) {
        for change in 0..2 {
            let report = Report {
                sign: Some(change),
                ..Report::default()
            };
            let question = (Uuid::nil(), Uuid::new_v4());
            let answer = self
                .pace
                .ask(START, question, Wanted::Nothing, false, report);
            assert_eq!(answer.change, change + 1);
        }
    }
}
type OnRest = Box<dyn FnMut(u64) + Send>;
/// The app around the engine.
pub(crate) struct FakeHost {
    pub facts: Mutex<Facts>,
    pub told: Mutex<Vec<String>>,
    pub rested: Mutex<Vec<u64>>,
    pub looked: AtomicU64,
    /// What happens when a wait with these seconds begins.
    pub on_rest: Mutex<Option<OnRest>>,
    pub updates: std::sync::atomic::AtomicBool,
}
impl FakeHost {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            facts: Mutex::new(Facts {
                v: 1,
                session: Uuid::new_v4(),
                login: Some(LOGIN.into()),
                requests: 0,
                failed: None,
                by_hand: 0,
                unreachable: false,
                page_lost: false,
                slow_down: None,
            }),
            told: Mutex::default(),
            rested: Mutex::default(),
            looked: AtomicU64::new(0),
            on_rest: Mutex::default(),
            updates: Default::default(),
        })
    }
}
impl Host for FakeHost {
    fn facts(&self) -> BoxFuture<'_, Result<Facts>> {
        self.looked.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { Ok(locked(&self.facts).clone()) })
    }
    fn tell<'a>(&'a self, _: News, message: &'a str, _: bool) -> BoxFuture<'a, Result<()>> {
        locked(&self.told).push(message.to_owned());
        Box::pin(async { Ok(()) })
    }
    fn updates(&self) -> bool {
        self.updates.load(Ordering::Relaxed)
    }
    fn rest(&self, _: WaitReason, _: Wanted, seconds: u64) -> BoxFuture<'_, ()> {
        locked(&self.rested).push(seconds);
        if let Some(on_rest) = &mut *locked(&self.on_rest) {
            on_rest(seconds);
        }
        Box::pin(async {})
    }
}
pub(crate) struct Fixture {
    pub server: FakeServer,
    pub host: Arc<FakeHost>,
    root: tempfile::TempDir,
}
impl Fixture {
    pub(crate) fn new() -> Self {
        let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            server: FakeServer::new(),
            host: FakeHost::new(),
            root,
        }
    }
    /// Also what a restarted app opens.
    pub(crate) fn open(&self) -> Arc<Pace> {
        Arc::new(
            Pace::with(
                Box::new(self.server.clone()),
                self.host.clone(),
                self.root.path().join("pace.json"),
            )
            .unwrap(),
        )
    }
    /// Without the time between two actions.
    pub(crate) fn hurried(&self) -> Arc<Pace> {
        let mut pace = self.open();
        Arc::get_mut(&mut pace).unwrap().hurried = true;
        pace
    }
    /// The same, and the clock of the server jumps to the end of each wait. One of more than
    /// ten minutes really takes these seconds. `long` happens when such a wait begins.
    pub(crate) fn skipping(
        &self,
        seconds: f64,
        mut long: impl FnMut() + Send + 'static,
    ) -> Arc<Pace> {
        let mut pace = self.hurried();
        Arc::get_mut(&mut pace).unwrap().long_waits = Some(seconds);
        let rules = self.server.rules.clone();
        *locked(&self.host.on_rest) = Some(Box::new(move |waits| {
            locked(&rules).later += waits as i64;
            if waits > 600 {
                long();
            }
        }));
        pace
    }
    pub(crate) fn rules(&self) -> MutexGuard<'_, Rules> {
        locked(&self.server.rules)
    }
    /// So many of the day's loads of a list are left.
    pub(crate) async fn lists_left(&self, left: usize) -> Arc<Pace> {
        let pace = self.skipping(0.0, || {});
        for _ in left..muselens_core::collection::pace::LISTS_A_DAY as usize {
            pace.permit(Wanted::List, false, &cancel()).await.unwrap();
        }
        pace
    }
}
thread_local! {
    /// Permits without an action, and the actions that had none. The fixture browser of a
    /// test runs in the thread of the test.
    static LEDGER: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    /// The browser of this thread works without the shared pace.
    static UNPACED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// The fixture browser was told to open a page or to scroll.
pub(crate) fn spend() {
    LEDGER.with(|ledger| {
        let (open, without) = ledger.get();
        ledger.set(match open {
            0 => (0, without + 1),
            _ => (open - 1, without),
        });
    });
}
/// A scroll that stays among loaded posts starts now. It needs no permit.
pub(crate) fn lend() {
    LEDGER.with(|ledger| ledger.set((1, ledger.get().1)));
}
pub(crate) fn unpaced() {
    UNPACED.with(|unpaced| unpaced.set(true));
}
pub(crate) fn assert_all_permitted() {
    let (_, without) = LEDGER.with(|ledger| ledger.take());
    let unpaced = UNPACED.with(|unpaced| unpaced.take());
    assert!(unpaced || without == 0, "an action had no permit");
}
/// Grants everything at once, and expects one permit for each action.
struct Generous;
impl Server for Generous {
    fn ask(&self, _: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move {
            if matches!(request.wants, Wanted::Action | Wanted::List) {
                LEDGER.with(|ledger| {
                    let (_, without) = ledger.get();
                    // An unused permit is worth nothing later.
                    ledger.set((1, without));
                });
            }
            let mut pace = LoginPace::new(START);
            let allowance = pace.ask(
                START,
                (Uuid::nil(), Uuid::nil()),
                request.wants,
                false,
                Report::default(),
            );
            let mut answer = PaceAnswer::new(allowance, request.wants, START);
            answer.factor = 1;
            Ok(answer)
        })
    }
    fn slow_down(&self, _: Uuid, _: PaceSlowDownRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        unreachable!()
    }
    fn go_on(&self, _: Uuid, _: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        unreachable!()
    }
    fn updates(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }
    fn mark(&self, login: &str) -> Result<String> {
        Ok(login.to_owned())
    }
}
/// For the tests of the browser work itself.
pub(crate) fn generous() -> Arc<Pace> {
    generous_in(&Fixture::new())
}
pub(crate) fn generous_in(fixture: &Fixture) -> Arc<Pace> {
    let path = fixture.root.path().join("pace.json");
    let pace = Pace::with(Box::new(Generous), fixture.host.clone(), path).unwrap();
    // Every save would sync the disk. These tests have deadlines of milliseconds.
    locked(&pace.live).factor = 1;
    Arc::new(pace.unsaved())
}
/// After a sign that lowered the pace.
pub(crate) fn slowed(factor: i64) -> Arc<Pace> {
    let pace = generous();
    locked(&pace.live).factor = factor;
    pace
}
/// For runs of tests that have no login and ask nothing.
pub(crate) fn idle() -> Arc<Pace> {
    let fixture = Fixture::new();
    locked(&fixture.host.facts).login = None;
    fixture.open()
}

impl Pace {
    /// Milliseconds or an error of each page that was measured.
    pub(crate) async fn loads(&self) -> Vec<Option<u64>> {
        let stored = serde_json::to_value(&*self.stored.lock().await).unwrap();
        let logins = stored["logins"].as_object().unwrap();
        logins
            .values()
            .flat_map(|login| login["loads"]["recent"].as_array().unwrap().clone())
            .map(|load| load.as_u64())
            .collect()
    }
}

fn transport() -> Error {
    Error::new(Kind::Transport)
}
fn cancel() -> Cancellation {
    Cancellation::default()
}
async fn permits(pace: &Pace, count: usize) {
    for _ in 0..count {
        pace.permit(Wanted::Action, false, &cancel()).await.unwrap();
    }
}
async fn refused(pace: &Pace) -> Hold {
    let error = pace
        .permit(Wanted::Action, false, &cancel())
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::PaceWait);
    error.hold().unwrap()
}

#[tokio::test(start_paused = true)]
async fn each_permit_is_one_question_with_what_happened_since_the_last_one() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    pace.start(Begun::Asked, false, &cancel()).await.unwrap();
    assert_eq!(pace.factor(), 1.0);
    {
        let mut facts = locked(&fixture.host.facts);
        facts.requests = 40;
        facts.by_hand = 3;
        facts.failed = Some(2);
    }
    let session = locked(&fixture.host.facts).session;
    assert_eq!(pace.failed_requests().await.unwrap(), Some((session, 2)));
    permits(&pace, 1).await;
    locked(&fixture.host.facts).requests = 55;
    permits(&pace, 1).await;
    // Another opened app counts from the start again.
    {
        let mut facts = locked(&fixture.host.facts);
        facts.session = Uuid::new_v4();
        facts.requests = 7;
        facts.by_hand = 1;
    }
    permits(&pace, 1).await;
    let rules = fixture.rules();
    let reports: Vec<_> = rules
        .asked
        .iter()
        .map(|(_, ask)| (ask.wants, ask.by_hand, ask.requests))
        .collect();
    assert_eq!(
        reports,
        [
            (Wanted::Nothing, 0, 0),
            (Wanted::Action, 3, 40),
            (Wanted::Action, 0, 15),
            (Wanted::Action, 1, 7)
        ]
    );
    assert!(rules.asked.iter().all(|(_, ask)| ask.login == LOGIN));
    drop(rules);
    let stored = std::fs::read_to_string(fixture.root.path().join("pace.json")).unwrap();
    assert!(!stored.contains(LOGIN));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_repeats_the_same_question_and_reports_once() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    locked(&fixture.host.facts).requests = 20;
    fixture.rules().failures = VecDeque::from([
        (transport(), false),
        (transport(), true),
        (transport(), true),
    ]);
    permits(&pace, 1).await;
    {
        let rules = fixture.rules();
        assert_eq!(rules.asked.len(), 3);
        assert!(rules.asked.iter().all(|(key, _)| *key == rules.asked[0].0));
        assert_eq!(rules.asked[2].1.requests, 20);
    }
    assert_eq!(locked(&fixture.host.told).len(), 1);
    permits(&pace, 1).await;
    assert_eq!(fixture.rules().asked.last().unwrap().1.requests, 0);
}

#[tokio::test(start_paused = true)]
async fn without_an_answer_there_is_no_permit() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    fixture.rules().failures = vec![(transport(), false); 100].into();
    let started = Instant::now();
    let error = pace
        .permit(Wanted::Action, false, &cancel())
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::Transport);
    assert!(started.elapsed() >= PATIENCE);
    // An answer that cannot be read is none either.
    fixture.rules().failures = [(Error::new(Kind::Protocol), false)].into();
    assert_eq!(
        pace.permit(Wanted::Action, false, &cancel())
            .await
            .err()
            .unwrap()
            .kind,
        Kind::Protocol
    );
    assert_eq!(fixture.rules().granted, 0);
}

#[tokio::test(start_paused = true)]
async fn a_scroll_has_its_own_permit() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    pace.permit(Wanted::List, false, &cancel()).await.unwrap();
    let asked: Vec<_> = fixture
        .rules()
        .asked
        .iter()
        .map(|(_, asked)| asked.wants)
        .collect();
    assert_eq!(asked, [Wanted::List]);
}

#[tokio::test(start_paused = true)]
async fn another_speed_ends_a_wait_for_a_limit() {
    let fixture = Fixture::new();
    let choose = |speed| {
        let mut rules = fixture.rules();
        let hours = muselens_core::base::hours::Hours::off();
        rules.pace = rules.pace.clone().with(speed, hours, Default::default());
    };
    choose(Speed::Normal);
    let pace = fixture.open();
    for _ in 0..Speed::Normal.stage().posts[0].1 {
        permits(&pace, 1).await;
        tokio::time::advance(Duration::from_secs(4)).await;
    }
    let started = Instant::now();
    let faster = async {
        tokio::time::sleep(Duration::from_secs(100)).await;
        choose(Speed::Fast);
    };
    tokio::join!(permits(&pace, 1), faster);
    let waited = started.elapsed().as_secs();
    assert!((100..=140).contains(&waited), "{waited}");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_a_wait_and_a_repeated_question() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    fixture.rules().failures = vec![(transport(), false); 100].into();
    let cancel = cancel();
    let work = pace.permit(Wanted::Action, false, &cancel);
    let stop = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        cancel.cancel();
    };
    assert_eq!(
        tokio::join!(work, stop).0.err().unwrap().kind,
        Kind::Stopped
    );
}

#[tokio::test(start_paused = true)]
async fn a_short_limit_keeps_the_job_and_a_long_one_gives_it_back() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    // All 35 for ten minutes.
    for _ in 0..35 {
        permits(&pace, 1).await;
        tokio::time::advance(Duration::from_secs(4)).await;
    }
    let started = Instant::now();
    permits(&pace, 1).await;
    assert!((500..=540).contains(&started.elapsed().as_secs()));
    assert!(locked(&fixture.host.told)[0].starts_with("Shared pace: enough"));
    // Another computer uses up the rest of the hour.
    let other = fixture.server.another();
    let started = locked(&fixture.server.rules).started;
    for _ in 0..119 {
        let now = START + started.elapsed().as_secs() as i64;
        locked(&other.rules).pace.ask(
            now,
            (other.computer, Uuid::new_v4()),
            Wanted::Action,
            false,
            Report {
                by_hand: 1,
                ..Report::default()
            },
        );
    }
    let hold = refused(&pace).await;
    assert_eq!(hold.reason, WaitReason::Limit);
    assert!(hold.seconds.unwrap() > 600);
    // The app continues later, and only for this login.
    let pace = fixture.open();
    // A new start meanwhile takes the job, for its list may be read. No post is opened.
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    pace.permit(Wanted::List, false, &cancel()).await.unwrap();
    assert_eq!(refused(&pace).await.reason, WaitReason::Limit);
    tokio::time::advance(Duration::from_secs(hold.seconds.unwrap() + 1)).await;
    pace.start(Begun::Resumed, true, &cancel()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_scroll_waits_for_a_long_rest_and_keeps_the_job() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let started = Instant::now();
    let scroll = async || {
        tokio::time::advance(Duration::from_secs(2)).await;
        pace.permit(Wanted::List, false, &cancel()).await
    };
    for _ in 0..100 {
        scroll().await.unwrap();
    }
    assert!(started.elapsed() > Duration::from_secs(3_600));
    assert_eq!(fixture.rules().granted, 100);
    // The owner's stop, a 429 and the limit of a day end it as before.
    let day = 24 * 3_600;
    while started.elapsed().as_secs() < day {
        match scroll().await {
            Ok(_) => {}
            Err(error) => {
                let hold = error.hold().unwrap();
                assert_eq!(hold.reason, WaitReason::Limit);
                assert!(hold.seconds.unwrap() > KEEP_LIST_WAIT);
                assert!(fixture.rules().granted >= 125);
                return;
            }
        }
    }
    panic!("no limit of a day");
}

#[tokio::test(start_paused = true)]
async fn the_owner_ends_a_long_wait_down_the_list_at_once() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let cancel = cancel();
    let stop = cancel.clone();
    let stopped = Arc::new(Mutex::new(None));
    let at = stopped.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            let (stop, at) = (stop.clone(), at.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(120)).await;
                *locked(&at) = Some(Instant::now());
                stop.cancel();
            });
        }
    }));
    let error = loop {
        tokio::time::advance(Duration::from_secs(2)).await;
        if let Err(error) = pace.permit(Wanted::List, false, &cancel).await {
            break error;
        }
    };
    assert_eq!(error.kind, Kind::Stopped);
    assert!(locked(&stopped).unwrap().elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn an_update_or_a_429_ends_a_long_wait_down_the_list() {
    for (at, kind) in [Kind::AppUpdate, Kind::ServerUpdate, Kind::PaceWait]
        .into_iter()
        .enumerate()
    {
        let fixture = Fixture::new();
        fixture.rules().slow_down_lists();
        let pace = fixture.open();
        let (host, rules) = (fixture.host.clone(), fixture.server.rules.clone());
        let began = Arc::new(Mutex::new(None));
        let begins = began.clone();
        *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
            if seconds <= 600 {
                return;
            }
            *locked(&begins) = Some(Instant::now());
            match at {
                0 => host.updates.store(true, Ordering::Relaxed),
                1 => locked(&rules).updates = true,
                _ => {
                    locked(&host.facts).slow_down = Some(SeenSlowDown {
                        at_ms: now_ms(),
                        retry_after_at_ms: None,
                    });
                }
            }
        }));
        let error = loop {
            tokio::time::advance(Duration::from_secs(2)).await;
            if let Err(error) = pace.permit(Wanted::List, false, &cancel()).await {
                break error;
            }
        };
        assert_eq!(error.kind, kind);
        assert!(locked(&began).unwrap().elapsed() < Duration::from_secs(40));
        if kind == Kind::PaceWait {
            assert_eq!(error.hold().unwrap().reason, WaitReason::SlowDown);
            assert_eq!(fixture.rules().slow_downs.len(), 1);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn developer_mode_ends_a_long_wait_down_the_list() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let rules = fixture.server.rules.clone();
    let told = Arc::new(Mutex::new(Vec::new()));
    let tells = told.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            locked(&tells).push(Instant::now());
        }
    }));
    let scroll = async || {
        tokio::time::advance(Duration::from_secs(2)).await;
        pace.permit(Wanted::List, false, &cancel()).await.unwrap();
    };
    while locked(&told).is_empty() {
        scroll().await;
    }
    // It was sat out to its end, and told once.
    assert!(locked(&told)[0].elapsed() > Duration::from_secs(600));
    assert_eq!(locked(&told).len(), 1);
    locked(&told).clear();
    let tells = told.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            locked(&tells).push(Instant::now());
            let mut rules = locked(&rules);
            let now = START + rules.started.elapsed().as_secs() as i64;
            rules.pace.develop(now).unwrap();
        }
    }));
    while locked(&told).is_empty() {
        scroll().await;
    }
    assert!(locked(&told)[0].elapsed() <= Duration::from_secs(62));
}

#[tokio::test(start_paused = true)]
async fn an_update_ends_a_rest_before_the_next_post() {
    for (server, most) in [(false, 6), (true, 36)] {
        let fixture = Fixture::new();
        let pace = fixture.open();
        let (host, rules) = (fixture.host.clone(), fixture.server.rules.clone());
        let began = Arc::new(Mutex::new(None));
        let begins = began.clone();
        *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
            if seconds <= 60 {
                return;
            }
            *locked(&begins) = Some(Instant::now());
            match server {
                false => host.updates.store(true, Ordering::Relaxed),
                true => locked(&rules).updates = true,
            }
        }));
        let error = loop {
            tokio::time::advance(Duration::from_secs(4)).await;
            if let Err(error) = pace.permit(Wanted::Action, false, &cancel()).await {
                break error;
            }
        };
        let kind = if server {
            Kind::ServerUpdate
        } else {
            Kind::AppUpdate
        };
        assert_eq!(error.kind, kind);
        assert!(locked(&began).unwrap().elapsed() <= Duration::from_secs(most));
        // The rest is not over by it.
        let granted = fixture.rules().granted;
        locked(&fixture.host.on_rest).take();
        fixture.host.updates.store(false, Ordering::Relaxed);
        fixture.rules().updates = false;
        let again = Instant::now();
        let pace = fixture.open();
        permits(&pace, 1).await;
        assert!(again.elapsed() > Duration::from_secs(60));
        assert_eq!(fixture.rules().granted, granted + 1);
    }
}

#[tokio::test(start_paused = true)]
async fn developer_mode_ends_a_rest_before_the_next_post() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    let rules = fixture.server.rules.clone();
    let began = Arc::new(Mutex::new(None));
    let begins = began.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 60 && locked(&begins).is_none() {
            *locked(&begins) = Some(Instant::now());
            let mut rules = locked(&rules);
            let now = START + rules.started.elapsed().as_secs() as i64;
            rules.pace.develop(now).unwrap();
        }
    }));
    while locked(&began).is_none() {
        tokio::time::advance(Duration::from_secs(4)).await;
        permits(&pace, 1).await;
    }
    assert!(locked(&began).unwrap().elapsed() <= Duration::from_secs(62));
}

#[tokio::test(start_paused = true)]
async fn nothing_happens_during_the_rest_after_fifty_minutes() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    assert!(!pace.at_work());
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(49 * 60) {
        permits(&pace, 1).await;
        assert!(pace.at_work());
        tokio::time::advance(Duration::from_secs(60)).await;
    }
    let asked = fixture.rules().asked.len();
    pace.photos(false, &cancel()).await.unwrap();
    assert_eq!(fixture.rules().asked.len(), asked);
    tokio::time::advance(Duration::from_secs(50 * 60).saturating_sub(started.elapsed())).await;
    assert!(!pace.at_work());
    let before = Instant::now();
    pace.photos(false, &cancel()).await.unwrap();
    assert!((595..=605).contains(&before.elapsed().as_secs()));
    assert!(pace.at_work());
    let rules = fixture.rules();
    assert_eq!(rules.asked.last().unwrap().1.wants, Wanted::Photos);
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_is_no_permit() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    fixture.rules().delay = Duration::from_secs(29);
    let error = pace
        .permit(Wanted::Action, false, &cancel())
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::Transport);
    fixture.rules().delay = Duration::from_secs(10);
    let until = pace.permit(Wanted::Action, false, &cancel()).await.unwrap();
    assert!(until.left() <= Duration::from_secs(20));
    tokio::time::advance(Duration::from_secs(20)).await;
    assert!(until.over());
}

#[tokio::test(start_paused = true)]
async fn slow_pages_and_errors_make_the_next_question_a_sign() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    for _ in 0..10 {
        pace.page_answered(Some(Duration::from_secs(9))).await;
    }
    permits(&pace, 2).await;
    let asks = |fixture: &Fixture| -> Vec<bool> {
        fixture
            .rules()
            .asked
            .iter()
            .map(|(_, ask)| ask.sign_since_change.is_some())
            .collect()
    };
    assert_eq!(asks(&fixture), [false, true, false]);
    assert!(pace.factor() > 1.0);
    for _ in 0..3 {
        pace.page_answered(None).await;
    }
    tokio::time::advance(Duration::from_secs(700)).await;
    permits(&pace, 1).await;
    assert_eq!(asks(&fixture).last(), Some(&true));
}

#[tokio::test(start_paused = true)]
async fn three_automatic_resumes_then_only_the_owner_goes_on() {
    let fixture = Fixture::new();
    let mut pace = fixture.open();
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    for hours in [8, 16, 24] {
        permits(&pace, 1).await;
        let hold = pace
            .rate_limited(Some(RateLimitSource::BrowserResponse), &cancel())
            .await
            .unwrap();
        assert_eq!(
            (hold.reason, hold.seconds),
            (WaitReason::SlowDown, Some(hours * 3600))
        );
        assert!(!pace.at_work());
        // Closed and opened again: still nothing before the time is over.
        pace = fixture.open();
        let error = pace
            .start(Begun::Resumed, true, &cancel())
            .await
            .err()
            .unwrap();
        assert_eq!(error.hold().unwrap().reason, WaitReason::SlowDown);
        assert_eq!(refused(&pace).await.reason, WaitReason::SlowDown);
        tokio::time::advance(Duration::from_secs(hours * 3600 + 1)).await;
        pace.start(Begun::Resumed, true, &cancel()).await.unwrap();
    }
    permits(&pace, 1).await;
    let hold = pace.rate_limited(None, &cancel()).await.unwrap();
    assert_eq!((hold.reason, hold.seconds), (WaitReason::Stopped, None));
    tokio::time::advance(Duration::from_secs(5 * 86_400)).await;
    pace = fixture.open();
    assert_eq!(
        pace.start(Begun::Resumed, true, &cancel())
            .await
            .err()
            .unwrap()
            .hold(),
        Some(hold)
    );
    // Also not on the day of a set of profiles, or when the app is opened again.
    for has_job in [true, false] {
        let error = pace.start(Begun::Unasked, has_job, &cancel()).await.err();
        assert_eq!(
            error.map(|error| error.hold()),
            Some(Some(hold)),
            "the app began it"
        );
    }
    assert_eq!(fixture.rules().go_ons, 0);
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    assert_eq!(fixture.rules().go_ons, 1);
    permits(&pace, 1).await;
}

#[tokio::test(start_paused = true)]
async fn progress_starts_the_automatic_resumes_again() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    for _ in 0..5 {
        permits(&pace, 1).await;
        pace.progressed().await;
        let hold = pace.rate_limited(None, &cancel()).await.unwrap();
        assert_eq!(hold.seconds, Some(8 * 3600));
        tokio::time::advance(Duration::from_secs(8 * 3600 + 1)).await;
    }
    assert!(
        fixture
            .rules()
            .slow_downs
            .iter()
            .all(|(_, request)| request.progress)
    );
}

#[tokio::test(start_paused = true)]
async fn signed_out_or_another_login_never_continues_by_itself() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    let hold = pace.rate_limited(None, &cancel()).await.unwrap();
    tokio::time::advance(Duration::from_secs(hold.seconds.unwrap() + 1)).await;
    for (login, kind) in [
        (None, Kind::Login),
        (Some("17841400000000002".to_owned()), Kind::OtherLogin),
    ] {
        locked(&fixture.host.facts).login = login;
        let pace = fixture.open();
        let error = pace
            .start(Begun::Resumed, true, &cancel())
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind, kind);
    }
    // The owner may start with another login. It has a pace of its own.
    let pace = fixture.open();
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    assert_eq!(fixture.rules().granted, 1);
}

/// The posts that a list showed are opened while the list itself has to rest.
#[tokio::test(start_paused = true)]
async fn what_is_opened_after_the_list_reached_its_limit_keeps_whose_run_it_was() {
    for looks_again in [false, true] {
        opened_after_the_list(looks_again).await;
    }
}
async fn opened_after_the_list(looks_again: bool) {
    let fixture = Fixture::new();
    let pace = fixture.open();
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    let hold = loop {
        match pace.permit(Wanted::List, false, &cancel()).await {
            Ok(_) => {}
            Err(error) => break error.hold().unwrap(),
        }
    };
    assert_eq!(hold.reason, WaitReason::Limit);
    permits(&pace, 1).await;
    if looks_again {
        let again = pace.permit(Wanted::List, false, &cancel()).await;
        assert_eq!(again.err().unwrap().kind, Kind::PaceWait);
    }
    tokio::time::advance(Duration::from_secs(hold.seconds.unwrap() + 1)).await;
    let pace = fixture.open();
    pace.start(Begun::Resumed, true, &cancel()).await.unwrap();
    // Another login still does not go on by itself with it.
    permits(&pace, 1).await;
    locked(&fixture.host.facts).login = Some("17841400000000002".to_owned());
    let error = fixture.open().start(Begun::Resumed, true, &cancel()).await;
    assert_eq!(error.err().unwrap().kind, Kind::OtherLogin);
}

/// Up to 0.00.90 a wait could be kept without whose it was.
#[tokio::test(start_paused = true)]
async fn a_wait_without_a_note_goes_on_only_when_one_login_was_ever_used() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    pace.stored.lock().await.held = None;
    pace.start(Begun::Resumed, true, &cancel()).await.unwrap();
    locked(&fixture.host.facts).login = Some("17841400000000002".to_owned());
    let error = pace.start(Begun::Resumed, true, &cancel()).await;
    assert_eq!(error.err().unwrap().kind, Kind::OtherLogin);
}

#[tokio::test(start_paused = true)]
async fn another_login_during_a_run_waits_for_the_owner() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    permits(&pace, 1).await;
    locked(&fixture.host.facts).login = Some("17841400000000002".to_owned());
    let ask = async || pace.permit(Wanted::Action, false, &cancel()).await;
    assert_eq!(ask().await.err().unwrap().kind, Kind::OtherLogin);
    assert_eq!(fixture.rules().granted, 1, "nothing is opened with it");
    // The list of the profiles may be read with any login, and decides nothing.
    pace.refresh(&cancel()).await.unwrap();
    assert_eq!(ask().await.err().unwrap().kind, Kind::OtherLogin);
    // The owner says so.
    pace.start(Begun::Asked, true, &cancel()).await.unwrap();
    permits(&pace, 1).await;
}

#[tokio::test(start_paused = true)]
async fn an_undelivered_429_is_told_before_anything_is_asked() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    fixture.rules().failures = vec![(transport(), false); 100].into();
    let source = Some(RateLimitSource::Photo {
        retry_after_at_ms: Some(now_ms() + 40 * 3_600_000),
    });
    assert!(pace.rate_limited(source, &cancel()).await.is_none());
    assert!(fixture.rules().slow_downs.is_empty());
    fixture.rules().failures.clear();
    let pace = fixture.open();
    let hold = refused(&pace).await;
    assert_eq!(hold.reason, WaitReason::SlowDown);
    // Instagram named more than the eight hours.
    assert!(hold.seconds.unwrap() > 39 * 3600);
    let rules = fixture.rules();
    assert_eq!(rules.slow_downs.len(), 1);
    assert_eq!(rules.granted, 1);
}

#[tokio::test(start_paused = true)]
async fn a_429_by_hand_is_told_once_and_before_the_next_step() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    let at_ms = now_ms();
    locked(&fixture.host.facts).slow_down = Some(SeenSlowDown {
        at_ms,
        retry_after_at_ms: None,
    });
    pace.refresh(&cancel()).await.unwrap();
    assert_eq!(fixture.rules().slow_downs.len(), 1);
    locked(&fixture.host.facts).slow_down = Some(SeenSlowDown {
        at_ms: at_ms + 60_000,
        retry_after_at_ms: None,
    });
    assert_eq!(refused(&pace).await.reason, WaitReason::SlowDown);
    // The run saw the same one.
    assert!(!pace.at_work());
    assert_eq!(fixture.rules().slow_downs.len(), 1);
}

#[test]
fn a_damaged_or_foreign_record_is_no_permission_to_start() {
    let fixture = Fixture::new();
    let path = fixture.root.path().join("pace.json");
    bootstrap::atomic_private(&path, br#"{"version":2}"#, true).unwrap();
    assert!(load(&path).is_err());
}

fn seen(fixture: &Fixture, at_ms: u64, hours: Option<u64>) {
    locked(&fixture.host.facts).slow_down = Some(SeenSlowDown {
        at_ms,
        retry_after_at_ms: hours.map(|hours| now_ms() + hours * 3_600_000),
    });
}

#[tokio::test(start_paused = true)]
async fn the_last_seconds_before_a_rest_end_no_run() {
    for (left, delay) in [(2, 80), (1, 80), (2, 0), (2, 900)] {
        let fixture = Fixture::new();
        let pace = fixture.open();
        permits(&pace, 1).await;
        tokio::time::advance(Duration::from_secs(50 * 60 - left)).await;
        fixture.rules().delay = Duration::from_millis(delay);
        let started = Instant::now();
        permits(&pace, 1).await;
        if delay > 0 {
            assert!((600..=606).contains(&started.elapsed().as_secs()));
        }
        assert!(fixture.rules().granted <= 3);
    }
}

#[tokio::test(start_paused = true)]
async fn a_429_stays_the_reason_when_a_limit_lasts_longer() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    fixture.rules().pace.ask(
        START,
        (Uuid::new_v4(), Uuid::new_v4()),
        Wanted::Nothing,
        false,
        Report {
            by_hand: 1_000,
            ..Report::default()
        },
    );
    let hold = pace.rate_limited(None, &cancel()).await.unwrap();
    assert_eq!(hold.reason, WaitReason::SlowDown);
    assert!(hold.seconds.unwrap() > 20 * 3600);

    // The same when the app met it by hand just before the next step.
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    locked(&fixture.host.facts).by_hand = 1_000;
    seen(&fixture, now_ms(), None);
    let hold = refused(&pace).await;
    assert_eq!(hold.reason, WaitReason::SlowDown);
    assert!(hold.seconds.unwrap() > 20 * 3600);
}

#[tokio::test(start_paused = true)]
async fn a_429_on_a_computer_that_did_not_ask_lately_is_a_new_one() {
    let fixture = Fixture::new();
    let other = fixture.server.another();
    let answer = other
        .slow_down(
            Uuid::new_v4(),
            PaceSlowDownRequest {
                login: LOGIN.into(),
                round: 0,
                retry_after_seconds: None,
                progress: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(answer.round, 1);
    tokio::time::advance(Duration::from_secs(9 * 3600)).await;
    let pace = fixture.open();
    seen(&fixture, now_ms(), None);
    assert_eq!(refused(&pace).await.reason, WaitReason::SlowDown);
    let rules = fixture.rules();
    assert_eq!(rules.slow_downs.last().unwrap().1.round, 1);
    assert_eq!(rules.granted, 0);
}

#[tokio::test(start_paused = true)]
async fn a_later_time_of_the_same_429_only_makes_the_wait_longer() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    let now = now_ms();
    seen(&fixture, now, None);
    pace.refresh(&cancel()).await.unwrap();
    seen(&fixture, now + 5_000, Some(48));
    assert!(refused(&pace).await.seconds.unwrap() > 47 * 3600);
    seen(&fixture, now + 6_000, Some(1));
    assert!(refused(&pace).await.seconds.unwrap() > 47 * 3600);
    let rules = fixture.rules();
    let rounds: Vec<_> = rules
        .slow_downs
        .iter()
        .map(|(_, down)| down.round)
        .collect();
    assert_eq!(rounds, [0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_clock_that_was_ahead_hides_no_429() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    permits(&pace, 1).await;
    seen(&fixture, now_ms() + 86_400_000, None);
    pace.refresh(&cancel()).await.unwrap();
    tokio::time::advance(Duration::from_secs(9 * 3600)).await;
    permits(&pace, 1).await;
    seen(&fixture, now_ms(), None);
    assert_eq!(refused(&pace).await.reason, WaitReason::SlowDown);
    assert_eq!(fixture.rules().slow_downs.len(), 2);
}

#[tokio::test]
async fn a_notice_without_a_reason_is_a_refusal_only_when_it_comes_again() {
    let fixture = Fixture::new();
    let pace = fixture.hurried();
    assert!(pace.rest_once(&cancel()).await.unwrap());
    assert!(!pace.rest_once(&cancel()).await.unwrap());
    // The server hears of neither. Whoever asked tells it when it is one.
    assert!(fixture.rules().slow_downs.is_empty());
}
