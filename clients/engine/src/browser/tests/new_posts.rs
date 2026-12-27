//! A scan for new posts against an invented profile page and an invented server that
//! checks the stop rule as the real one does. No page here comes from Instagram.
use super::*;
use crate::{
    journal::Journal,
    lease::Lease,
    pace::tests::FakeHost,
    test_http::{self, Peer, Reply as HttpReply, claim},
};
use muselens_core::{
    contracts::{
        Validate,
        jobs::{ClaimResponse, EventBatchRequest},
    },
    coverage::{LoadedPost, NextStep, Pin, ScanMode, next_step},
};
use std::{
    collections::{BTreeMap, HashSet},
    os::unix::fs::PermissionsExt,
    sync::MutexGuard,
};
use uuid::Uuid;

const HEADER: f64 = 400.0;
const TILE: f64 = 300.0;
const VIEWPORT: f64 = 800.0;

#[derive(Clone)]
struct Tile {
    code: String,
    pin: &'static str,
    member: bool,
}
fn tile(code: impl Into<String>) -> Tile {
    Tile {
        code: code.into(),
        pin: "unpinned",
        member: true,
    }
}
fn tiles(prefix: &str, count: usize) -> Vec<Tile> {
    (0..count).map(|n| tile(format!("{prefix}{n}"))).collect()
}
fn codes(tiles: &[Tile]) -> HashSet<String> {
    tiles.iter().map(|tile| tile.code.clone()).collect()
}

/// The page stops loading at this many posts, as after a failed request.
#[derive(Clone, Copy)]
enum Stall {
    Never,
    UntilMovedUp(usize),
    UntilReloaded(usize),
    Always(usize),
}
type Change = Box<dyn FnMut(&mut Page) + Send>;
/// Three posts in a row. More load when the end of the page comes near.
struct Page {
    tiles: Vec<Tile>,
    per_load: usize,
    loaded: usize,
    y: f64,
    /// How far around the window the page keeps posts. None keeps all of them.
    keep: Option<f64>,
    /// The number of posts that the profile names.
    names: Option<usize>,
    stall: Stall,
    reads: usize,
    moves: usize,
    loads: usize,
    before_read: Change,
    /// This read does not recognize the grid as a whole.
    unclear_read: Option<usize>,
    /// The app counts requests of the page that failed. A stalled page adds to them during
    /// this many ways down.
    failing: Option<(Arc<FakeHost>, usize)>,
}
impl Page {
    fn new(tiles: Vec<Tile>, per_load: usize) -> Self {
        Self {
            loaded: per_load.min(tiles.len()),
            names: Some(tiles.len()),
            stall: Stall::Never,
            tiles,
            per_load,
            y: 0.0,
            keep: None,
            reads: 0,
            moves: 0,
            loads: 0,
            before_read: Box::new(|_| {}),
            unclear_read: None,
            failing: None,
        }
    }
    fn height(&self) -> f64 {
        (HEADER + self.loaded.div_ceil(3) as f64 * TILE).max(VIEWPORT)
    }
    fn move_to(&mut self, y: f64) {
        self.y = y.clamp(0.0, self.height() - VIEWPORT);
        let stalled = match self.stall {
            Stall::Never => false,
            Stall::UntilMovedUp(at) | Stall::UntilReloaded(at) | Stall::Always(at) => {
                self.loaded >= at
            }
        };
        if self.y < self.height() - 2.0 * VIEWPORT {
            return;
        }
        if !stalled {
            self.loaded = (self.loaded + self.per_load).min(self.tiles.len());
        } else if let Some((host, walks)) = &self.failing
            && self.loads < *walks
        {
            *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
        }
    }
    fn read(&mut self) -> Value {
        self.reads += 1;
        let mut change = std::mem::replace(&mut self.before_read, Box::new(|_| {}));
        change(self);
        self.before_read = change;
        let shown: Vec<&Tile> = self.tiles[..self.loaded]
            .iter()
            .enumerate()
            .filter(|(at, _)| {
                let top = HEADER + (at / 3) as f64 * TILE;
                self.keep
                    .is_none_or(|keep| top + TILE > self.y - keep && top < self.y + VIEWPORT + keep)
            })
            .map(|(_, tile)| tile)
            .collect();
        let mut value = sized_grid(self.y, self.height());
        value["profilePostCount"] = json!(self.names);
        let url = |tile: &Tile| format!("https://www.instagram.com/p/{}/", tile.code);
        let rows = || shown.iter().zip(1..);
        value["links"] = rows()
            .filter(|(tile, _)| tile.member)
            .map(|(tile, _)| url(tile))
            .collect();
        value["observations"] = rows()
            .filter(|(tile, _)| tile.member)
            .map(|(tile, at)| {
                json!({"url":url(tile),"pin_state":tile.pin,"owner":PROFILE,
                    "ownership":"exact_profile_grid","position":at})
            })
            .collect();
        value["unresolvedMembers"] = rows()
            .filter(|(tile, _)| !tile.member)
            .map(|(tile, at)| {
                json!({"shortcode":tile.code,"position":at,"pin_state":tile.pin,
                    "reason":"grid_membership_unresolved"})
            })
            .collect();
        value["coverageIncomplete"] = json!(self.unclear_read == Some(self.reads));
        value["postObservationCount"] = json!(value["links"].as_array().unwrap().len());
        value
    }
    fn answer(&mut self, request: &Value) -> Option<Reply> {
        let script = request["args"]["script"].as_str().unwrap_or("");
        let target = script
            .split_once("const requestedY = ")
            .and_then(|(_, rest)| rest.split_once(';'))
            .and_then(|(value, _)| value.parse::<f64>().ok());
        if request["op"] == "navigate" || request["op"] == "reload" {
            self.y = 0.0;
            self.loaded = self.per_load.min(self.tiles.len());
            if request["op"] == "reload" {
                self.loads += 1;
                if matches!(self.stall, Stall::UntilReloaded(_)) {
                    self.stall = Stall::Never;
                }
            }
            None
        } else if script == scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == scripts::grid(PROFILE).unwrap() {
            Some(Reply::json(self.read()))
        } else if script == scripts::reset(PROFILE).unwrap() {
            self.y = 0.0;
            Some(Reply::text("reset"))
        } else if script == scripts::scroll(PROFILE).unwrap() {
            if self.y >= self.height() - VIEWPORT - 1.0 {
                self.move_to(self.y);
                return Some(Reply::text("bottom"));
            }
            self.moves += 1;
            self.move_to(self.y + VIEWPORT * 0.85);
            Some(Reply::text("scrolled"))
        } else if script == scripts::search(PROFILE, "up").unwrap() {
            if matches!(self.stall, Stall::UntilMovedUp(_)) {
                self.stall = Stall::Never;
            }
            self.moves += 1;
            self.move_to(self.y - VIEWPORT * 0.85);
            Some(Reply::text("scrolled"))
        } else if let Some(y) = target {
            self.moves += 1;
            self.move_to(y);
            Some(Reply::text("scrolled"))
        } else {
            None
        }
    }
}

