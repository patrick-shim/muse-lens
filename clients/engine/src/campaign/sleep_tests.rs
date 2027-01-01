//! The computer sleeps in the middle of a job: a whole job against a server, an app, a page
//! and a photo host that are all invented. The server judges leases by the wall clock, and
//! no test touches the network.
use super::{
    tests::{job, private_fixture},
    *,
};
use crate::{
    instagram::browser::scripts,
    test_http::{Observation, Peer, Reply},
};
use muselens_core::photos::media::{AssetReceiptSnapshot, ByteIdentity, ReceiptState};
use std::{collections::HashMap, os::unix::fs::PermissionsExt, sync::Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROFILE: &str = "fixture_profile";
const CODE: &str = "RetainedPost";
const POST: &str = "https://www.instagram.com/p/RetainedPost/";
pub(super) const PHOTO: &[u8] = b"\xff\xd8\xffan invented photo";
const KEY: &str = "instagram:RetainedPost:0001";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Scrolling,
    Download,
    PersonCheck,
    Upload,
    Never,
}
/// What is different after the sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Nothing,
    /// The network needs a while: so many requests get no answer.
    LateNetwork(u32),
    /// The app was asked to stop.
    Stopped,
    SignedOut,
    /// Instagram answers with 429.
    Limited,
    Cancelled,
    Paused,
    OtherComputer,
    /// The page of the app does not answer any more.
    DeadPage,
    /// The browser is given to another job for a while, and the network fails meanwhile.
    Busy,
    /// No sleep: the server replaces itself, or the app wants to.
    ServerUpdate,
    AppUpdate(Moment),
    /// No sleep: the server refuses the end of so many runs, because a photo is missing.
    Unfinished(u32),
}

/// When the app says that it wants to be replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    BeforeTheClaim,
    BeforeThePage,
    InThePage,
}

