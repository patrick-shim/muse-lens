//! Posts that the server verified as those of the profile, and that open as those of somebody else.
use super::{
    remedies::{nothing_left, online},
    *,
};
use crate::{
    campaign::sleep_tests::{PHOTO, hurried, person},
    instagram::browser::scripts,
    test_http::Observation,
};
use muselens_core::photos::media::{AssetReceiptSnapshot, ByteIdentity, ReceiptState};
use std::sync::{Mutex, MutexGuard};

const PROFILE: &str = "fixture_profile";
const UPLOAD: Uuid = Uuid::from_u128(5);

/// How far a run of before came with the list.
pub(super) fn listed(state: &str) -> muselens_core::contracts::jobs::ResumeDiscovery {
    serde_json::from_value(json!({"mode":"bootstrap","state":state,"reached_end":true,
        "passes":if state == "finalize" {
            json!([{"pass_number":1,"next_batch_sequence":3,"reload_id":null}])
        } else { json!([]) }}))
    .unwrap()
}

/// What a server knows of one profile: posts of which each has one photo. A post whose name begins
/// with `Left` is one that the job leaves to the next one, because it has its share, and one with
/// `Skipped` was skipped by it.
pub(super) struct Server {
    pub(super) job: ClaimResponse,
    /// The page of the profile shows its posts. Else the list was closed by a run of before.
    reads_list: bool,
    /// The list of this job came to its end.
    pub(super) closed: bool,
    /// This is answered in a way that no app can read, and without any effect.
    garbled: Option<&'static str>,
    /// The end of the job is refused: a post is not finished.
    pub(super) refuses_end: bool,
    /// A post that fails has failed too often with that: the server skips it, and only the list says so.
    pub(super) gives_up: bool,
    skipped: Vec<String>,
    /// So often the app asked for the end of the job.
    pub(super) ends_asked: u32,
    /// In the order in which the app opens them, from the oldest on.
    codes: Vec<&'static str>,
    pub(super) sealed: Vec<String>,
    /// Those that the app said to be of somebody else.
    thrown_away: Vec<String>,
    /// A server of before takes no such word about a post with photos.
    refuses: bool,
    /// The post of which a photo is on its way.
    current: String,
    identity: Option<ByteIdentity>,
    pub(super) state: &'static str,
    asks: Vec<(String, String)>,
    pub(super) reasons: Vec<Value>,
}
impl Server {
    fn answer(&mut self, asked: &Observation) -> Reply {
        let what = asked.path.rsplit('/').next().unwrap();
        let of = asked.path.split_once("/posts/");
        if let Some((_, rest)) = of {
            rest.split('/')
                .next()
                .unwrap()
                .clone_into(&mut self.current);
        }
        let body = &asked.body;
        let post = 1 + self
            .codes
            .iter()
            .position(|code| *code == self.current)
            .unwrap_or(0);
        if of.is_some() || matches!(what, "preflight" | "analysis" | "init" | "content") {
            let current = self.current.clone();
            self.asks.push((what.to_owned(), current));
        }
        if self.garbled == Some(what) {
            return Reply::Raw(200, "application/json", b"no answer");
        }
        self.ends_asked += u32::from(what == "complete");
        if what == "complete" && self.refuses_end {
            let unfinished = muselens_core::base::refusals::Refusal::PostsUnfinished;
            return Reply::Refused(409, unfinished);
        }
        let answer = match what {
            "heartbeat" => {
                json!({"cancel_requested":false,"lease_expires_at":self.job.lease_expires_at})
            }
            "claim" => {
                self.state = "running";
                if self.closed && self.job.resume_discovery.is_some() {
                    self.job.resume_discovery = Some(listed("closed"));
                }
                json!(self.job)
            }
            "status" => {
                let mut status = queued_status(&self.job);
                status["state"] = json!(self.state);
                status["terminal"] = json!(matches!(self.state, "failed" | "succeeded"));
                status["browser_sealed"] = json!(self.state == "succeeded");
                status
            }
            "discoveries" => {
                self.asks.push((what.to_owned(), String::new()));
                let posts = body["posts"].as_array().unwrap();
                let last = body["scan"]["final_batch"] == true;
                self.closed |= last;
                json!({"scan_state":if last { "closed" } else { "accepting" },
                    "accepted":posts.iter().map(|post| json!({"shortcode":post["shortcode"],
                        "post_id":1 + self.codes.iter().position(|code| post["shortcode"] == *code)
                            .unwrap(),
                        "disposition":"new","frontier_member":false})).collect::<Vec<_>>()})
            }
            // What the list adds is only known when it was read.
            "worklist" => {
                let shown =
                    if self.closed || !self.reads_list || self.job.resume_discovery.is_none() {
                        &self.codes[..]
                    } else {
                        &self.codes[..1]
                    };
                let posts = shown.iter().enumerate().map(|(at, code)| {
                    let mut post = json!({"post_id":at + 1,"shortcode":code,
                        "canonical_url":format!("https://www.instagram.com/p/{code}/"),
                        "discovery_position":shown.len() - at,"membership_state":"verified"});
                    if self.sealed.iter().any(|sealed| sealed == code) {
                        post["finished"] = json!(true);
                    }
                    if self.thrown_away.iter().any(|other| other == code) {
                        post["ownership_skipped"] = json!(true);
                    }
                    if self.skipped.iter().any(|skipped| skipped == code) {
                        post["acquisition_skipped"] = json!(true);
                        post["skip_stage"] = json!("navigation");
                        post["skip_reason"] = json!("navigation_failed");
                    }
                    post
                });
                json!({"job_id":self.job.job_id,"run_id":self.job.run_id,
                    "fence_generation":self.job.fence_generation,"scope_total":shown.len(),
                    "history_terminal_count":0,"ownership_skipped_count":self.thrown_away.len(),
                    "acquisition_skipped_count":self.skipped.len(),
                    "coverage_closed":self.closed,"unresolved_count":0,
                    "next_after_post_id":null,"posts":posts.collect::<Vec<_>>()})
            }
            "resume" if self.current.starts_with("Left") => {
                json!({"shortcode":self.current,"post_id":post,"carousel_complete":false,
                    "date_action":"deferred_limit","expected_assets":null,
                    "terminal_for_job":true,"slides":[]})
            }
            "resume" if self.current.starts_with("Skipped") => {
                self.skipped.push(self.current.clone());
                json!({"shortcode":self.current,"post_id":post,"carousel_complete":false,
                    "date_action":"process","expected_assets":null,"terminal_for_job":true,
                    "slides":[],"acquisition_skipped":true,"skip_stage":"navigation",
                    "skip_reason":"navigation_failed"})
            }
            "resume" => {
                let sealed = self.sealed.contains(&self.current);
                let slides = json!([{"slide_index":1,"kind":"photo","state":"retained",
                    "stable_key":format!("instagram:{}:0001", self.current)}]);
                json!({"shortcode":self.current,"post_id":post,"carousel_complete":sealed,
                    "date_action":"process","expected_assets":sealed.then_some(1),
                    "terminal_for_job":sealed,"slides":if sealed { slides } else { json!([]) }})
            }
            "inspect" => json!({"date_action":"process","post_id":post,"shortcode":self.current,
                "terminal_for_job":false}),
            "preflight" => {
                self.identity = serde_json::from_value(body["byte_identity"].clone()).unwrap();
                let of_this = |name| self.current.starts_with(name);
                self.receipt(if of_this("Aside") {
                    ReceiptState::Quarantined
                } else if of_this("GivenUp") {
                    ReceiptState::DeferredError
                } else {
                    ReceiptState::AwaitingAnalysis
                })
            }
            "analysis" => {
                let mut receipt = self.receipt(ReceiptState::AwaitingUpload);
                receipt["report_id"] = body["report"]["report_id"].clone();
                receipt
            }
            "init" => {
                let mut descriptor = body.clone();
                let fields = descriptor.as_object_mut().unwrap();
                fields.retain(|name, _| {
                    !matches!(
                        name.as_str(),
                        "fence_generation" | "lease_token" | "run_id" | "receipt_id" | "report_id"
                    )
                });
                let descriptor: muselens_core::photos::media::AssetDescriptor =
                    serde_json::from_value(descriptor).unwrap();
                json!({"asset_id":7,"disposition":"upload_required","max_bytes":52_428_800,
                    "descriptor_sha256":muselens_core::base::canonical::sha256(&descriptor).unwrap(),
                    "upload_id":UPLOAD,"upload_url":format!("/api/v1/uploads/{UPLOAD}/content")})
            }
            "content" => {
                let identity = self.identity.as_ref().unwrap();
                json!({"upload_id":UPLOAD,"byte_size":identity.byte_size,"duplicate":false,
                    "sha256":identity.sha256,"sha512":identity.sha512,"blake3":identity.blake3,
                    "state":"staged"})
            }
            "seal" => {
                self.sealed.push(self.current.clone());
                json!({"post_id":post,"shortcode":self.current,"expected_assets":1})
            }
            "defer" if body["stage"] == "ownership" => {
                assert_eq!(body["reason"], "ownership_unverified");
                if self.refuses {
                    return Reply::Json(
                        409,
                        json!({"code":"conflict","message":"Fixture refusal."}),
                    );
                }
                self.thrown_away.push(self.current.clone());
                json!({"post_id":post,"shortcode":self.current,"state":"ownership_skipped"})
            }
            "skip" => {
                self.skipped.push(self.current.clone());
                json!({"post_id":post,"shortcode":self.current,"state":"acquisition_skipped",
                    "stage":body["stage"],"reason":body["reason"]})
            }
            "defer" => {
                if self.gives_up {
                    self.skipped.push(self.current.clone());
                }
                json!({"post_id":post,"shortcode":self.current,"state":"deferred_error"})
            }
            "fail" => {
                self.state = "failed";
                json!({"status":"failed"})
            }
            "complete" => {
                self.state = "succeeded";
                json!({"status":"processing"})
            }
            "release" => {
                self.state = "queued";
                self.reasons.push(body["reason"].clone());
                json!({"status":"queued"})
            }
            other => panic!("unexpected request: {other}"),
        };
        Reply::Json(200, answer)
    }
    fn receipt(&self, state: ReceiptState) -> Value {
        json!(AssetReceiptSnapshot {
            contract_version: 1,
            receipt_id: Uuid::from_u128(3).to_string(),
            job_id: self.job.job_id.to_string(),
            asset_id: 7,
            state,
            action: state.action(),
            byte_identity: self.identity.clone().unwrap(),
            report_id: None,
            upload_id: None,
            verified_file_version_id: None,
            verification_origin: None,
            replayed: false,
        })
    }
    /// What was asked about one post, or about its photo.
    pub(super) fn asked_of(&self, code: &str) -> Vec<&str> {
        let of = self.asks.iter().filter(|(_, post)| post == code);
        of.map(|(what, _)| what.as_str()).collect()
    }
}

