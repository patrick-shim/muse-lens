//! A page, a server and an owner that the tests read the list of.
use super::*;

pub(super) const HEADER: f64 = 400.0;
pub(super) const TILE: f64 = 300.0;
pub(super) const VIEWPORT: f64 = 800.0;

#[derive(Clone)]
pub(super) struct Tile {
    pub(super) code: String,
    pub(super) pin: &'static str,
    pub(super) member: bool,
}
pub(super) fn tile(code: impl Into<String>) -> Tile {
    Tile {
        code: code.into(),
        pin: "unpinned",
        member: true,
    }
}
pub(super) fn tiles(prefix: &str, count: usize) -> Vec<Tile> {
    (0..count).map(|n| tile(format!("{prefix}{n}"))).collect()
}
pub(super) fn codes(tiles: &[Tile]) -> HashSet<String> {
    tiles.iter().map(|tile| tile.code.clone()).collect()
}

/// The page stops loading at this many posts, as after a failed request.
#[derive(Clone, Copy)]
pub(super) enum Stall {
    Never,
    UntilMovedUp(usize),
    UntilReloaded(usize),
    Always(usize),
}
type Change = Box<dyn FnMut(&mut Page) + Send>;
/// Three posts in a row. More load when the end of the page comes near.
pub(super) struct Page {
    pub(super) tiles: Vec<Tile>,
    pub(super) per_load: usize,
    pub(super) loaded: usize,
    pub(super) y: f64,
    /// How far around the window the page keeps posts. None keeps all of them.
    pub(super) keep: Option<f64>,
    /// How much of a usual window one is high in which a scroll goes less far.
    pub(super) window: f64,
    /// While the next posts are on their way a low sign stands below the list, for one more look.
    pub(super) sign: Option<bool>,
    /// The number of posts that the profile names.
    pub(super) names: Option<usize>,
    pub(super) stall: Stall,
    pub(super) reads: usize,
    pub(super) moves: usize,
    pub(super) loads: usize,
    pub(super) before_read: Change,
    /// This read does not recognize the grid as a whole.
    pub(super) unclear_read: Option<usize>,
    /// The app counts requests of the page that failed. A stalled page adds to them during
    /// this many ways down.
    pub(super) failing: Option<(Arc<FakeHost>, usize)>,
}
impl Page {
    pub(super) fn new(tiles: Vec<Tile>, per_load: usize) -> Self {
        Self {
            loaded: per_load.min(tiles.len()),
            names: Some(tiles.len()),
            stall: Stall::Never,
            tiles,
            per_load,
            y: 0.0,
            keep: None,
            window: 1.0,
            sign: None,
            reads: 0,
            moves: 0,
            loads: 0,
            before_read: Box::new(|_| {}),
            unclear_read: None,
            failing: None,
        }
    }
    pub(super) fn height(&self) -> f64 {
        let sign = if self.sign == Some(true) { 88.0 } else { 0.0 };
        (HEADER + self.loaded.div_ceil(3) as f64 * TILE + sign).max(VIEWPORT)
    }
    pub(super) fn move_to(&mut self, y: f64) {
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
        if self.sign == Some(false) && self.loaded < self.tiles.len() {
            self.sign = Some(true);
            return;
        }
        self.sign = self.sign.map(|_| false);
        if !stalled {
            self.loaded = (self.loaded + self.per_load).min(self.tiles.len());
        } else if let Some((host, walks)) = &self.failing
            && self.loads < *walks
        {
            *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
        }
    }
    pub(super) fn read(&mut self) -> Value {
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
    pub(super) fn answer(&mut self, request: &Value) -> Option<Reply> {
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
        } else if script == *scripts::STATUS {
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
            self.move_to(self.y + VIEWPORT * 0.85 * self.window);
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
pub(super) struct Server {
    pub(super) covered: HashSet<String>,
    pub(super) skipped: HashSet<String>,
    pub(super) refuse_stops: bool,
    pub(super) refuse_events: bool,
    /// Position, pin and verified membership of the running scan.
    pub(super) seen: BTreeMap<String, (i64, String, bool)>,
    pub(super) pass: i64,
    pub(super) sequence: i64,
    pub(super) incomplete: bool,
    pub(super) modes: HashSet<String>,
    pub(super) refusals: usize,
    pub(super) events: Vec<Value>,
    pub(super) closed: bool,
    pub(super) reached_end: bool,
    pub(super) heartbeats: usize,
    /// How often its work was asked for.
    pub(super) asked: usize,
    /// Posts that earlier visits left. The first batch of a list takes them over.
    pub(super) waiting: Vec<String>,
}
impl Server {
    pub(super) fn knowing(tiles: &[Tile]) -> Self {
        Self {
            covered: codes(tiles),
            ..Self::default()
        }
    }
    pub(super) fn begin(&mut self) {
        *self = Self {
            covered: std::mem::take(&mut self.covered),
            skipped: std::mem::take(&mut self.skipped),
            refuse_stops: self.refuse_stops,
            refuse_events: self.refuse_events,
            waiting: std::mem::take(&mut self.waiting),
            ..Self::default()
        };
    }
    pub(super) fn open(&self) -> usize {
        let open = |(code, post): &(&String, &(i64, String, bool))| {
            !post.2 && !self.skipped.contains(*code)
        };
        self.seen.iter().filter(open).count()
    }
    pub(super) fn may_stop(&self) -> bool {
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
    pub(super) fn discover(&mut self, body: &Value) -> HttpReply {
        let scan = &body["scan"];
        let pass = scan["pass_number"].as_i64().unwrap();
        if pass != self.pass {
            self.pass = pass;
            self.sequence = 0;
            self.reached_end = false;
        }
        assert_eq!(scan["batch_sequence"], self.sequence + 1);
        assert!(!self.closed);
        for (at, code) in (1_000..).zip(std::mem::take(&mut self.waiting)) {
            self.seen.insert(code, (at, "unpinned".into(), true));
        }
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
        // Servers in use take an empty batch only as an end.
        assert!(!posts.is_empty() || end || scan["final_batch"] == true);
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
    pub(super) fn worklist(&mut self, job: &ClaimResponse, after: i64) -> HttpReply {
        self.asked += usize::from(after == 0);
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
                "scope_total":self.seen.len(),"history_terminal_count":history,"ownership_skipped_count":0,"acquisition_skipped_count":0,
                "coverage_closed":self.closed,"unresolved_count":self.open(),
                "acquisition_skipped_count":skipped.count(),"next_after_post_id":next,"posts":posts}),
        )
    }
}

pub(super) struct World {
    pub(super) page: Arc<Mutex<Page>>,
    pub(super) server: Arc<Mutex<Server>>,
    /// What the claim says: a scan for new posts is enough.
    pub(super) ready: bool,
    /// Posts of the profile whose list was never read to its end.
    pub(super) known: Option<Vec<String>>,
    /// The owner asked for a full pass.
    pub(super) rescan: bool,
    /// The owner went on when the list showed none of the posts of before.
    pub(super) same_person: bool,
    /// The app wants to be replaced once so many posts were seen.
    pub(super) update_at: Option<usize>,
    /// The posts that came first, before more of the list, and what happened to the page meanwhile.
    pub(super) first: Mutex<Vec<String>>,
    pub(super) meanwhile: fn(&mut Page),
    /// An earlier run, of this app or an older one, did not come to the end of the list.
    pub(super) resumed: bool,
    /// How many posts were known each time that the list was left for them.
    pub(super) left: Mutex<Vec<usize>>,
    /// The limits of the server, and what happens in a wait of more than ten minutes.
    pub(super) limits: Option<Limits>,
    /// A visit, and how many posts earlier ones had found. It may end before its list does.
    pub(super) listed: Option<i64>,
}
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Seconds after which the server takes the job back without a heartbeat.
    pub(super) lease: i64,
    pub(super) meanwhile: Meanwhile,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Meanwhile {
    Nothing,
    Stopped,
    Offline,
    Asleep(u64),
}
impl World {
    pub(super) fn new(page: Page, server: Server) -> Self {
        Self {
            page: Arc::new(Mutex::new(page)),
            server: Arc::new(Mutex::new(server)),
            ready: true,
            known: None,
            rescan: false,
            same_person: true,
            update_at: None,
            first: Mutex::default(),
            meanwhile: |_| {},
            resumed: false,
            left: Mutex::default(),
            limits: None,
            listed: None,
        }
    }
    pub(super) fn page(&self) -> MutexGuard<'_, Page> {
        self.page.lock().unwrap()
    }
    pub(super) fn server(&self) -> MutexGuard<'_, Server> {
        self.server.lock().unwrap()
    }
    /// What the server says of the profile with the job.
    fn claimed(&self) -> ClaimResponse {
        let mut job = claim(Uuid::new_v4());
        let mut head = serde_json::to_value(&job.head_sync).unwrap();
        head["bootstrap_status"] = json!(if self.ready { "ready" } else { "partial" });
        job.head_sync = serde_json::from_value(head).unwrap();
        job.covered_posts = Some(self.server().covered.iter().cloned().collect());
        job.known_posts = self.known.clone();
        if self.listed.is_some() {
            job.left_list_contract = Some(1);
            job.listed_posts = self.listed;
            // Only a list that was read to its end covers any.
            job.covered_posts = Some(Vec::new());
        }
        job
    }
    pub(super) async fn scan(&self) -> Result<discovery::Discovery> {
        if self.resumed {
            let mut server = self.server();
            assert!(!server.closed && !server.reached_end);
            (server.pass, server.sequence) = (0, 0);
        } else {
            self.server().begin();
        }
        self.first.lock().unwrap().clear();
        let mut job = self.claimed();
        if self.resumed {
            job.open_list_contract = Some(1);
            job.resume_discovery = serde_json::from_value(
                json!({"mode":"bootstrap","reached_end":false,"state":"refresh","passes":[]}),
            )
            .unwrap();
        }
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
        if self.same_person {
            journal.asks_whose(&job).unwrap();
            journal.answer_whose(job.campaign_id, PROFILE).unwrap();
        }
        let limits = self.limits;
        let lease_end = move || {
            let lease = chrono::Duration::seconds(limits.unwrap().lease);
            (crate::waiting::wake::now() + lease)
                .to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
        };
        if limits.is_some() {
            job.lease_expires_at = serde_json::from_value(json!(lease_end())).unwrap();
        }
        let offline = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gone = offline.clone();
        // The server takes back a job without heartbeats.
        let mut held_until = crate::waiting::wake::now()
            + chrono::Duration::seconds(limits.map_or(1_000_000, |limits| limits.lease));
        let (server, asked) = (self.server.clone(), job.clone());
        let reply = move |request: &test_http::Observation| {
            let mut server = server.lock().unwrap();
            if gone.load(std::sync::atomic::Ordering::SeqCst) {
                return HttpReply::Disconnect;
            }
            if crate::waiting::wake::now() >= held_until {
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
                held_until = crate::waiting::wake::now() + chrono::Duration::seconds(limits.lease);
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
        let fixture = crate::pace::permits::tests::Fixture::new();
        if let Some((host, _)) = &mut self.page().failing {
            *host = fixture.host.clone();
            host.facts.lock().unwrap().failed = Some(0);
        }
        let page = self.page.clone();
        let driver = Driver::new(move |request| page.lock().unwrap().answer(request));
        let mut configured = settings();
        configured.action_pacing = crate::pace::pacing::ActionPacing::asking(
            crate::pace::permits::tests::generous_in(&fixture),
        );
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
                        crate::waiting::wake::testing::sleep(Duration::from_secs(seconds));
                    }
                }
            });
            configured.action_pacing = crate::pace::pacing::ActionPacing::shared(pace, false);
            crate::pace::permits::tests::unpaced();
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
        let goes_on = async |seen: usize, _: Option<u64>| {
            if self.update_at.is_some_and(|at| seen >= at) {
                return Err(Error::new(Kind::AppUpdate));
            }
            Ok(())
        };
        let (mut begun, mut left) = (None, Vec::new());
        let result = loop {
            let list = discovery::discover(
                &mut browser,
                &peer.client,
                &job,
                &journal,
                &lease,
                (begun.take(), false),
                &goes_on,
            );
            match list.await {
                Ok((work, Some(more))) => {
                    assert!(!work.reached_end && !work.coverage_closed && work.passes.is_empty());
                    assert!(!self.server().closed && !self.server().reached_end);
                    let mut first = self.first.lock().unwrap();
                    if first.is_empty() {
                        first.clone_from(&work.shortcodes);
                        (self.meanwhile)(&mut self.page());
                    }
                    left.push(work.shortcodes.len());
                    begun = Some(more);
                }
                list => break list.map(|(work, _)| work),
            }
        };
        *self.left.lock().unwrap() = left;
        browser.close().await.unwrap();
        if let Some(limits) = limits {
            assert_eq!(
                lease.unanswered().await,
                limits.meanwhile == Meanwhile::Offline
            );
        }
        lease.stop().await.unwrap();
        peer.finish().await;
        if self.limits.is_some() && self.listed.is_none() {
            let rested = fixture.host.rested.lock().unwrap().clone();
            assert!(rested.iter().any(|seconds| *seconds > 600), "{rested:?}");
        }
        result
    }
}