struct Computer {
    step: Step,
    jump: Duration,
    after: After,
    lease: i64,
    slept: bool,
    /// Requests whose answer gets lost.
    lost: u32,
    /// Those after the current answer.
    lost_later: u32,
    refused: u32,
    cancel: Cancellation,
    offered: ClaimResponse,
    /// The run that holds the job, and when its lease ends.
    held: Option<(String, chrono::DateTime<Utc>)>,
    state: &'static str,
    claims: u32,
    answers: HashMap<String, (u16, Option<Value>)>,
    calls: Vec<String>,
    reasons: Vec<Value>,
    batches: i64,
    accepted: bool,
    ended: bool,
    closed: bool,
    sealed: bool,
    identity: Option<ByteIdentity>,
    stored: Vec<String>,
    navigations: u32,
}
impl Computer {
    fn reached(&mut self, step: Step) -> bool {
        if self.slept || step != self.step {
            return false;
        }
        self.slept = true;
        wake::testing::sleep(self.jump);
        self.lost = 1;
        match self.after {
            After::LateNetwork(requests) => self.lost = requests,
            After::Stopped => self.cancel.cancel(),
            After::Cancelled => self.state = "cancelled",
            After::Paused => self.state = "paused",
            After::OtherComputer => self.state = "elsewhere",
            _ => {}
        }
        true
    }
    fn answer(&mut self, request: &Observation) -> Reply {
        let (status, body) = self.decide(request);
        if self.lost > 0 && self.slept {
            self.lost -= 1;
            return Reply::Disconnect;
        }
        self.lost += std::mem::take(&mut self.lost_later);
        match body {
            Some(body) => Reply::Json(status, body),
            None => Reply::Raw(status, "application/json", b""),
        }
    }
    fn decide(&mut self, request: &Observation) -> (u16, Option<Value>) {
        assert!(request.authenticated);
        if self.lost > 1 {
            // It did not even arrive.
            return (0, None);
        }
        if request.path == "/api/v1/idempotency/reconcile" {
            let key = request.body["request_id"].as_str().unwrap();
            let known = self.answers.get(key);
            return (
                200,
                Some(json!({
                    "found":known.is_some(),"operation":request.body["operation"],
                    "request_id":key,"request_sha256":request.body["request_sha256"],
                    "response_status":known.map(|known| known.0),
                    "response_body":known.and_then(|known| known.1.clone()),
                })),
            );
        }
        if let Some(answer) = request
            .idempotency
            .as_ref()
            .and_then(|key| self.answers.get(key))
        {
            return answer.clone();
        }
        let answer = self.apply(request);
        if (200..300).contains(&answer.0)
            && let Some(key) = &request.idempotency
        {
            self.answers.insert(key.clone(), answer.clone());
        }
        if request.path.ends_with("/content") {
            self.reached(Step::Upload);
        }
        answer
    }
    fn refuse(code: &str) -> (u16, Option<Value>) {
        (409, Some(json!({"code":code,"message":"Fixture refusal."})))
    }
    fn counts(&self) -> Value {
        let saved = usize::from(!self.stored.is_empty());
        json!({"succeeded":saved,"filtered":0,"pending":0,"failed":0,"total":saved})
    }
    fn apply(&mut self, request: &Observation) -> (u16, Option<Value>) {
        let path = request.path.split('?').next().unwrap();
        let body = &request.body;
        self.calls.push(path.rsplit('/').next().unwrap().to_owned());
        if path == "/api/v1/updates" {
            let begins = self.after == After::ServerUpdate && !self.slept;
            self.slept |= begins;
            return (200, Some(json!({"make_way":begins,"later":1})));
        }
        if path.contains("/agents/") {
            return (
                200,
                Some(json!({"agent_status":"online","protocol_version":1,
                    "server_time":wake::now().to_rfc3339()})),
            );
        }
        if path.ends_with("/status") {
            if self.state == "elsewhere" {
                return (
                    404,
                    Some(json!({"code":"not_found","message":"Fixture refusal."})),
                );
            }
            let terminal = matches!(self.state, "succeeded" | "cancelled");
            return (
                200,
                Some(
                    json!({"job_id":self.offered.job_id,"campaign_id":self.offered.campaign_id,
                    "state":self.state,"browser_sealed":self.state == "succeeded",
                    "terminal":terminal,"processing":self.counts()}),
                ),
            );
        }
        if path == "/api/v1/jobs/claim" {
            return self.claim();
        }
        let (token, run) = if path.ends_with("/content") {
            (
                request.headers["x-lease-token"].as_str(),
                request.headers["x-run-id"].as_str(),
            )
        } else {
            (
                body["lease_token"].as_str().unwrap(),
                body["run_id"].as_str().unwrap(),
            )
        };
        if self
            .held
            .as_ref()
            .is_none_or(|(held, end)| held != token || *end <= wake::now())
        {
            return Self::refuse("expired_lease");
        }
        assert_eq!(run, self.offered.run_id.to_string());
        let answer = match path.rsplit('/').next().unwrap() {
            "heartbeat" => {
                let end = wake::now() + chrono::Duration::seconds(self.lease);
                self.held.as_mut().unwrap().1 = end;
                json!({"cancel_requested":false,"lease_expires_at":stamp(end)})
            }
            "discoveries" => {
                self.batches += 1;
                let last = body["scan"]["final_batch"] == true;
                self.ended |= body["scan"]["reached_end"] == true;
                self.closed |= last && self.ended;
                let posts = body["posts"].as_array().unwrap();
                let known = self.accepted;
                self.accepted |= !posts.is_empty();
                json!({"accepted":posts.iter().map(|post| json!({"shortcode":post["shortcode"],
                        "post_id":1,"disposition":if known {"known_pending"} else {"new"},
                        "frontier_member":false})).collect::<Vec<_>>(),
                    "scan_state":if last {"closed"} else {"accepting"}})
            }
            "worklist" => json!({
                "job_id":self.offered.job_id,"run_id":self.offered.run_id,
                "fence_generation":self.offered.fence_generation,"scope_total":1,
                "history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":self.closed,"unresolved_count":0,
                "next_after_post_id":null,"posts":[{"post_id":1,"shortcode":CODE,
                    "canonical_url":POST,"discovery_position":1,"membership_state":"verified"}]
            }),
            "resume" => {
                let slides = if self.stored.is_empty() {
                    json!([])
                } else {
                    json!([{"slide_index":1,"stable_key":KEY,"kind":"photo","state":"retained"}])
                };
                json!({"shortcode":CODE,"post_id":1,"carousel_complete":self.sealed,
                    "date_action":"process","expected_assets":self.sealed.then_some(1),
                    "terminal_for_job":self.sealed,"slides":slides})
            }
            "inspect" => json!({"date_action":"process","post_id":1,"shortcode":CODE,
                "terminal_for_job":false}),
            "preflight" => {
                let identity: ByteIdentity =
                    serde_json::from_value(body["byte_identity"].clone()).unwrap();
                self.identity = Some(identity);
                self.receipt(if self.stored.is_empty() {
                    ReceiptState::AwaitingAnalysis
                } else {
                    ReceiptState::Retained
                })
            }
            "analysis" => {
                assert_eq!(body["report"]["analysis"]["had_error"], false);
                let mut receipt = self.receipt(ReceiptState::AwaitingUpload);
                receipt["report_id"] = body["report"]["report_id"].clone();
                receipt
            }
            "init" => {
                let mut descriptor = body.clone();
                for key in [
                    "fence_generation",
                    "lease_token",
                    "run_id",
                    "receipt_id",
                    "report_id",
                ] {
                    descriptor.as_object_mut().unwrap().remove(key);
                }
                let descriptor: muselens_core::photos::media::AssetDescriptor =
                    serde_json::from_value(descriptor).unwrap();
                let upload = Uuid::from_u128(5);
                json!({"asset_id":7,
                    "descriptor_sha256":muselens_core::base::canonical::sha256(&descriptor).unwrap(),
                    "disposition":"upload_required","max_bytes":52_428_800,"upload_id":upload,
                    "upload_url":format!("/api/v1/uploads/{upload}/content")})
            }
            "content" => {
                let identity = self.identity.as_ref().unwrap();
                assert_eq!(request.headers["x-content-sha256"], identity.sha256);
                self.stored.push(identity.sha256.clone());
                json!({"upload_id":Uuid::from_u128(5),"byte_size":identity.byte_size,
                    "duplicate":false,"sha256":identity.sha256,"sha512":identity.sha512,
                    "blake3":identity.blake3,"state":"staged"})
            }
            "seal" => {
                assert_eq!(self.stored.len(), 1);
                self.sealed = true;
                json!({"post_id":1,"shortcode":CODE,"expected_assets":1})
            }
            "complete" if matches!(self.after, After::Unfinished(runs) if self.claims <= runs) => {
                self.slept = true;
                return Self::refuse("conflict");
            }
            "fail" if self.after == After::Unfinished(2) => {
                assert_eq!(body["retryable"], false);
                self.held = None;
                self.state = "failed";
                json!({"status":"failed"})
            }
            "complete" => {
                assert!(self.closed && self.sealed);
                self.held = None;
                self.state = "succeeded";
                json!({"status":"processing"})
            }
            operation @ ("release" | "fail") => {
                // A sign-in page is reported like before, and needs the owner anyway.
                assert!(
                    operation == "release" || self.after == After::SignedOut,
                    "a retry was used up: {body}"
                );
                self.reasons.push(body["reason"].clone());
                self.held = None;
                self.state = "queued";
                json!({"status":"queued"})
            }
            other => panic!("unexpected request: {other}"),
        };
        (200, Some(answer))
    }
    fn claim(&mut self) -> (u16, Option<Value>) {
        match self.state {
            "succeeded" => return (204, None),
            "paused" => return Self::refuse("claim_paused"),
            "running" | "queued" => {}
            other => panic!("a claim of a job that is {other}"),
        }
        if self
            .held
            .as_ref()
            .is_some_and(|(_, end)| *end > wake::now())
        {
            return Self::refuse("campaign_waiting");
        }
        if self.after == After::ServerUpdate && self.slept && self.refused < 4 {
            self.refused += 1;
            if self.refused == 4 {
                // The server is replaced now.
                self.lost_later = 2;
            }
            return Self::refuse(SERVER_UPDATING);
        }
        if self.after == After::Busy && self.slept && self.refused < 4 {
            self.refused += 1;
            // Each claim asks twice.
            if self.refused == 2 {
                // This answer still arrives, the next two do not.
                self.lost_later = 2;
            }
            return Self::refuse("browser_busy");
        }
        self.claims += 1;
        let end = wake::now() + chrono::Duration::seconds(self.lease);
        let token = format!("fixture-only-lease-token-{:012}", self.claims);
        let mut claim = serde_json::to_value(&self.offered).unwrap();
        claim["run_id"] = json!(Uuid::new_v4());
        claim["fence_generation"] = json!(self.claims);
        claim["lease_token"] = json!(token);
        claim["lease_expires_at"] = json!(stamp(end));
        if self.ended {
            claim["resume_discovery"] = json!({"mode":"bootstrap","reached_end":true,
            "state":if self.closed {"closed"} else {"finalize"},
            "passes":if self.closed { json!([]) } else {
                json!([{"pass_number":1,"next_batch_sequence":self.batches+1,"reload_id":null}])
            }});
        }
        self.offered = ClaimResponse::decode(claim.clone()).unwrap();
        self.held = Some((token, end));
        self.state = "running";
        (200, Some(claim))
    }
    fn receipt(&self, state: ReceiptState) -> Value {
        let retained = state == ReceiptState::Retained;
        json!(AssetReceiptSnapshot {
            contract_version: 1,
            receipt_id: Uuid::from_u128(3).to_string(),
            job_id: self.offered.job_id.to_string(),
            asset_id: 7,
            state,
            action: state.action(),
            byte_identity: self.identity.clone().unwrap(),
            report_id: retained.then(|| Uuid::from_u128(4).to_string()),
            upload_id: None,
            verified_file_version_id: retained.then_some(1),
            verification_origin: retained.then(|| "archive_file".into()),
            replayed: false,
        })
    }
    /// The page and the person check.
    fn native(
        &mut self,
        request: &Value,
        path: &mut String,
    ) -> std::result::Result<String, &'static str> {
        let args = &request["args"];
        let dead = self.slept && self.after == After::DeadPage && self.claims == 1;
        Ok(match request["op"].as_str().unwrap() {
            "begin" => "ready".into(),
            "close" => "closed".into(),
            _ if dead => return Err("command_timeout"),
            "navigate" | "reload" => {
                crate::pace::permits::tests::spend();
                self.navigations += 1;
                let url = args["url"].as_str().unwrap();
                *path = url
                    .strip_prefix("https://www.instagram.com")
                    .unwrap()
                    .into();
                if request["op"] == "reload" {
                    "reload_scheduled".into()
                } else {
                    "started".into()
                }
            }
            "analyze_image" => {
                // The check ran out of time meanwhile.
                person(args, self.reached(Step::PersonCheck))
            }
            "evaluate" => {
                let script = args["script"].as_str().unwrap();
                if script == *scripts::STATUS {
                    let (state, reason) = match self.after {
                        After::SignedOut if self.slept => ("login", "login_form"),
                        After::Limited if self.slept => ("rate_limited", "rate_limit_response"),
                        _ => ("ok", ""),
                    };
                    json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
                        "state":state,"reason":reason,"asksAlone":false,"hasMain":true,
                        "hasArticle":path.starts_with("/p/"),"visibility":"hidden",
                        "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,
                        "styleSheetCount":1,"resourceCount":4,"htmlLength":1_000_000})
                    .to_string()
                } else if script == scripts::grid(PROFILE).unwrap() {
                    json!({"kind":"grid","links":[POST],"observations":[{"url":POST,
                        "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned",
                        "position":1}],"unresolvedMembers":[],"coverageIncomplete":false,
                        "postObservationCount":1,"profilePostCount":1,"height":800,"scrollY":0,
                        "viewport":800,"maxScroll":0,"bottom":true})
                    .to_string()
                } else if script == scripts::scroll(PROFILE).unwrap() {
                    crate::pace::permits::tests::spend();
                    self.reached(Step::Scrolling);
                    "bottom".into()
                } else if script == scripts::publication(PROFILE, CODE, false).unwrap() {
                    json!({"kind":"publication","owners":[PROFILE],"candidates":[
                        {"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})
                    .to_string()
                } else if script == scripts::worklist_media(PROFILE, CODE).unwrap()
                    || script == scripts::media(PROFILE, CODE).unwrap()
                {
                    json!({"kind":"photo","owners":[PROFILE],"next":false,"nextCount":0,
                        "signature":json!({"v":2,"kind":"photo","strong":["/fixture-1"],
                            "fallback":[]}).to_string(),
                        "url":"https://fixture.cdninstagram.com/photo"})
                    .to_string()
                } else if script == "navigator.userAgent" {
                    "fixture-agent".into()
                } else if script.contains("responseStatus") {
                    "200".into()
                } else {
                    panic!("unexpected script: {}", &script[..script.len().min(300)]);
                }
            }
            // Asked when a page failed: there was a way to Instagram.
            "pace_facts" => json!({"v":1,"session":Uuid::from_u128(1),"login":null,"requests":1,
                "by_hand":0,"slow_down":null})
            .to_string(),
            other => panic!("unexpected operation: {other}"),
        })
    }
}
fn stamp(time: chrono::DateTime<Utc>) -> String {
    time.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}
/// Waits for nothing longer than a test may last.
pub(super) fn hurried(offered: &mut ClaimResponse) {
    let document = &mut offered.configuration.document;
    for (section, key, value) in [
        ("browsing", "navigation_delay_seconds", json!(0.0)),
        ("browsing", "scroll_delay_seconds", json!(0.0)),
        ("browsing", "post_delay_seconds", json!(0.0)),
        ("browsing", "carousel_delay_seconds", json!(0.0)),
        ("timeouts", "media_seconds", json!(0.2)),
        ("timeouts", "poll_seconds", json!(0.001)),
        // A sleep uses none of them, so none are needed.
        ("retries", "navigation", json!(0)),
        ("retries", "media", json!(0)),
        ("retries", "download", json!(0)),
        ("retries", "backoff_seconds", json!(0.01)),
        ("retries", "max_backoff_seconds", json!(0.02)),
        ("limits", "scan_idle_checks", json!(1)),
    ] {
        assert!(!document[section][key].is_null(), "{section}.{key}");
        document[section][key] = value;
    }
    offered.configuration.sha256 =
        muselens_core::base::canonical::sha256(&offered.configuration.document).unwrap();
}
pub(super) fn person(args: &Value, had_error: bool) -> String {
    let bytes = std::fs::read(args["path"].as_str().unwrap()).unwrap();
    let identity = crate::base::hash::hash_bytes(&bytes).unwrap();
    let policy: muselens_core::photos::media::AnalysisPolicy =
        serde_json::from_value(args["policy"].clone()).unwrap();
    json!({"metadata":{"width":4,"height":3,"format":"JPEG","mime_type":"image/jpeg",
            "file_suffix":".jpg"},
        "analysis":{"decision":"human","had_error":had_error,"policy_sha256":policy.policy_sha256,
            "model_manifest_sha256":policy.model_manifest_sha256,
            "analyzer_version":policy.analyzer_version,
            "decision_policy_version":policy.decision_policy_version,
            "runtime_provider":"onnx_cpu","runtime_versions":{},
            "evidence":{"original_sha256":identity.sha256,
                "original_byte_size":identity.byte_size,
                "components":[{"state":"ok","decision":"human","error_type":null}]}}})
    .to_string()
}

struct Case {
    step: Step,
    jump: u64,
    lease: i64,
    after: After,
}
struct Outcome {
    result: Result<()>,
    computer: Computer,
    first_job: Uuid,
    summary: BTreeMap<String, u64>,
    events: Vec<String>,
    awake: bool,
    slow_downs: usize,
    downloads: usize,
    unsettled: usize,
}
impl Case {
    async fn work(&self) -> Outcome {
        wake::testing::count_turns();
        let root = private_fixture();
        let path = root.path().canonicalize().unwrap();
        let staging = path.join("staging");
        std::fs::create_dir(&staging).unwrap();
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o700)).unwrap();
        let campaign = Uuid::new_v4();
        let mut offered = job(campaign);
        hurried(&mut offered);
        let first_job = offered.job_id;
        let cancel = Cancellation::default();
        let computer = Arc::new(Mutex::new(Computer {
            step: self.step,
            jump: Duration::from_secs(self.jump),
            after: self.after,
            lease: self.lease,
            slept: false,
            lost: 0,
            lost_later: 0,
            refused: 0,
            cancel: cancel.clone(),
            offered,
            held: None,
            state: "queued",
            claims: 0,
            answers: HashMap::new(),
            calls: Vec::new(),
            reasons: Vec::new(),
            batches: 0,
            accepted: false,
            ended: false,
            closed: false,
            sealed: false,
            identity: None,
            stored: Vec::new(),
            navigations: 0,
        }));
        let shared = computer.clone();
        let peer = Peer::answering(Uuid::new_v4(), move |request| {
            shared.lock().unwrap().answer(request)
        })
        .await;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        media::Downloader::answered_by(listener.local_addr().unwrap());
        let shared = computer.clone();
        let downloads = Arc::new(Mutex::new(0));
        let served = downloads.clone();
        let photos = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                *served.lock().unwrap() += 1;
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while line != "\r\n" {
                    line.clear();
                    reader.read_line(&mut line).await.unwrap();
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    PHOTO.len()
                );
                reader.get_mut().write_all(head.as_bytes()).await.unwrap();
                reader.get_mut().write_all(&PHOTO[..5]).await.unwrap();
                // The connection does not survive a sleep.
                if !shared.lock().unwrap().reached(Step::Download) {
                    reader.get_mut().write_all(&PHOTO[5..]).await.unwrap();
                }
            }
        });

        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let shared = computer.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let told = events.clone();
        let app = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut line = String::new();
            let mut path = "/".to_owned();
            let signal = b"{\"v\":1,\"type\":\"make_way\"}\n";
            let after = shared.lock().unwrap().after;
            if after == After::AppUpdate(Moment::BeforeTheClaim) {
                reader.get_mut().write_all(signal).await.unwrap();
            }
            while reader.read_line(&mut line).await.unwrap() > 0 {
                let frame: Value = serde_json::from_str(&line).unwrap();
                line.clear();
                if matches!(
                    frame["type"].as_str(),
                    Some("event" | "claim_wait" | "photo")
                ) {
                    told.lock().unwrap().push(frame.to_string());
                }
                if frame["type"] != "request" {
                    continue;
                }
                let mut reply = json!({"v":1,"type":"response","id":frame["id"],
                    "generation":frame["generation"]});
                let signalled = match after {
                    After::AppUpdate(Moment::BeforeThePage) => "begin",
                    After::AppUpdate(Moment::InThePage) => "navigate",
                    _ => "",
                };
                if frame["op"] == signalled {
                    reader.get_mut().write_all(signal).await.unwrap();
                }
                match shared.lock().unwrap().native(&frame, &mut path) {
                    Ok(result) => {
                        reply["ok"] = json!(true);
                        reply["result"] = json!(result);
                    }
                    Err(code) => {
                        reply["ok"] = json!(false);
                        reply["code"] = json!(code);
                    }
                }
                let reply = format!("{reply}\n");
                if reader.get_mut().write_all(reply.as_bytes()).await.is_err() {
                    return;
                }
            }
        });
        let pace = crate::pace::permits::tests::Fixture::new();
        let mut runner = Runner {
            awake: Awake::working(),
            make_way: MakeWay::default(),
            pipe,
            cancel,
            pace: pace.hurried(),
            ..super::tests::checkpointed_runner(
                peer.client.clone(),
                Arc::new(Journal::open(path.join("journal.json")).unwrap()),
            )
        };
        let result = tokio::time::timeout(
            Duration::from_secs(40),
            runner.campaign(Some(PROFILE.into()), Some(campaign), &staging, None, false),
        )
        .await
        .unwrap_or_else(|_| {
            panic!(
                "the job neither ended nor continued: {:?}\n{}",
                computer.lock().unwrap().calls,
                events.lock().unwrap().join("\n")
            )
        });
        let awake = runner.awake.held();
        let unsettled = runner.journal.state().unwrap().records.len();
        let summary = std::mem::take(&mut runner.summary);
        drop(runner);
        // It reads what was still said.
        app.await.unwrap();
        photos.abort();
        let _ = photos.await;
        drop(peer.seen());
        while Arc::strong_count(&computer) > 1 {
            tokio::task::yield_now().await;
        }
        assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
        let slow_downs = pace.rules().slow_downs.len();
        let downloads = *downloads.lock().unwrap();
        let events = std::mem::take(&mut *events.lock().unwrap());
        let Ok(computer) = Arc::try_unwrap(computer) else {
            panic!("the fixture still runs")
        };
        Outcome {
            result,
            computer: computer.into_inner().unwrap(),
            first_job,
            summary,
            events,
            awake,
            slow_downs,
            downloads,
            unsettled,
        }
    }
}
/// Each case on a computer of its own, because each has its own clock.
fn work(cases: Vec<Case>) -> Vec<(Case, Outcome)> {
    cases
        .into_iter()
        .map(|case| {
            std::thread::spawn(move || {
                let outcome = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(case.work());
                (case, outcome)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect()
}
/// One, ten and six hundred minutes with a lease that ends meanwhile, and a sleep that is
/// shorter than the lease. The first answer after each sleep gets lost.
fn sleeps(step: Step) {
    let cases = [(60, 30), (600, 30), (36_000, 120), (60, 120)]
        .into_iter()
        .map(|(jump, lease)| Case {
            step,
            jump,
            lease,
            after: After::Nothing,
        })
        .collect();
    for (case, outcome) in work(cases) {
        let name = format!("{step:?}, {} s, lease of {} s", case.jump, case.lease);
        continued(&name, &outcome);
        let live = (case.jump as i64) < case.lease;
        assert_eq!(outcome.computer.claims, if live { 1 } else { 2 }, "{name}");
    }
}
fn continued(name: &str, outcome: &Outcome) {
    let Outcome {
        result,
        computer,
        events,
        ..
    } = outcome;
    if let Err(error) = result {
        panic!(
            "{name}: {error:?}\n{:?}\n{}",
            computer.calls,
            events.join("\n")
        );
    }
    assert!(computer.slept, "{name}");
    assert_eq!(computer.offered.job_id, outcome.first_job, "{name}");
    assert_eq!(computer.state, "succeeded", "{name}");
    assert_eq!(computer.stored.len(), 1, "{name}: stored twice");
    // "fail" already stops the server. A post is not put off or given up either.
    for operation in ["fail", "defer", "skip"] {
        assert!(
            !computer.calls.iter().any(|call| call == operation),
            "{name}"
        );
    }
    assert_eq!(outcome.unsettled, 0, "{name}");
    assert!(
        outcome.awake,
        "{name}: the computer may sleep during the work"
    );
    assert_eq!(outcome.summary["jobs"], 1, "{name}");
}

#[test]
fn a_job_without_a_sleep_is_claimed_once() {
    let mut done = work(vec![Case {
        step: Step::Never,
        jump: 0,
        lease: 120,
        after: After::Nothing,
    }]);
    let (_, outcome) = done.pop().unwrap();
    outcome.result.unwrap();
    assert_eq!(outcome.computer.claims, 1);
    assert_eq!(outcome.computer.stored.len(), 1);
    assert_eq!(outcome.downloads, 1);
    // The app shows the steps in the order of the work: only a photo that is to be saved is
    // looked for on the NAS.
    let mut steps: Vec<Value> = outcome
        .events
        .iter()
        .map(|event| serde_json::from_str::<Value>(event).unwrap())
        .filter(|event| event["type"] == "photo")
        .map(|event| event["step"].clone())
        .collect();
    steps.dedup();
    assert_eq!(
        json!(steps),
        json!(["downloading", "person", "comparing", "sending", "sent"])
    );
}
#[test]
fn a_sleep_during_scrolling() {
    sleeps(Step::Scrolling);
}
#[test]
fn a_sleep_during_a_download() {
    sleeps(Step::Download);
}
#[test]
fn a_sleep_during_the_person_check() {
    sleeps(Step::PersonCheck);
}
#[test]
fn a_sleep_during_an_upload() {
    sleeps(Step::Upload);
}

/// One sleep that outlives the lease, for each step.
fn after(after: After) -> Vec<(Step, Outcome)> {
    let cases = [
        Step::Scrolling,
        Step::Download,
        Step::PersonCheck,
        Step::Upload,
    ]
    .into_iter()
    .map(|step| Case {
        step,
        jump: 600,
        lease: 30,
        after,
    })
    .collect();
    work(cases)
        .into_iter()
        .map(|(case, outcome)| (case.step, outcome))
        .collect()
}
/// The job stopped with this error, no page was opened after it, and it stays saved.
fn stopped(after_sleep: After, kind: Kind) -> Vec<(Step, Outcome)> {
    let outcomes = after(after_sleep);
    for (step, outcome) in &outcomes {
        let name = format!("{after_sleep:?} during {step:?}");
        let error = outcome.result.as_ref().unwrap_err();
        assert_eq!(error.kind, kind, "{name}: {:?}", outcome.computer.calls);
        assert!(outcome.computer.slept, "{name}");
        assert!(outcome.computer.stored.len() <= 1, "{name}");
    }
    outcomes
}

#[test]
fn a_network_that_comes_back_late_is_waited_for() {
    for (step, outcome) in after(After::LateNetwork(3)) {
        continued(&format!("late network during {step:?}"), &outcome);
    }
}
#[test]
fn a_page_that_does_not_answer_after_the_sleep_is_opened_again() {
    for (step, outcome) in after(After::DeadPage) {
        continued(&format!("dead page during {step:?}"), &outcome);
    }
}
#[test]
fn a_place_is_waited_for_and_the_window_says_so_again_after_each_outage() {
    let mut done = work(vec![Case {
        step: Step::Scrolling,
        jump: 600,
        lease: 30,
        after: After::Busy,
    }]);
    let (_, outcome) = done.pop().unwrap();
    continued("busy", &outcome);
    let shown: Vec<Value> = outcome
        .events
        .iter()
        .map(|event| serde_json::from_str::<Value>(event).unwrap())
        .filter(|event| event["type"] == "claim_wait")
        .map(|event| event["reason"].clone())
        .collect();
    assert_eq!(
        json!(shown),
        json!([
            "server_unreachable",
            null,
            "own_run_ending",
            null,
            "server_unreachable",
            null,
            "own_run_ending",
            null
        ])
    );
}
#[test]
fn an_update_of_the_server_is_waited_for_and_the_same_job_goes_on() {
    let mut done = work(vec![Case {
        step: Step::Never,
        jump: 0,
        lease: 120,
        after: After::ServerUpdate,
    }]);
    let (_, outcome) = done.pop().unwrap();
    continued("server update", &outcome);
    assert_eq!(outcome.computer.reasons, ["server_update"]);
    assert_eq!(outcome.computer.claims, 2);
    let shown: Vec<Value> = outcome
        .events
        .iter()
        .map(|event| serde_json::from_str::<Value>(event).unwrap())
        .filter(|event| event["type"] == "claim_wait")
        .map(|event| event["reason"].clone())
        .collect();
    assert_eq!(
        json!(shown),
        json!([SERVER_UPDATING, null, "server_unreachable", null])
    );
}
#[test]
fn every_post_is_looked_at_once_more_when_the_server_refuses_the_end() {
    let case = |runs| Case {
        step: Step::Never,
        jump: 0,
        lease: 120,
        after: After::Unfinished(runs),
    };
    let mut done = work(vec![case(1), case(2)]);
    // A server that refuses again has another reason, and the owner is told.
    let (_, outcome) = done.pop().unwrap();
    assert_eq!(outcome.result.unwrap_err().kind, Kind::Conflict);
    assert_eq!(outcome.computer.reasons, ["posts_unfinished"]);
    assert_eq!(outcome.computer.claims, 2);
    let (_, outcome) = done.pop().unwrap();
    continued("refused end", &outcome);
    assert_eq!(outcome.computer.reasons, ["posts_unfinished"]);
    assert_eq!(outcome.computer.claims, 2);
}
#[test]
fn an_update_of_the_app_stops_with_a_job_to_come_back_to() {
    let moments = [
        Moment::BeforeTheClaim,
        Moment::BeforeThePage,
        Moment::InThePage,
    ];
    let cases = moments.map(|moment| Case {
        step: Step::Never,
        jump: 0,
        lease: 120,
        after: After::AppUpdate(moment),
    });
    for (moment, (_, outcome)) in moments.into_iter().zip(work(cases.into())) {
        let kind = outcome.result.unwrap_err().kind;
        assert_eq!(kind, Kind::AppUpdate, "{moment:?}");
        assert_eq!(outcome.computer.reasons, ["app_update"], "{moment:?}");
        assert_eq!(outcome.computer.claims, 1, "{moment:?}");
        assert_eq!(outcome.computer.state, "queued");
        assert_eq!(outcome.unsettled, 0);
        assert!(outcome.computer.stored.is_empty());
        let looked = outcome.computer.navigations > 0;
        assert_eq!(looked, moment == Moment::InThePage, "{moment:?}");
    }
}
#[test]
fn nothing_continues_after_stop() {
    for (step, outcome) in stopped(After::Stopped, Kind::Stopped) {
        assert_eq!(outcome.computer.claims, 1, "{step:?}");
    }
}
#[test]
fn nothing_continues_after_the_job_was_cancelled() {
    for (step, outcome) in stopped(After::Cancelled, Kind::CancelledRecovery) {
        assert_eq!(outcome.computer.claims, 1, "{step:?}");
    }
}
#[test]
fn nothing_continues_while_the_job_is_paused() {
    for (step, outcome) in stopped(After::Paused, Kind::Conflict) {
        assert_eq!(outcome.computer.claims, 1, "{step:?}");
        assert_eq!(
            outcome.result.unwrap_err().code.as_deref(),
            Some("claim_paused")
        );
    }
}
#[test]
fn nothing_continues_when_another_computer_has_the_job() {
    for (step, outcome) in stopped(After::OtherComputer, Kind::LeaseLost) {
        assert!(
            outcome
                .events
                .last()
                .unwrap()
                .contains("no longer waits for this computer")
        );
        assert_eq!(outcome.computer.claims, 1, "{step:?}");
    }
}
#[test]
fn a_sign_in_page_after_the_sleep_ends_the_work() {
    for (step, outcome) in stopped(After::SignedOut, Kind::Login) {
        assert!(outcome.computer.claims <= 2, "{step:?}");
        assert_eq!(outcome.slow_downs, 0, "{step:?}");
    }
}
#[test]
fn a_429_after_the_sleep_waits_for_the_server() {
    for (step, outcome) in stopped(After::Limited, Kind::RateLimited) {
        assert!(outcome.computer.claims <= 2, "{step:?}");
        assert_eq!(outcome.slow_downs, 1, "{step:?}");
        assert_eq!(
            outcome.computer.reasons,
            ["instagram_rate_limit"],
            "{step:?}"
        );
    }
}