/// The jobs are given out in their order, and only a run of all has more than one.
fn answer(servers: &[Mutex<Server>], asked: &Observation) -> Reply {
    if asked.path.contains("/agents/") {
        return online();
    }
    let claims = asked.path.ends_with("/claim");
    let mut servers = servers.iter().map(|server| server.lock().unwrap());
    let server = servers.find(|server| {
        if claims {
            server.state == "queued"
        } else if asked.path.contains("/jobs/") {
            asked.path.contains(&server.job.job_id.to_string())
        } else {
            server.state == "running"
        }
    });
    match server {
        Some(mut server) => server.answer(asked),
        None if claims => nothing_left(),
        None => panic!("nobody works on {}", asked.path),
    }
}

/// Instagram. The posts of somebody else have a name that begins with `Other`, or with `Co` when the
/// profile is named beside them. With `Unread` only the photo names somebody else. The photo of a
/// post that begins with `Broken` is answered with 503. One that begins with `Foreign` is shown in
/// another language, and `Unclear` asks to try again later until the page is a new one. A profile that
/// shows its list shows its posts as its own, whoever has the name now.
fn page(request: &Value, path: &mut String, lists: &[(String, Vec<&str>)]) -> String {
    let args = &request["args"];
    let code = path.trim_start_matches("/p/").trim_end_matches('/');
    let script = args["script"].as_str().unwrap_or_default();
    let is = |of: Result<String>| of.is_ok_and(|of| of == script);
    let of_post = |name: &str| {
        is(scripts::worklist_media(name, code))
            || is(scripts::media(name, code))
            || is(scripts::publication(name, code, false))
            || is(scripts::ownership_check(name, code))
    };
    let (profile, posts) = lists
        .iter()
        .find(|(name, _)| of_post(name) || path.trim_matches('/') == name.as_str())
        .unwrap_or(&lists[0]);
    let of_others = [
        ("Other", "other_author"),
        ("Co", "co_author"),
        ("Unread", "unavailable"),
    ];
    let other = of_others.iter().find(|(name, _)| code.starts_with(name));
    let owner = other.map_or(profile.as_str(), |_| "sample.other");
    match request["op"].as_str().unwrap() {
        "begin" => "ready".into(),
        "close" => "closed".into(),
        "replace" => "replaced".into(),
        "navigate" | "reload" => {
            crate::pace::permits::tests::spend();
            let url = args["url"].as_str().unwrap();
            *path = url.trim_start_matches("https://www.instagram.com").into();
            if request["op"] == "reload" {
                "reload_scheduled".into()
            } else {
                "started".into()
            }
        }
        "analyze_image" => person(args, false),
        "pace_facts" => json!({"v":1,"session":Uuid::from_u128(1),"login":null,"requests":1,
            "by_hand":0,"slow_down":null})
        .to_string(),
        "evaluate" if script == *scripts::STATUS => {
            let (state, reason) = if code.starts_with("Foreign") {
                ("language", "page_language")
            } else if code.starts_with("Unclear") && request["generation"] == 1 {
                ("rate_limited", "rate_limit_unclear")
            } else {
                ("ok", "")
            };
            json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
                "state":state,"reason":reason,"asksAlone":false,"hasMain":true,"hasArticle":true,
                "visibility":"hidden","bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,
                "scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1_000_000})
            .to_string()
        }
        "evaluate"
            if is(scripts::worklist_media(profile, code)) || is(scripts::media(profile, code)) =>
        {
            json!({"kind":"photo","owners":[owner],"next":false,"nextCount":0,
            "signature":json!({"v":2,"kind":"photo","strong":["/fixture-1"],"fallback":[]})
                .to_string(),
            "url":if code.starts_with("Broken") {
                "https://fixture.cdninstagram.com/broken"
            } else {
                "https://fixture.cdninstagram.com/photo"
            }})
            .to_string()
        }
        "evaluate" if is(scripts::grid(profile)) => {
            let urls = posts.iter().rev();
            let urls: Vec<_> = urls
                .map(|code| format!("https://www.instagram.com/p/{code}/"))
                .collect();
            json!({"kind":"grid","links":urls,"observations":urls.iter().enumerate()
                    .map(|(at, url)| json!({"url":url,"owner":profile,"position":at + 1,
                        "ownership":"exact_profile_grid","pin_state":"unpinned"}))
                    .collect::<Vec<_>>(),
                "unresolvedMembers":[],"coverageIncomplete":false,
                "postObservationCount":urls.len(),"profilePostCount":urls.len(),"height":800,
                "scrollY":0,"viewport":800,"maxScroll":0,"bottom":true})
            .to_string()
        }
        "evaluate" if is(scripts::scroll(profile)) => {
            crate::pace::permits::tests::spend();
            "bottom".into()
        }
        "evaluate" if is(scripts::publication(profile, code, false)) => {
            json!({"kind":"publication","owners":[owner],"candidates":[
                {"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})
            .to_string()
        }
        "evaluate" if is(scripts::ownership_check(profile, code)) => other.unwrap().1.into(),
        "evaluate" if script == "navigator.userAgent" => "fixture-agent".into(),
        "evaluate" if script.contains("responseStatus") => "200".into(),
        other => panic!("unexpected {other}: {}", &script[..script.len().min(300)]),
    }
}

pub(super) struct World {
    root: tempfile::TempDir,
    journal: Arc<Journal>,
    servers: Arc<Vec<Mutex<Server>>>,
    /// The posts that are done, as the app is told of them.
    done: Arc<Mutex<Vec<u64>>>,
    /// The last that the app heard of the posts of a profile.
    pub(super) last: Arc<Mutex<Value>>,
    /// What the run counted, as the app hears it at the end.
    pub(super) summary: Mutex<BTreeMap<String, u64>>,
}
impl World {
    /// The list was read and verified by a run of before.
    pub(super) fn new(codes: &[&'static str]) -> Self {
        Self::with(Some(PROFILE), &[(PROFILE, false, codes)])
    }
    fn of_all(profiles: &[(&str, bool, &[&'static str])]) -> Self {
        Self::with(None, profiles)
    }
    fn with(only: Option<&str>, profiles: &[(&str, bool, &[&'static str])]) -> Self {
        let root = private_fixture();
        let path = root.path().canonicalize().unwrap();
        bootstrap::private_directory(&path.join("staging"), true).unwrap();
        let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
        let campaign = Uuid::new_v4();
        let manifest = &runtime().readiness.model_manifest;
        journal
            .begin(campaign, only.map(str::to_owned), manifest)
            .unwrap();
        let server = |&(name, reads_list, codes): &(&str, bool, &[&'static str])| {
            let mut job = job(campaign);
            hurried(&mut job);
            job.profile.username = name.into();
            if reads_list {
                // Enough to see that none of them is there any more.
                job.covered_posts = Some(["BeforeA", "BeforeB", "BeforeC"].map(Into::into).into());
            } else {
                job.resume_discovery = Some(listed("closed"));
            }
            Mutex::new(Server {
                job,
                reads_list,
                closed: !reads_list,
                garbled: None,
                refuses_end: false,
                gives_up: false,
                skipped: Vec::new(),
                ends_asked: 0,
                codes: codes.to_vec(),
                sealed: Vec::new(),
                thrown_away: Vec::new(),
                refuses: false,
                current: String::new(),
                identity: None,
                state: "queued",
                asks: Vec::new(),
                reasons: Vec::new(),
            })
        };
        let servers = profiles.iter().map(server).collect();
        Self {
            root,
            journal,
            servers: Arc::new(servers),
            done: Arc::default(),
            last: Arc::default(),
            summary: Mutex::default(),
        }
    }
    pub(super) fn server(&self, at: usize) -> MutexGuard<'_, Server> {
        self.servers[at].lock().unwrap()
    }
    /// The owner pressed the button to go on when they were asked about this profile.
    fn same_person(&self, profile: &str) {
        let campaign = self.journal.state().unwrap().campaign.unwrap();
        self.journal
            .answer_whose(campaign.campaign_id, profile)
            .unwrap();
    }
    /// One run, and how many photos it downloaded.
    pub(super) async fn runs(&self) -> (Result<()>, usize) {
        let shared = self.servers.clone();
        let peer = Peer::answering(Uuid::new_v4(), move |asked| answer(&shared, asked)).await;
        let list = |server: &Mutex<Server>| {
            let server = server.lock().unwrap();
            let shown = server.codes.iter().filter(|_| server.reads_list);
            let name = server.job.profile.username.clone();
            (name, shown.copied().collect::<Vec<_>>())
        };
        let lists: Vec<_> = self.servers.iter().map(list).collect();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        media::Downloader::answered_by(listener.local_addr().unwrap());
        let downloads = Arc::new(Mutex::new(0));
        let served = downloads.clone();
        let photos = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                *served.lock().unwrap() += 1;
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                let broken = line.contains("/broken");
                while line != "\r\n" {
                    line.clear();
                    reader.read_line(&mut line).await.unwrap();
                }
                if broken {
                    let none =
                        "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    reader.get_mut().write_all(none.as_bytes()).await.unwrap();
                    continue;
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    PHOTO.len()
                );
                let answer = [head.as_bytes(), PHOTO].concat();
                reader.get_mut().write_all(&answer).await.unwrap();
            }
        });
        let (engine, host) = std::os::unix::net::UnixStream::pair().unwrap();
        host.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let (told, last) = (self.done.clone(), self.last.clone());
        let app = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(host).unwrap());
            let (mut line, mut path) = (String::new(), "/".to_owned());
            while reader.read_line(&mut line).await.unwrap() > 0 {
                let frame: Value = serde_json::from_str(&line).unwrap();
                line.clear();
                if frame["type"] == "progress" {
                    last.lock().unwrap().clone_from(&frame["snapshot"]);
                    let done = frame["snapshot"]["posts_processed"].as_u64().unwrap();
                    let mut told = told.lock().unwrap();
                    if told.last() != Some(&done) {
                        told.push(done);
                    }
                }
                if frame["type"] == "request" {
                    let reply = json!({"v":1,"type":"response","id":frame["id"],"ok":true,
                        "generation":frame["generation"],"result":page(&frame, &mut path, &lists)});
                    let reply = format!("{reply}\n");
                    reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
                }
            }
        });
        let pace = crate::pace::permits::tests::Fixture::new();
        let staging = self.root.path().canonicalize().unwrap().join("staging");
        let mut runner = Runner {
            pipe: NativePipe::from_descriptors(engine.into(), output).unwrap(),
            pace: pace.hurried(),
            ..checkpointed_runner(peer.client.clone(), self.journal.clone())
        };
        let done = runner.campaign(None, None, &staging, None, false).await;
        self.summary.lock().unwrap().clone_from(&runner.summary);
        drop(runner);
        app.await.unwrap();
        photos.abort();
        peer.finish().await;
        // Nothing of any photo stays on this computer.
        assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
        assert!(self.journal.state().unwrap().records.is_empty());
        let downloads = *downloads.lock().unwrap();
        (done, downloads)
    }
}
const TAKEN: [&str; 8] = [
    "resume",
    "inspect",
    "resume",
    "preflight",
    "analysis",
    "init",
    "content",
    "seal",
];

#[tokio::test]
async fn a_post_of_somebody_else_is_thrown_away_and_the_rest_is_taken() {
    for other in ["OtherPost", "CoPost"] {
        let world = World::new(&[other, "FirstPost", "SecondPost"]);
        let (done, downloads) = world.runs().await;
        // Nothing is left for later, and the owner is asked nothing.
        done.unwrap();
        assert_eq!(downloads, 2);
        let server = world.server(0);
        assert_eq!(server.sealed, ["FirstPost", "SecondPost"]);
        for own in ["FirstPost", "SecondPost"] {
            assert_eq!(server.asked_of(own), TAKEN);
        }
        // Not even its date was told.
        assert_eq!(server.asked_of(other), ["resume", "defer"]);
        assert_eq!(server.thrown_away, [other]);
        assert!(server.reasons.is_empty());
    }
}

#[tokio::test]
async fn a_post_whose_author_was_not_read_waits_and_is_opened_again() {
    let world = World::new(&["UnreadPost", "FirstPost"]);
    for _ in 0..2 {
        let (done, _) = world.runs().await;
        let error = done.unwrap_err();
        assert_eq!(error.kind, Kind::IncompleteWork, "{error}");
        let mut server = world.server(0);
        assert_eq!(server.sealed, ["FirstPost"]);
        assert!(server.thrown_away.is_empty());
        assert_eq!(server.asked_of("UnreadPost"), ["resume", "defer"]);
        assert_eq!(server.reasons, ["deferred_acquisition_errors"]);
        server.asks.clear();
        server.reasons.clear();
    }
}

/// Such a server wants no photo of the post left behind. The post waits, as it did before.
#[tokio::test]
async fn a_server_that_does_not_throw_a_post_away_has_it_left_for_later() {
    let world = World::new(&["FirstPost", "OtherPost"]);
    world.server(0).refuses = true;
    let (done, _) = world.runs().await;
    let error = done.unwrap_err();
    assert_eq!(error.kind, Kind::IncompleteWork, "{error}");
    let server = world.server(0);
    assert_eq!(server.sealed, ["FirstPost"]);
    assert_eq!(server.asked_of("OtherPost"), ["resume", "defer", "defer"]);
}

/// The profile is named beside each author, so it still has its name.
#[tokio::test]
async fn posts_that_name_the_profile_beside_another_author_ask_the_owner_nothing() {
    let others = ["CoOne", "CoTwo", "CoThree"];
    let world = World::new(&others);
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 0);
    assert_eq!(world.server(0).thrown_away, others);
}

/// A run of before read the list, and since then the profile may have taken another name. Nothing
/// that this run sees speaks against it, so its posts are not given up.
#[tokio::test]
async fn posts_that_may_be_of_a_profile_with_a_new_name_are_left_for_later() {
    let others = ["OtherOne", "OtherTwo"];
    let world = World::new(&others);
    let (done, _) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::IncompleteWork);
    assert!(world.server(0).thrown_away.is_empty());
    for other in others {
        assert_eq!(world.server(0).asked_of(other), ["resume", "defer"]);
    }
    // One post that names the profile is enough.
    let world = World::new(&["OtherOne", "CoPost", "OtherTwo", "OtherThree", "OtherFour"]);
    world.runs().await.0.unwrap();
    assert_eq!(world.server(0).thrown_away.len(), 5);
}

/// The visit is full while the app is not sure yet whose the post is. The server has left it with
/// the others, and the visit ends well.
#[tokio::test]
async fn a_full_visit_ends_well_with_a_post_that_may_be_of_somebody_else() {
    for named in [false, true] {
        let codes: &[&str] = if named {
            &["OtherPost", "CoPost", "LeftA", "LeftB"]
        } else {
            &["OtherPost", "LeftA", "LeftB"]
        };
        let world = World::new(codes);
        world.server(0).job.visit_contract = Some(1);
        let (done, downloads) = world.runs().await;
        done.unwrap();
        assert_eq!(downloads, 0);
        let server = world.server(0);
        assert_eq!(server.state, "succeeded");
        assert_eq!(server.asked_of("OtherPost"), ["resume", "defer"]);
        assert_eq!(server.asked_of("LeftA"), ["resume"]);
        assert!(server.asked_of("LeftB").is_empty());
        let thrown_away: &[&str] = if named { &codes[..2] } else { &[] };
        assert_eq!(server.thrown_away, thrown_away);
    }
}

/// The server counts the pages of a visit by what it is told. So nothing waits once the owner has
/// said whose the profile is.
#[tokio::test]
async fn after_the_owners_word_each_post_of_somebody_else_is_thrown_away_at_once() {
    let others = ["OtherOne", "OtherTwo", "OtherThree", "OtherFour"];
    let world = World::new(&others);
    let job = world.server(0).job.clone();
    assert!(world.journal.asks_whose(&job).unwrap());
    world.same_person(PROFILE);
    world.runs().await.0.unwrap();
    let server = world.server(0);
    assert_eq!(server.thrown_away, others);
    let of_posts = server
        .asks
        .iter()
        .filter(|(_, post)| others.contains(&post.as_str()));
    let order: Vec<_> = of_posts.map(|(what, _)| what.as_str()).collect();
    assert_eq!(order, ["resume", "defer"].repeat(4));
}

/// What is known already is told before the next post, as the run may end there.
#[tokio::test]
async fn a_post_of_somebody_else_is_thrown_away_before_the_next_one_stops_the_run() {
    let world = World::new(&["FirstPost", "OtherPost", "ForeignPost"]);
    let (done, _) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::PageLanguage);
    assert_eq!(world.server(0).thrown_away, ["OtherPost"]);
}

#[tokio::test]
async fn a_photo_that_its_server_cannot_give_leaves_only_its_post_for_later() {
    let world = World::new(&["BrokenPost", "FirstPost", "SecondPost"]);
    let (done, _) = world.runs().await;
    let error = done.unwrap_err();
    assert_eq!(error.kind, Kind::IncompleteWork, "{error}");
    let server = world.server(0);
    assert_eq!(server.sealed, ["FirstPost", "SecondPost"]);
    assert_eq!(server.asked_of("BrokenPost").last(), Some(&"defer"));
    assert_eq!(server.reasons, ["deferred_acquisition_errors"]);
}

/// What the server could not store or set aside ends no collection: the other posts are taken.
#[tokio::test]
async fn photos_that_the_server_gave_up_leave_only_their_posts() {
    let world = World::new(&["GivenUpPost", "AsidePost", "FirstPost", "SecondPost"]);
    let (done, _) = world.runs().await;
    let error = done.unwrap_err();
    assert_eq!(error.kind, Kind::IncompleteWork, "{error}");
    {
        let server = world.server(0);
        assert_eq!(server.sealed, ["FirstPost", "SecondPost"]);
        assert_eq!(server.asked_of("GivenUpPost").last(), Some(&"defer"));
        assert_eq!(server.asked_of("AsidePost").last(), Some(&"skip"));
    }
    // One that is only set aside does not hold the job.
    let world = World::new(&["AsidePost", "FirstPost"]);
    world.runs().await.0.unwrap();
    assert_eq!(world.server(0).state, "succeeded");
}

/// In another language the button to the next slide is not known, and every photo looks like the last.
#[tokio::test]
async fn a_post_in_a_language_that_is_not_read_stops_the_run_for_the_owner() {
    let world = World::new(&["FirstPost", "ForeignPost", "SecondPost"]);
    let (done, downloads) = world.runs().await;
    let error = done.unwrap_err();
    assert_eq!(error.kind, Kind::PageLanguage, "{error}");
    assert_eq!(downloads, 1);
    let server = world.server(0);
    assert_eq!(server.sealed, ["FirstPost"]);
    assert_eq!(server.asked_of("ForeignPost"), ["resume"]);
    assert!(server.asked_of("SecondPost").is_empty());
    // A word that every server knows. It costs the job no attempt.
    assert_eq!(server.reasons, ["operator_requested"]);
}

/// The list came to its end in this very run, which the job from before does not know.
#[tokio::test]
async fn a_notice_without_a_reason_after_the_list_was_read_does_not_end_the_job() {
    let world = World::with(
        Some(PROFILE),
        &[(PROFILE, true, &["FirstPost", "UnclearPost"])],
    );
    {
        let mut server = world.server(0);
        // A look for new posts closes the list as soon as it meets a known one.
        server.job.head_sync.bootstrap_status = serde_json::from_value(json!("ready")).unwrap();
        server.job.covered_posts = Some(vec!["FirstPost".into()]);
        server.job.resume_discovery = Some(listed("refresh"));
    }
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 2);
    let server = world.server(0);
    assert!(server.closed);
    assert_eq!(server.sealed, ["FirstPost", "UnclearPost"]);
    assert_eq!(server.reasons, ["posts_unfinished"]);
}

#[tokio::test]
async fn three_verified_posts_that_open_as_another_accounts_stop_the_run_for_the_owner() {
    let others = ["OtherOne", "OtherTwo", "OtherThree"];
    let world = World::new(&[others[0], others[1], others[2], "OwnPost"]);
    let (done, downloads) = world.runs().await;
    let error = done.unwrap_err();
    assert_eq!(error.kind, Kind::ProfileReplaced, "{error}");
    assert_eq!(downloads, 0);
    {
        let mut server = world.server(0);
        assert!(server.sealed.is_empty());
        // They may all be of the profile under its new name, so none is thrown away.
        assert!(
            others
                .iter()
                .all(|other| server.asked_of(other) == ["resume"])
        );
        // It is stopped there, and the next post is not opened.
        assert!(server.asked_of("OwnPost").is_empty());
        assert_eq!(server.reasons, ["operator_requested"]);
        server.asks.clear();
    }
    // A run that goes on by itself is no answer.
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!(downloads, 0);
    assert!(world.server(0).asked_of("OwnPost").is_empty());
    world.server(0).asks.clear();
    // The owner answers. It is not asked again, and still nothing is taken of them.
    world.same_person(PROFILE);
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 1);
    let server = world.server(0);
    assert_eq!(server.sealed, ["OwnPost"]);
    assert_eq!(server.thrown_away, others);
    for other in others {
        assert_eq!(server.asked_of(other), ["resume", "defer"]);
    }
}