/// The part of the server that a scan needs.
#[derive(Default)]
struct Server {
    covered: HashSet<String>,
    skipped: HashSet<String>,
    refuse_stops: bool,
    refuse_events: bool,
    /// Position, pin and verified membership of the running scan.
    seen: BTreeMap<String, (i64, String, bool)>,
    pass: i64,
    sequence: i64,
    incomplete: bool,
    modes: HashSet<String>,
    refusals: usize,
    events: Vec<Value>,
    closed: bool,
    reached_end: bool,
    heartbeats: usize,
}
impl Server {
    fn knowing(tiles: &[Tile]) -> Self {
        Self {
            covered: codes(tiles),
            ..Self::default()
        }
    }
    fn begin(&mut self) {
        *self = Self {
            covered: std::mem::take(&mut self.covered),
            skipped: std::mem::take(&mut self.skipped),
            refuse_stops: self.refuse_stops,
            refuse_events: self.refuse_events,
            ..Self::default()
        };
    }
    fn open(&self) -> usize {
        let open = |(code, post): &(&String, &(i64, String, bool))| {
            !post.2 && !self.skipped.contains(*code)
        };
        self.seen.iter().filter(open).count()
    }
    fn may_stop(&self) -> bool {
        let mut seen: Vec<_> = self.seen.iter().collect();
        seen.sort_by_key(|(_, post)| post.0);
        let posts: Vec<_> = seen
            .iter()
            .map(|(code, (_, pin, _))| LoadedPost {
                post_code: code,
                pin: match pin.as_str() {
                    "pinned" => Pin::Pinned,
                    "unpinned" => Pin::Unpinned,
                    _ => Pin::Unknown,
                },
                covered: self.covered.contains(*code),
            })
            .collect();
        !self.refuse_stops
            && next_step(ScanMode::NewPosts, &posts, false) == NextStep::StopAtKnownPosts
    }
    fn discover(&mut self, body: &Value) -> HttpReply {
        let scan = &body["scan"];
        let pass = scan["pass_number"].as_i64().unwrap();
        if pass != self.pass {
            self.pass = pass;
            self.sequence = 0;
            self.reached_end = false;
        }
        assert_eq!(scan["batch_sequence"], self.sequence + 1);
        assert!(!self.closed);
        self.incomplete |= scan["coverage_incomplete"] == true;
        let posts = body["posts"].as_array().unwrap();
        for post in posts {
            let code = post["shortcode"].as_str().unwrap().to_owned();
            let entry = self.seen.entry(code).or_default();
            entry.0 = post["position"].as_i64().unwrap();
            entry.1 = post["pin_state"].as_str().unwrap().to_owned();
            entry.2 |= post["membership_state"] == "verified";
        }
        let end = scan["reached_end"] == true;
        if scan["final_batch"] == true {
            if self.incomplete || self.open() > 0 || (!end && !self.may_stop()) {
                self.refusals += 1;
                return HttpReply::Json(409, json!({"code":"conflict","message":"Not proven."}));
            }
            self.closed = true;
        }
        self.sequence += 1;
        self.reached_end |= end;
        self.modes.insert(scan["mode"].as_str().unwrap().to_owned());
        let accepted: Vec<_> = posts
            .iter()
            .map(|post| {
                let code = post["shortcode"].as_str().unwrap();
                json!({"shortcode":code,"post_id":post["position"],"frontier_member":false,
                    "disposition":if self.covered.contains(code) {"known_terminal"} else {"new"}})
            })
            .collect();
        HttpReply::Json(
            200,
            json!({"accepted":accepted,"duplicate":false,
                "scan_state":if self.closed {"closed"} else {"accepting"}}),
        )
    }
    fn worklist(&self, job: &ClaimResponse, after: i64) -> HttpReply {
        let done = |code: &String| self.covered.contains(code) && !self.skipped.contains(code);
        let mut work: Vec<_> = self
            .seen
            .iter()
            .filter(|(code, post)| !done(code) || !post.2)
            .collect();
        work.sort_by_key(|(_, post)| post.0);
        let history = self.seen.len() - work.len();
        let rest: Vec<_> = work.iter().filter(|(_, post)| post.0 > after).collect();
        let posts: Vec<_> = rest
            .iter()
            .take(200)
            .map(|(code, (position, _, verified))| {
                let mut post = json!({"post_id":position,"shortcode":code,
                    "canonical_url":format!("https://www.instagram.com/p/{code}/"),
                    "discovery_position":position,
                    "membership_state":if *verified {"verified"} else {"unresolved"}});
                if self.skipped.contains(*code) {
                    post["acquisition_skipped"] = json!(true);
                    post["skip_stage"] = json!("membership");
                    post["skip_reason"] = json!("membership_unverified");
                }
                post
            })
            .collect();
        let next = (rest.len() > 200).then(|| posts[199]["post_id"].clone());
        let skipped = work.iter().filter(|(code, _)| self.skipped.contains(*code));
        HttpReply::Json(
            200,
            json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":self.seen.len(),"history_terminal_count":history,
                "coverage_closed":self.closed,"unresolved_count":self.open(),
                "acquisition_skipped_count":skipped.count(),"next_after_post_id":next,"posts":posts}),
        )
    }
}