/// What the app has to do with one profile of a run says nothing about the next.
#[tokio::test]
async fn posts_of_others_are_counted_for_each_profile_of_a_run_of_all() {
    let world = World::of_all(&[
        ("sample.one", false, &["OtherOne", "OwnPost"]),
        ("sample.two", false, &["OtherA", "OtherB", "OtherC", "OwnB"]),
    ]);
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!(downloads, 1);
    assert_eq!(world.server(0).sealed, ["OwnPost"]);
    assert!(world.server(1).sealed.is_empty() && world.server(1).asked_of("OwnB").is_empty());
    // One in each of three is nothing to ask about.
    let world = World::of_all(&[
        ("sample.one", false, &["OtherA"]),
        ("sample.two", false, &["OtherB"]),
        ("sample.three", false, &["OtherC"]),
    ]);
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 0);
    // Nor is it enough to throw the post away.
    assert!((0..3).all(|at| world.server(at).thrown_away.is_empty()));
}

/// Both names went to somebody else, and the owner says of each that it is right.
#[tokio::test]
async fn the_owner_is_asked_once_about_each_profile_of_a_run_of_all() {
    let world = World::of_all(&[
        ("sample.one", true, &["StrangeA"]),
        ("sample.two", true, &["StrangeB", "StrangeC"]),
    ]);
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!(downloads, 0);
    assert!(world.server(0).asks.is_empty());
    world.same_person("sample.one");
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!(downloads, 1);
    assert_eq!(world.server(0).sealed, ["StrangeA"]);
    // Not one name of a post was told, and nothing of it is kept.
    assert_eq!(world.server(1).reasons, ["operator_requested"]);
    assert!(world.server(1).asks.is_empty());
    world.same_person("sample.two");
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 2);
    assert_eq!(world.server(1).sealed, ["StrangeB", "StrangeC"]);
    assert!(world.journal.state().unwrap().campaign.is_none());
}

/// The computer went off right after the question was written. The owner never saw it, and the app
/// takes the work up by itself.
#[tokio::test]
async fn a_question_that_nobody_saw_is_asked_again_and_not_answered_by_going_on() {
    let world = World::with(Some(PROFILE), &[(PROFILE, true, &["StrangeA", "StrangeB"])]);
    let job = world.server(0).job.clone();
    assert!(world.journal.asks_whose(&job).unwrap());
    for _ in 0..2 {
        let (done, downloads) = world.runs().await;
        assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
        assert_eq!(downloads, 0);
        let server = world.server(0);
        assert!(server.asks.is_empty() && server.sealed.is_empty());
    }
    // An answer about another profile is none about this one.
    world.same_person("sample.another");
    assert_eq!(
        world.runs().await.0.unwrap_err().kind,
        Kind::ProfileReplaced
    );
    world.same_person(PROFILE);
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 2);
    assert_eq!(world.server(0).sealed, ["StrangeA", "StrangeB"]);
}

/// The job of before was passed over, so its list never closed. The next job is a new one.
#[tokio::test]
async fn a_new_job_after_one_that_was_passed_over_still_knows_the_profile() {
    let world = World::with(Some(PROFILE), &[(PROFILE, true, &["StrangeA"])]);
    {
        let mut server = world.server(0);
        server.job.covered_posts = Some(Vec::new());
        let known = ["BeforeA", "BeforeB", "BeforeC"].map(Into::into);
        server.job.known_posts = Some(known.into());
    }
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!(downloads, 0);
    let server = world.server(0);
    assert!(server.asks.is_empty() && server.sealed.is_empty());
}