struct World {
    page: Arc<Mutex<Page>>,
    server: Arc<Mutex<Server>>,
    /// What the claim says: a scan for new posts is enough.
    ready: bool,
    sends_covered: bool,
    /// The owner asked for a full pass.
    rescan: bool,
    /// The limits of the server, and what happens in a wait of more than ten minutes.
    limits: Option<Limits>,
}
#[derive(Clone, Copy)]
struct Limits {
    /// Seconds after which the server takes the job back without a heartbeat.
    lease: i64,
    meanwhile: Meanwhile,
}
#[derive(Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    Stopped,
    Offline,
    Asleep(u64),
}
impl World {
    fn new(page: Page, server: Server) -> Self {
        Self {
            page: Arc::new(Mutex::new(page)),
            server: Arc::new(Mutex::new(server)),
            ready: true,
            sends_covered: true,
            rescan: false,
            limits: None,
        }
    }
    fn page(&self) -> MutexGuard<'_, Page> {
        self.page.lock().unwrap()
    }
    fn server(&self) -> MutexGuard<'_, Server> {
        self.server.lock().unwrap()
    }
    async fn scan(&self) -> Result<discovery::Discovery> {
        self.server().begin();
        let mut job = claim(Uuid::new_v4());
        job.post_skip_contract = Some(2);
        let mut head = serde_json::to_value(&job.head_sync).unwrap();
        head["bootstrap_status"] = json!(if self.ready { "ready" } else { "partial" });
        job.head_sync = serde_json::from_value(head).unwrap();
        job.covered_posts = self
            .sends_covered
            .then(|| self.server().covered.iter().cloned().collect());
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        journal
            .begin(job.campaign_id, Some(PROFILE.into()), &"a".repeat(64))
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let limits = self.limits;
        let lease_end = move || {
            let lease = chrono::Duration::seconds(limits.unwrap().lease);
            (crate::wake::now() + lease).to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
        };
        if limits.is_some() {
            job.lease_expires_at = serde_json::from_value(json!(lease_end())).unwrap();
        }
        let offline = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gone = offline.clone();
        // The server takes back a job without heartbeats.
        let mut held_until = crate::wake::now()
            + chrono::Duration::seconds(limits.map_or(1_000_000, |limits| limits.lease));
        let (server, asked) = (self.server.clone(), job.clone());
        let reply = move |request: &test_http::Observation| {
            let mut server = server.lock().unwrap();
            if gone.load(std::sync::atomic::Ordering::SeqCst) {
                return HttpReply::Disconnect;
            }
            if crate::wake::now() >= held_until {
                return HttpReply::Json(409, json!({"code":"expired_lease","message":"No."}));
            }
            if request.path.ends_with("/discoveries") {
                server.discover(&request.body)
            } else if request.path.ends_with("/events") {
                EventBatchRequest::decode(request.body.clone()).unwrap();
                assert_eq!(
                    request.body["request_id"].as_str(),
                    request.idempotency.as_deref()
                );
                // The note comes before the batch that ends the pass.
                assert!(!server.reached_end);
                if server.refuse_events {
                    return HttpReply::Json(404, json!({"code":"not_found","message":"No."}));
                }
                server.events.push(request.body["events"][0].clone());
                HttpReply::Json(200, json!({"accepted_through":1,"duplicate":false}))
            } else if request.path.ends_with("/worklist") {
                server.worklist(&asked, request.body["after_post_id"].as_i64().unwrap())
            } else if let Some(limits) = limits {
                server.heartbeats += 1;
                held_until = crate::wake::now() + chrono::Duration::seconds(limits.lease);
                HttpReply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":lease_end()}),
                )
            } else {
                HttpReply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":asked.lease_expires_at}),
                )
            }
        };
        let peer = Peer::answering(Uuid::new_v4(), reply).await;
        let retries = if limits.is_some() { 5 } else { 0 };
        let cancellation = Cancellation::default();
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal.clone(),
            cancellation.clone(),
            retries,
            1.0,
            1.0,
        )
        .await
        .unwrap();
        let fixture = crate::pace::tests::Fixture::new();
        if let Some((host, _)) = &mut self.page().failing {
            *host = fixture.host.clone();
            host.facts.lock().unwrap().failed = Some(0);
        }
        let page = self.page.clone();
        let driver = Driver::new(move |request| page.lock().unwrap().answer(request));
        let mut configured = settings();
        configured.action_pacing =
            crate::pacing::ActionPacing::asking(crate::pace::tests::generous_in(&fixture));
        if let Some(Limits { lease, meanwhile }) = self.limits {
            fixture.rules().slow_down_lists();
            let mut happened = false;
            // A wait that has to outlast a short lease.
            let long = if lease < 5 { 4.0 } else { 1.0 };
            let pace = fixture.skipping(long, move || {
                if std::mem::replace(&mut happened, true) {
                    return;
                }
                match meanwhile {
                    Meanwhile::Nothing => {}
                    Meanwhile::Stopped => cancellation.cancel(),
                    Meanwhile::Offline => offline.store(true, std::sync::atomic::Ordering::SeqCst),
                    Meanwhile::Asleep(seconds) => {
                        crate::wake::testing::sleep(Duration::from_secs(seconds));
                    }
                }
            });
            configured.action_pacing = crate::pacing::ActionPacing::shared(pace, false);
            crate::pace::tests::unpaced();
        }
        configured.rescan = self.rescan;
        // Long enough for a busy computer. The invented page loads only when it moves, so
        // a longer wait never changes what a scan sees.
        configured.media = 0.25;
        configured.poll = 0.0005;
        configured.idle_checks = 2;
        configured.max_scrolls = 1_000;
        let mut browser = Browser::begin(
            driver.pipe.clone(),
            configured,
            lease.browser_cancellation(),
        )
        .await
        .unwrap();
        let result = discovery::discover(&mut browser, &peer.client, &job, &journal, &lease).await;
        browser.close().await.unwrap();
        if let Some(limits) = limits {
            assert_eq!(
                lease.unanswered().await,
                limits.meanwhile == Meanwhile::Offline
            );
        }
        lease.stop().await.unwrap();
        peer.finish().await;
        if self.limits.is_some() {
            let rested = fixture.host.rested.lock().unwrap().clone();
            assert!(rested.iter().any(|seconds| *seconds > 600), "{rested:?}");
        }
        result
    }
}

/// More posts than a slowed login lists without a long rest.
fn large(lease: i64, meanwhile: Meanwhile) -> World {
    let mut page = Page::new(tiles("Post", 480), 12);
    page.keep = Some(3.0 * VIEWPORT);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.limits = Some(Limits { lease, meanwhile });
    world
}

async fn read_to_its_end(lease: i64, meanwhile: Meanwhile) -> usize {
    let world = large(lease, meanwhile);
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
    assert_eq!(world.server().seen.len(), 480);
    // The page was not opened again.
    assert_eq!(world.page().loads, 0);
    world.server().heartbeats
}

#[tokio::test]
async fn a_large_profile_is_read_to_its_end_through_long_rests() {
    // The long wait lasts longer than the lease, which only the heartbeats keep.
    assert!(read_to_its_end(3, Meanwhile::Nothing).await > 4);
}

#[tokio::test]
async fn a_short_sleep_in_a_long_wait_keeps_the_page() {
    read_to_its_end(90, Meanwhile::Asleep(45)).await;
}

#[tokio::test]
async fn a_long_wait_ends_with_the_owner_and_with_the_lease() {
    for (lease, meanwhile, kind) in [
        (60, Meanwhile::Stopped, Kind::Stopped),
        (3, Meanwhile::Offline, Kind::LeaseLost),
        (3, Meanwhile::Asleep(3_600), Kind::LeaseLost),
    ] {
        let world = large(lease, meanwhile);
        let error = world.scan().await.err().unwrap();
        assert_eq!(error.kind, kind);
        // What was found is not taken for the whole list.
        assert!(!world.server().closed && !world.server().reached_end);
    }
}

/// A browser on this page, at the top of the list.
async fn browser_on(
    page: &Arc<Mutex<Page>>,
    pacing: crate::pacing::ActionPacing,
) -> (Driver, Browser) {
    let shown = page.clone();
    let driver = Driver::new(move |request| shown.lock().unwrap().answer(request));
    let mut configured = settings();
    configured.action_pacing = pacing;
    configured.poll = 0.01;
    let browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    (driver, browser)
}

#[tokio::test]
async fn the_list_is_read_in_one_go_with_short_rests() {
    let page = Arc::new(Mutex::new(Page::new(tiles("Post", 60), 60)));
    let pacing = crate::pacing::ActionPacing::shared(crate::pace::tests::generous(), false);
    let (driver, mut browser) = browser_on(&page, pacing).await;
    let mut grid = browser.grid().await.unwrap();
    let started = Instant::now();
    for _ in 0..6 {
        grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
    }
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(page.lock().unwrap().moves, 6);
    let rests = driver.messages();
    let rests = rests.iter().filter(|m| m.starts_with("Request pacing"));
    assert_eq!(rests.count(), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn every_group_of_posts_costs_one_permit() {
    let fixture = crate::pace::tests::Fixture::new();
    let page = Arc::new(Mutex::new(Page::new(tiles("Post", 240), 12)));
    let pacing = crate::pacing::ActionPacing::shared(fixture.hurried(), false);
    let (_driver, mut browser) = browser_on(&page, pacing).await;
    let mut grid = browser.grid().await.unwrap();
    while !grid.bottom || grid.observations.len() < 240 {
        grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
    }
    let (permits, scrolls) = (fixture.rules().granted, page.lock().unwrap().moves);
    // The first twelve posts came with the page.
    assert!((19..=22).contains(&permits), "{permits} for {scrolls}");
    assert!(scrolls > permits);
    browser.close().await.unwrap();
    crate::pace::tests::unpaced();
}

#[tokio::test]
async fn no_scroll_follows_a_429_that_only_the_app_saw() {
    let fixture = crate::pace::tests::Fixture::new();
    let page = Arc::new(Mutex::new(Page::new(tiles("Post", 60), 60)));
    let pacing = crate::pacing::ActionPacing::shared(fixture.hurried(), false);
    let (_driver, mut browser) = browser_on(&page, pacing).await;
    let grid = browser.grid().await.unwrap();
    let grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
    fixture.host.facts.lock().unwrap().slow_down = Some(crate::pace::SeenSlowDown {
        at_ms: chrono::Utc::now().timestamp_millis() as u64,
        retry_after_at_ms: None,
    });
    let refused = browser.scroll_discovery(&grid, |_| {}).await.err().unwrap();
    assert_eq!(refused.kind, Kind::PaceWait);
    assert_eq!(page.lock().unwrap().moves, 1);
    browser.close().await.unwrap();
    crate::pace::tests::unpaced();
}

#[tokio::test]
async fn no_scroll_starts_before_the_next_posts_are_there() {
    let mut page = Page::new(tiles("Post", 36), 12);
    page.loaded = 12;
    page.stall = Stall::Always(0);
    page.y = page.height() - VIEWPORT;
    page.before_read = Box::new(|page| {
        // The answer to the last scroll comes late.
        if page.reads == 4 {
            page.loaded = 24;
        }
    });
    let page = Arc::new(Mutex::new(page));
    let pacing = crate::pacing::ActionPacing::fixed(Duration::from_secs(5));
    let (_driver, mut browser) = browser_on(&page, pacing).await;
    let before = browser.grid().await.unwrap();
    assert!(before.bottom);
    let started = Instant::now();
    let after = browser.scroll_discovery(&before, |_| {}).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(after.observations.len(), 24);
    // Before that there was nowhere to go.
    assert_eq!(after.scroll, before.scroll + VIEWPORT * 0.85);
    assert_eq!(page.lock().unwrap().moves, 1);
    browser.close().await.unwrap();
}

/// The posts a page has to load before the rule of `core` lets a scan stop.
fn enough(tiles: &[Tile], covered: &HashSet<String>, per_load: usize) -> usize {
    let posts: Vec<_> = tiles
        .iter()
        .map(|tile| LoadedPost {
            post_code: &tile.code,
            pin: if tile.pin == "pinned" {
                Pin::Pinned
            } else {
                Pin::Unpinned
            },
            covered: covered.contains(&tile.code),
        })
        .collect();
    (1..)
        .map(|loads| (loads * per_load).min(posts.len()))
        .find(|loaded| {
            next_step(
                ScanMode::NewPosts,
                &posts[..*loaded],
                *loaded == posts.len(),
            ) != NextStep::Scroll
        })
        .unwrap()
}

#[tokio::test]
async fn a_scan_collects_the_new_posts_and_stops_at_known_ones() {
    for per_load in [12, 24, 48] {
        for new in [0, 1, 11, 12, 30, 70] {
            let known = tiles("Known", 400);
            let feed = [tiles("New", new), known.clone()].concat();
            let needed = enough(&feed, &codes(&known), per_load);
            let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
            let work = world.scan().await.unwrap();
            let why = format!("{new} new, {per_load} per load");
            assert!(work.coverage_closed && !work.reached_end, "{why}");
            assert_eq!(work.shortcodes.len(), new, "{why}");
            assert_eq!(world.server().refusals, 0, "{why}");
            // The page itself loads the next posts when its end comes near.
            let loaded = world.page().loaded;
            assert!(loaded <= needed + per_load, "{why}: {loaded} for {needed}");
            if needed == per_load {
                assert_eq!(world.page().moves, 0, "{why}");
            }
        }
    }
}

#[tokio::test]
async fn pinned_posts_do_not_hide_new_ones_or_prevent_the_stop() {
    for per_load in [12, 24, 48] {
        let known = tiles("Known", 300);
        let mut pinned = vec![known[200].clone(), tile("NewPinned"), known[90].clone()];
        for post in &mut pinned {
            post.pin = "pinned";
        }
        let mut below = known.clone();
        below.remove(200);
        below.remove(90);
        let feed = [pinned, tiles("New", 5), below].concat();
        let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes.len(), 6);
        assert!(work.shortcodes.contains(&"NewPinned".to_owned()));
        assert!(world.page().loaded <= 24 + per_load);
    }
}

#[tokio::test]
async fn a_skipped_post_that_stays_unreadable_does_not_prevent_the_stop() {
    for per_load in [12, 24, 48] {
        let mut known = tiles("Known", 300);
        for at in [1, 9, 20, 21] {
            known[at].member = false;
        }
        let feed = [tiles("New", 3), known.clone()].concat();
        let mut server = Server::knowing(&known);
        server.skipped = [1, 9, 20, 21].map(|at| known[at].code.clone()).into();
        let world = World::new(Page::new(feed, per_load), server);
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes, ["New0", "New1", "New2"]);
        assert!(world.page().loaded <= 24 + per_load);
    }
}