/// It is tried once more, and then the run goes on without this profile and comes to its end.
#[tokio::test]
async fn a_run_of_all_ends_well_beside_a_profile_whose_end_cannot_be_read() {
    for garbled in ["complete", "seal"] {
        let world = World::of_all(&[
            ("sample.one", false, &["PostA"]),
            ("sample.two", false, &["PostB"]),
        ]);
        world.server(0).garbled = Some(garbled);
        let (done, _) = world.runs().await;
        done.unwrap_or_else(|error| panic!("{garbled}: {error}"));
        assert_eq!(world.server(0).state, "failed", "{garbled}");
        assert_eq!(world.server(0).reasons, ["posts_unfinished"], "{garbled}");
        assert_eq!(world.server(1).state, "succeeded", "{garbled}");
        assert!(world.journal.state().unwrap().campaign.is_none());
    }
}

/// The owner was asked and has not answered yet. The other profiles do not wait for that.
#[tokio::test]
async fn a_run_of_all_goes_past_a_profile_that_the_owner_was_already_asked_about() {
    let world = World::of_all(&[
        ("sample.one", true, &["StrangeA"]),
        ("sample.two", false, &["PostB"]),
    ]);
    let (done, downloads) = world.runs().await;
    assert_eq!(done.unwrap_err().kind, Kind::ProfileReplaced);
    assert_eq!((world.server(0).state, downloads), ("queued", 0));
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 1);
    {
        let server = world.server(0);
        assert_eq!(server.state, "failed");
        // Not one name of a post was told.
        assert!(server.asks.is_empty() && server.sealed.is_empty());
    }
    assert_eq!(world.server(1).sealed, ["PostB"]);
    assert!(world.journal.state().unwrap().campaign.is_none());
}

/// The posts are opened from the oldest on, and an earlier run took the newest. The count stood
/// still until as many old ones were taken.
#[tokio::test]
async fn a_run_that_goes_on_counts_every_post_that_it_takes() {
    let world = World::new(&["OldPost", "NextPost", "NewPost", "NewestPost"]);
    world.server(0).sealed = vec!["NewPost".into(), "NewestPost".into()];
    let (done, downloads) = world.runs().await;
    done.unwrap();
    assert_eq!(downloads, 2);
    assert_eq!(*world.done.lock().unwrap(), [0, 2, 3, 4]);
    // They are asked for once more, and stay closed.
    for earlier in ["NewPost", "NewestPost"] {
        assert_eq!(world.server(0).asked_of(earlier), ["resume"]);
    }
}