#[tokio::test]
async fn an_unreadable_new_post_stays_open_and_takes_the_scan_to_the_end() {
    let known = tiles("Known", 60);
    let mut feed = [tiles("New", 2), known.clone()].concat();
    feed[1].member = false;
    let world = World::new(Page::new(feed, 12), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed && work.reached_end);
    assert_eq!(work.unresolved_count, 1);
    assert_eq!(work.membership_skip_candidates, ["New1"]);
}

#[tokio::test]
async fn an_interrupted_scan_leaves_a_gap_that_the_next_one_fills() {
    for per_load in [12, 24, 48] {
        // The newest 40 were saved before the interruption, so the server knows them but
        // does not call them covered. The 25 below them were never seen.
        let known = tiles("Known", 300);
        let feed = [tiles("Saved", 40), tiles("Gap", 25), known.clone()].concat();
        let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes.len(), 65);
    }
}

#[tokio::test]
async fn a_complete_pass_and_a_server_without_the_list_go_to_the_end() {
    for (ready, sends_covered, mode) in [(false, true, "bootstrap"), (true, false, "head")] {
        let known = tiles("Known", 90);
        let feed = [tiles("New", 2), known.clone()].concat();
        let mut world = World::new(Page::new(feed, 24), Server::knowing(&known));
        world.ready = ready;
        world.sends_covered = sends_covered;
        let work = world.scan().await.unwrap();
        assert!(work.reached_end);
        assert_eq!(work.coverage_closed, mode == "head");
        assert_eq!(world.server().seen.len(), 92);
        assert_eq!(world.server().modes, HashSet::from([mode.to_owned()]));
    }
}

#[tokio::test]
async fn an_unknown_mark_on_a_post_takes_the_scan_to_the_end_and_closes_it() {
    let known = tiles("Known", 90);
    let mut feed = known.clone();
    feed[4].pin = "unknown";
    let world = World::new(Page::new(feed, 24), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(world.server().seen.len(), 90);
}

#[tokio::test]
async fn a_pin_that_loads_late_is_corrected_on_the_server() {
    for first in ["unknown", "unpinned"] {
        let known = tiles("Known", 200);
        let mut feed = [vec![known[150].clone()], tiles("New", 2), known.clone()].concat();
        feed.remove(153);
        feed[0].pin = first;
        let mut page = Page::new(feed, 24);
        page.before_read = Box::new(|page| {
            if page.reads == 2 {
                page.tiles[0].pin = "pinned";
            }
        });
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end, "{first}");
        assert_eq!(world.server().seen["Known150"].1, "pinned", "{first}");
        assert_eq!(work.shortcodes, ["New0", "New1"], "{first}");
    }
}

#[tokio::test]
async fn a_post_that_appears_late_is_not_missed() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 24);
    page.before_read = Box::new(|page| {
        if page.reads == 2 {
            page.tiles.insert(0, tile("Late"));
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
    assert_eq!(work.shortcodes, ["Late"]);
}

#[tokio::test]
async fn a_page_that_jumps_ahead_is_read_again_from_the_last_known_post() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 90), known.clone()].concat();
    let mut page = Page::new(feed.clone(), 48);
    page.keep = Some(0.0);
    let mut jumped = false;
    page.before_read = Box::new(move |page| {
        if page.moves == 2 && !jumped {
            jumped = true;
            page.loaded = 96;
            page.y += 2_500.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
    assert_eq!(work.shortcodes.len(), 90);
}

#[tokio::test]
async fn posts_that_cannot_be_reached_leave_the_scan_open() {
    // Every read shows other posts than the one before, so nothing proves that none is
    // missing between them.
    let known = tiles("Known", 200);
    let feed = [tiles("New", 30), known.clone()].concat();
    let mut page = Page::new(feed, 48);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        if page.moves > 0 && page.y < 3_000.0 {
            page.loaded = 96;
            page.y = 3_000.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    // It stops at the known posts all the same: the rest would not close it.
    assert!(!work.coverage_closed && !work.reached_end);
    assert!(work.passes[0].coverage_incomplete);
    assert!(world.page().loaded < 200);
}

#[tokio::test]
async fn a_page_that_opens_in_the_middle_is_read_from_the_top() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 9), known.clone()].concat();
    let mut page = Page::new(feed, 48);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        if page.reads == 1 {
            page.y = 2_000.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed);
    assert_eq!(work.shortcodes.len(), 9);
}

#[tokio::test]
async fn a_refused_stop_continues_to_the_end_once() {
    let known = tiles("Known", 90);
    let mut server = Server::knowing(&known);
    server.refuse_stops = true;
    let world = World::new(Page::new(known, 24), server);
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(world.server().refusals, 1);
}

#[tokio::test]
async fn a_page_that_stops_loading_is_not_the_end_of_the_profile() {
    let known = tiles("Known", 100);
    let feed = [tiles("New", 60), known.clone()].concat();
    for (stall, names, ready, closed) in [
        (Stall::UntilMovedUp(36), true, true, true),
        (Stall::UntilMovedUp(36), true, false, false),
        // Without a known post below the new ones the scan stays open.
        (Stall::Always(36), true, true, false),
        (Stall::Always(36), false, true, false),
        (Stall::Always(72), false, true, true),
    ] {
        let mut page = Page::new(feed.clone(), 12);
        page.stall = stall;
        page.names = names.then_some(feed.len());
        let mut world = World::new(page, Server::knowing(&known));
        world.ready = ready;
        let work = world.scan().await.unwrap();
        assert_eq!(work.coverage_closed, closed);
        let seen = world.server().seen.len();
        match stall {
            Stall::Always(at) => assert_eq!(seen, at),
            _ => assert!(seen == feed.len() || (ready && seen > 60)),
        }
    }
}

#[tokio::test]
async fn a_first_pass_that_stops_early_is_walked_again() {
    // Later scans stop at the newest posts, so nothing below a false end is found again.
    for (stall, names, seen, loads) in [
        (Stall::UntilReloaded(36), Some(160), 160, 1),
        // The last load failed.
        (Stall::UntilReloaded(156), Some(160), 160, 1),
        (Stall::Never, Some(163), 160, 0),
        (Stall::Never, Some(168), 160, 1),
        // Without a number every end is doubtful.
        (Stall::Never, None, 160, 1),
        // The second walk went deeper, so its end needs a third.
        (Stall::UntilReloaded(36), None, 160, 2),
        // The profile names posts that it does not show. The same end twice settles it.
        (Stall::Never, Some(200), 160, 1),
    ] {
        let mut page = Page::new(tiles("Post", 160), 12);
        page.stall = stall;
        page.keep = Some(900.0);
        page.names = names;
        let mut world = World::new(page, Server::default());
        world.ready = false;
        let work = world.scan().await.unwrap();
        assert!(work.reached_end && !work.passes[0].coverage_incomplete);
        assert_eq!(world.server().seen.len(), seen);
        assert_eq!(world.page().loads, loads);
        let server = world.server();
        if names == Some(200) {
            assert_eq!(server.events.len(), 1);
            assert_eq!(
                server.events[0]["event_type"],
                "full_pass_below_shown_count"
            );
            assert_eq!(
                server.events[0]["payload"],
                json!({"shown":200,"found":160,"last_shortcode":"Post159"})
            );
        } else {
            assert!(server.events.is_empty());
        }
    }
}

/// A first pass, or one that the owner asked for, over 159 posts.
fn full_pass(at: usize, names: Option<usize>, failing: usize) -> World {
    let mut page = Page::new(tiles("Post", 159), 12);
    page.names = names;
    page.failing = Some((FakeHost::new(), failing));
    page.before_read = Box::new(move |page| {
        page.stall = if page.loads < failing {
            Stall::Always(at)
        } else {
            Stall::Never
        };
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world
}

#[tokio::test]
async fn an_end_with_a_failed_request_is_not_the_end_of_the_profile() {
    for (at, names, failing, seen, loads) in [
        // The page failed at the same post twice.
        (36, Some(159), 2, 159, 2),
        (36, None, 2, 159, 3),
        // The last three posts did not load. Without the failure that would be usual.
        (156, Some(159), 1, 159, 1),
        // The number is wrong, so two ways down without a failure settle it.
        (36, Some(200), 1, 159, 2),
    ] {
        let world = full_pass(at, names, failing);
        let work = world.scan().await.unwrap();
        assert_eq!(world.server().seen.len(), seen, "{at} {names:?}");
        assert!(work.reached_end && !work.passes[0].coverage_incomplete);
        assert_eq!(world.page().loads, loads, "{at} {names:?}");
    }
}

#[tokio::test]
async fn a_profile_that_fails_every_time_stays_open() {
    let world = full_pass(36, Some(159), usize::MAX);
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
    assert_eq!(world.page().loads, 3);
    assert!(world.server().events.is_empty());
}

#[tokio::test]
async fn a_failed_way_down_that_went_deeper_is_not_forgotten() {
    // Later ways down end higher up and without a failure. Posts below were seen before.
    let mut world = full_pass(60, None, 1);
    world.page().before_read = Box::new(|page| {
        page.stall = Stall::Always(if page.loads == 0 { 60 } else { 24 });
    });
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn a_way_down_that_ends_above_a_failed_one_is_not_the_end() {
    // The number is off by three, a scan for new posts, and a pass that the owner asked for.
    for (posts, first, ready, rescan) in [
        (159, 156, false, false),
        (39, 36, true, false),
        (159, 60, false, true),
    ] {
        let mut page = Page::new(tiles("New", posts), 12);
        page.failing = Some((FakeHost::new(), 1));
        page.before_read = Box::new(move |page| {
            page.stall = Stall::Always(if page.loads == 0 { first } else { 24 });
        });
        let mut world = World::new(page, Server::knowing(&tiles("Known", 40)));
        world.ready = ready;
        world.rescan = rescan;
        let work = world.scan().await.unwrap();
        assert!(!work.coverage_closed, "{posts} {first}");
        assert!(work.passes[0].coverage_incomplete, "{posts} {first}");
    }
}

/// Every post loads, but another request of the page fails.
fn side_failures(posts: usize, names: Option<usize>, during: fn(&Page) -> bool) -> World {
    let mut page = Page::new(tiles("Post", posts), 12);
    page.names = names;
    page.failing = Some((FakeHost::new(), 0));
    page.before_read = Box::new(move |page| {
        if during(page) {
            let (host, _) = page.failing.as_ref().unwrap();
            *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
        }
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world
}

#[tokio::test]
async fn a_failure_far_ahead_of_the_drawn_posts_is_not_forgotten() {
    // The page loads far ahead but draws only the posts near the window. Drawing the last
    // loaded ones does not prove that it went on after the failure.
    for keep in [None, Some(0.0), Some(900.0), Some(1_600.0)] {
        let mut page = Page::new(tiles("Post", 159), 48);
        page.keep = keep;
        page.stall = Stall::Always(96);
        page.failing = Some((FakeHost::new(), 0));
        let mut counted = None;
        page.before_read = Box::new(move |page| {
            let near = page.y >= page.height() - 6.0 * VIEWPORT;
            if page.loaded == 96 && near && counted != Some(page.loads) {
                counted = Some(page.loads);
                let (host, _) = page.failing.as_ref().unwrap();
                *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
            }
        });
        let mut world = World::new(page, Server::default());
        world.ready = false;
        world.rescan = true;
        let work = world.scan().await.unwrap();
        assert!(work.passes[0].coverage_incomplete, "{keep:?}");
    }
}

#[tokio::test]
async fn failures_that_hide_no_post_do_not_keep_a_pass_open() {
    let at_the_top = |page: &Page| page.y == 0.0;
    let always = |_: &Page| true;
    for (posts, names, during, loads) in [
        // Posts that load later prove that the page went on.
        (159, Some(160), at_the_top as fn(&Page) -> bool, 0),
        (159, Some(200), at_the_top, 1),
        (159, None, at_the_top, 1),
        // A few missing posts are usual, so the same end twice is enough.
        (159, Some(160), always, 1),
        (5, None, always, 1),
    ] {
        let world = side_failures(posts, names, during);
        let work = world.scan().await.unwrap();
        assert!(!work.passes[0].coverage_incomplete, "{posts} {names:?}");
        assert_eq!(world.page().loads, loads, "{posts} {names:?}");
    }
}

#[tokio::test]
async fn a_failed_request_costs_nothing_when_every_post_was_found() {
    // The page tried again by itself.
    let world = full_pass(36, Some(159), 0);
    {
        let mut page = world.page();
        page.failing.as_mut().unwrap().1 = 1;
        page.stall = Stall::UntilMovedUp(36);
        page.before_read = Box::new(|_| {});
    }
    let work = world.scan().await.unwrap();
    assert!(!work.passes[0].coverage_incomplete);
    let page = world.page();
    let (host, _) = page.failing.as_ref().unwrap();
    assert!(host.facts.lock().unwrap().failed > Some(0));
    assert_eq!((page.loads, world.server().seen.len()), (0, 159));
}

#[tokio::test]
async fn a_full_pass_that_the_owner_asked_for_does_not_end_at_a_failed_request() {
    // It always goes down twice. The page loads anew in between.
    let mut world = full_pass(36, Some(159), 2);
    world.rescan = true;
    let work = world.scan().await.unwrap();
    assert_eq!(world.server().seen.len(), 159);
    assert!(work.passes.iter().all(|pass| !pass.coverage_incomplete));
    assert_eq!(world.page().loads, 3);
}

#[tokio::test]
async fn a_scan_for_new_posts_does_not_end_at_a_failed_request() {
    // One new post is missing below the others, and no known one is there.
    for (failing, found, loads) in [(1, 13, 1), (0, 13, 0)] {
        let mut page = Page::new(tiles("New", 13), 12);
        page.failing = Some((FakeHost::new(), failing));
        page.before_read = Box::new(move |page| {
            page.stall = if page.loads < failing {
                Stall::Always(12)
            } else {
                Stall::Never
            };
        });
        let world = World::new(page, Server::knowing(&tiles("Known", 40)));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed);
        assert_eq!(world.server().seen.len(), found);
        assert_eq!(world.page().loads, loads);
    }
}

#[tokio::test]
async fn a_failed_last_load_of_a_large_profile_is_noticed() {
    // The 11 missing posts are less than 2 percent.
    let mut page = Page::new(tiles("Post", 803), 12);
    page.stall = Stall::UntilReloaded(792);
    page.keep = Some(900.0);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
    assert_eq!(world.server().seen.len(), 803);
    assert_eq!(world.page().loads, 1);
}

#[tokio::test]
async fn an_earlier_end_does_not_confirm_a_doubtful_one() {
    // The page stops at another post each time, always before the end of the profile.
    let mut page = Page::new(tiles("Post", 160), 12);
    page.stall = Stall::Always(60);
    page.before_read = Box::new(|page| {
        page.stall = Stall::Always([60, 36, 48, 24][page.loads % 4]);
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed && work.passes[0].coverage_incomplete);
    assert!(world.server().events.is_empty());
    assert_eq!(world.page().loads, 3);
}

#[tokio::test]
async fn two_short_walks_do_not_confirm_each_other() {
    // The first walk went to 36 posts, so none of the ends at 12 can be true.
    let mut page = Page::new(tiles("Post", 160), 12);
    page.before_read = Box::new(|page| {
        page.stall = Stall::Always(if page.loads == 0 { 36 } else { 12 });
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn known_posts_that_are_all_pinned_do_not_prove_the_end() {
    let mut pinned = tiles("Known", 3);
    for post in &mut pinned {
        post.pin = "pinned";
    }
    let mut page = Page::new([pinned, tiles("New", 60)].concat(), 12);
    page.stall = Stall::Always(36);
    let world = World::new(page, Server::knowing(&tiles("Known", 3)));
    assert!(!world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_known_last_post_needs_no_further_moves() {
    let known = tiles("Known", 15);
    let mut moves = Vec::new();
    for names in [15, 20] {
        let mut page = Page::new(known.clone(), 12);
        page.names = Some(names);
        let world = World::new(page, Server::knowing(&known));
        assert!(world.scan().await.unwrap().coverage_closed);
        moves.push(world.page().moves);
    }
    assert_eq!(moves[0], moves[1]);
}

#[tokio::test]
async fn an_older_server_does_not_keep_the_scan_open() {
    let mut page = Page::new(tiles("Post", 160), 12);
    page.names = Some(200);
    let mut world = World::new(page, Server::knowing(&tiles("Post", 160)));
    world.sends_covered = false;
    assert!(world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_refused_note_does_not_end_the_job() {
    let mut page = Page::new(tiles("Post", 160), 12);
    page.names = Some(200);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.server().refuse_events = true;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn an_old_post_with_a_misread_pin_does_not_prove_the_end() {
    for pin in ["unknown", "unpinned"] {
        let known = tiles("Known", 100);
        let mut first = known[50].clone();
        first.pin = pin;
        let feed = [vec![first], tiles("New", 60), known.clone()].concat();
        let mut page = Page::new(feed, 12);
        page.stall = Stall::Always(36);
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(!work.coverage_closed, "{pin}");
        assert!(work.passes[0].coverage_incomplete, "{pin}");
    }
}

#[tokio::test]
async fn a_small_profile_closes_when_the_count_is_off_by_one() {
    let mut pinned = tiles("Known", 3);
    for post in &mut pinned {
        post.pin = "pinned";
    }
    let mut page = Page::new([pinned, tiles("New", 10)].concat(), 12);
    page.names = Some(14);
    let world = World::new(page, Server::knowing(&tiles("Known", 4)));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(work.shortcodes.len(), 10);
    assert_eq!(world.page().loads, 0);
}

#[tokio::test]
async fn a_scan_without_known_posts_closes_when_the_same_end_comes_twice() {
    // All known posts are gone. The number is off by more than usual, or far off.
    for (names, closed, loads) in [(Some(22), true, 1), (Some(40), false, 0), (None, false, 0)] {
        let mut page = Page::new(tiles("New", 15), 12);
        page.names = names;
        let world = World::new(page, Server::knowing(&tiles("Known", 40)));
        let work = world.scan().await.unwrap();
        assert!(work.reached_end);
        assert_eq!(work.coverage_closed, closed, "{names:?}");
        assert_eq!(world.page().loads, loads, "{names:?}");
    }
}

#[tokio::test]
async fn an_empty_list_of_known_posts_does_not_prove_the_end() {
    let mut page = Page::new(tiles("New", 160), 12);
    page.stall = Stall::Always(36);
    let world = World::new(page, Server::default());
    assert!(!world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_read_during_a_scroll_does_not_keep_the_scan_open() {
    // The page reads 2 to 9 once each without a recognizable grid.
    let mut open = Vec::new();
    for bad in 2..10 {
        let known = tiles("Known", 200);
        let mut page = Page::new([tiles("New", 20), known.clone()].concat(), 12);
        page.unclear_read = Some(bad);
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.shortcodes.len() >= 12);
        if !work.coverage_closed {
            open.push(bad);
        }
    }
    println!("open after an unclear read: {open:?}");
    assert!(open.len() <= 2, "{open:?}");
}

#[tokio::test]
async fn other_posts_in_the_confirming_read_do_not_confirm_the_stop() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 24);
    page.before_read = Box::new(|page| {
        if page.reads == 2 {
            page.tiles.splice(0..0, tiles("Late", 24));
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed || world.server().seen.contains_key("Late0"));
}

#[tokio::test]
async fn a_refused_stop_is_asked_again_after_a_correction() {
    for late in [3, 6] {
        let known = tiles("Known", 200);
        let mut feed = known.clone();
        feed[5].member = false;
        let mut page = Page::new(feed, 24);
        page.before_read = Box::new(move |page| {
            if page.reads == late {
                page.tiles[5].member = true;
            }
        });
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end, "read {late}");
        assert_eq!(world.server().refusals, 1, "read {late}");
        assert!(world.page().loaded < 100, "read {late}");
    }
}

#[tokio::test]
async fn one_read_without_a_clear_pin_changes_nothing() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 30), known.clone()].concat();
    let mut page = Page::new(feed, 12);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        page.tiles[0].pin = if page.moves == 1 {
            "unknown"
        } else {
            "unpinned"
        };
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
}

#[tokio::test]
async fn a_mark_that_never_settles_does_not_hold_the_scan() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 48);
    page.before_read = Box::new(|page| {
        page.tiles[0].pin = if page.reads % 2 == 0 {
            "pinned"
        } else {
            "unpinned"
        };
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed);
    assert!(world.page().reads < 200, "{}", world.page().reads);
}

#[tokio::test]
async fn a_profile_whose_known_posts_are_gone_still_closes() {
    let known = tiles("Known", 40);
    let world = World::new(Page::new(tiles("New", 15), 12), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(work.shortcodes.len(), 15);
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}
/// Posts arrive, disappear, are pinned or cannot be read. Some scans are given up.
#[tokio::test]
async fn random_histories_miss_no_post() {
    let mut stopped = 0;
    for seed in 1..=24_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let per_load = [12, 24, 48][random.below(3)];
        let known = tiles("Old", 120 + random.below(150));
        let mut feed = known.clone();
        let mut server = Server::knowing(&known);
        for at in 0..random.below(4) {
            let at = at * 7 + random.below(7);
            feed[at].member = false;
            server.skipped.insert(feed[at].code.clone());
        }
        let world = World::new(Page::new(Vec::new(), per_load), server);
        for run in 0..5 {
            for new in 0..random.below(40) {
                feed.insert(0, tile(format!("Run{run}New{new}")));
            }
            for _ in 0..random.below(4) {
                feed.remove(random.below(feed.len()));
            }
            let mut shown = feed.clone();
            for at in 0..random.below(4) {
                let mut post = shown.remove(at + random.below(shown.len() - at));
                post.pin = "pinned";
                shown.insert(at, post);
            }
            let mut page = Page::new(shown.clone(), per_load);
            page.keep = [None, Some(0.0), Some(900.0)][random.below(3)];
            *world.page() = page;
            let work = world.scan().await.unwrap();
            assert!(work.coverage_closed, "seed {seed}");
            stopped += usize::from(!work.reached_end);
            if random.below(4) == 0 {
                // The job ended before its coverage counted.
                continue;
            }
            let mut server = world.server();
            let seen: Vec<_> = server.seen.keys().cloned().collect();
            server.covered.extend(seen);
            for post in &shown {
                assert!(
                    server.covered.contains(&post.code),
                    "seed {seed}, run {run}: {} was missed",
                    post.code
                );
            }
        }
    }
    assert!(stopped > 100, "{stopped} of 120 stopped before the end");
}
