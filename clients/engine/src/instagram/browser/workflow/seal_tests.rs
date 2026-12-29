//! Full native workflow over real inherited IPC and an owned loopback API.
//! Photo reuse never has an acquisition endpoint; accidental transfer fails.
use super::*;
use crate::{test_http::claim, waiting::cancellation::Cancellation};
use std::{
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};
use uuid::Uuid;

const CODE: &str = "ObservedPost";
const PROFILE: &str = "fixture_profile";
type HttpObservation = (String, Value, Option<String>);

fn private_root() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn resume(kinds: &[&str], accepted: &[usize]) -> Value {
    json!({"shortcode":CODE,"post_id":91,"carousel_complete":false,"date_action":"process",
        "expected_assets":null,"terminal_for_job":false,
        "slides":accepted.iter().map(|index|json!({"slide_index":index,"stable_key":format!("instagram:{CODE}:{index:04}"),
            "kind":kinds[index-1],"state":if kinds[index-1]=="video"{"skipped_video"}else{"retained"}})).collect::<Vec<_>>()})
}

struct HttpPeer {
    client: ApiClient,
    requests: Arc<Mutex<Vec<HttpObservation>>>,
    task: JoinHandle<()>,
}
impl HttpPeer {
    async fn start(
        job: &ClaimResponse,
        resume: Value,
        seal_reply: Option<Value>,
        disconnect: bool,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = ApiClient::loopback(listener.local_addr().unwrap(), Uuid::new_v4());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let job = job.clone();
        let task = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                assert!(line.starts_with("POST "));
                let path = line.split_whitespace().nth(1).unwrap().to_owned();
                let mut length = 0;
                let mut key = None;
                let mut authenticated = false;
                loop {
                    line.clear();
                    reader.read_line(&mut line).await.unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let (name, value) = line.split_once(':').unwrap();
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse::<usize>().unwrap(),
                        "idempotency-key" => key = Some(value.trim().to_owned()),
                        "authorization" => authenticated = value.starts_with(" Bearer iga1."),
                        _ => {}
                    }
                }
                assert!(authenticated && length <= 1_048_576 && key.is_some());
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).await.unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                captured
                    .lock()
                    .unwrap()
                    .push((path.clone(), body.clone(), key));
                let response = if path.ends_with("/heartbeat") {
                    json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at})
                } else if path.ends_with("/resume") {
                    resume.clone()
                } else if path.ends_with("/inspect") {
                    json!({"date_action":"process","post_id":91,"shortcode":CODE,"terminal_for_job":false})
                } else if path.ends_with("/uploads/init") {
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
                    let descriptor: AssetDescriptor = serde_json::from_value(descriptor).unwrap();
                    descriptor.validate().unwrap();
                    assert_eq!(descriptor.kind, AssetKind::Video);
                    assert!(body["receipt_id"].is_null() && body["report_id"].is_null());
                    json!({"asset_id":102,"descriptor_sha256":muselens_core::base::canonical::sha256(&descriptor).unwrap(),
                        "disposition":"video_skipped","max_bytes":52428800,"upload_id":null,"upload_url":null})
                } else if path.ends_with("/seal") {
                    if disconnect {
                        break;
                    }
                    seal_reply.clone().unwrap_or_else(||json!({"post_id":91,"shortcode":CODE,"expected_assets":(["slides","absent"].iter().filter_map(|part|body[part].as_array()).map(Vec::len).sum::<usize>())}))
                } else {
                    panic!("Unexpected workflow API operation: {path}");
                };
                let bytes = serde_json::to_vec(&response).unwrap();
                let headers = format!(
                    "HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                reader
                    .get_mut()
                    .write_all(headers.as_bytes())
                    .await
                    .unwrap();
                reader.get_mut().write_all(&bytes).await.unwrap();
                if path.ends_with("/seal") {
                    break;
                }
            }
        });
        Self {
            client,
            requests,
            task,
        }
    }
    async fn finish(self) -> Vec<HttpObservation> {
        if !self.task.is_finished() {
            self.task.abort();
        }
        if let Err(error) = self.task.await {
            assert!(error.is_cancelled());
        }
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

struct NativePeer {
    pipe: Arc<NativePipe>,
    requests: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum NonfinalNext {
    #[default]
    Normal,
    Returns,
    MissingOnce,
    ChangesIdentity,
    ChangesKind,
}

#[derive(Default)]
struct BrowserFixture {
    initial_index: usize,
    interrupt_first_pass: bool,
    interrupt_after_reload: bool,
    change_final_after: Option<usize>,
    nonfinal_next: NonfinalNext,
    checkpoint_profile_pending: bool,
    checkpoint_navigation_refused: bool,
}

impl NativePeer {
    fn start(
        kinds: Vec<&'static str>,
        fixture: BrowserFixture,
        http_requests: Arc<Mutex<Vec<HttpObservation>>>,
    ) -> Self {
        use super::super::scripts;
        crate::waiting::wake::testing::count_turns();
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let task = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut line = String::new();
            let mut on_post = fixture.initial_index != 0;
            let mut canonical_document = false;
            let mut index = fixture.initial_index;
            let mut reloads = 0;
            let mut final_reads = 0;
            let mut entry_reads = 0;
            let mut nonfinal_reads = 0;
            let mut document_loaded = !fixture.checkpoint_profile_pending;
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let request: Value = serde_json::from_str(&line).unwrap();
                if request["type"] != "request" {
                    continue;
                }
                captured.lock().unwrap().push(request.clone());
                let value = match request["op"].as_str().unwrap() {
                    "begin" => "ready".to_owned(),
                    "close" => "closed".to_owned(),
                    "navigate" => {
                        if !document_loaded {
                            assert_eq!(
                                http_requests
                                    .lock()
                                    .unwrap()
                                    .iter()
                                    .filter(|(path, _, _)| path.ends_with("/resume"))
                                    .count(),
                                1,
                                "Load a document only after the first nonterminal resume"
                            );
                        }
                        assert_eq!(
                            request["args"]["url"],
                            format!("https://www.instagram.com/p/{CODE}/")
                        );
                        if fixture.checkpoint_navigation_refused {
                            let mut reply = serde_json::to_vec(&json!({"v":1,"type":"response",
                                "id":request["id"],"generation":request["generation"],
                                "ok":false,"code":"command_timeout"}))
                            .unwrap();
                            reply.push(b'\n');
                            reader.get_mut().write_all(&reply).await.unwrap();
                            continue;
                        }
                        document_loaded = true;
                        // A direct canonical-post acknowledgement now binds a
                        // fresh main-frame commit, even from the same old URL.
                        on_post = true;
                        canonical_document = true;
                        index = 0;
                        nonfinal_reads = 0;
                        "started".to_owned()
                    }
                    "reload" => {
                        assert!(on_post);
                        assert_eq!(
                            request["args"]["url"],
                            format!("https://www.instagram.com/p/{CODE}/")
                        );
                        index = 0;
                        canonical_document = true;
                        reloads += 1;
                        nonfinal_reads = 0;
                        "reload_scheduled".to_owned()
                    }
                    "evaluate" => {
                        let script = request["args"]["script"].as_str().unwrap();
                        assert!(
                            document_loaded || script == *scripts::STATUS,
                            "A cold checkpoint view may only report its status"
                        );
                        if script == *scripts::STATUS {
                            json!({"ready":"complete","origin":"https://www.instagram.com","path":if on_post{format!("/p/{CODE}/")}else{format!("/{PROFILE}/")},
                                "state":"ok","reason":"","asksAlone":false,"hasMain":true,"hasArticle":on_post,"visibility":"visible","bodyPresent":true,
                                "bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1000000}).to_string()
                        } else if script == scripts::grid(PROFILE).unwrap() {
                            let url = format!("https://www.instagram.com/p/{CODE}/");
                            json!({"kind":"grid","links":[url],"observations":[{"url":url,"pin_state":"unpinned","owner":PROFILE,"ownership":"exact_profile_grid"}],
                                "postObservationCount":1,"profilePostCount":1,"height":1000,"scrollY":0,"viewport":400,"maxScroll":600,"bottom":false}).to_string()
                        } else if script == scripts::anchor(PROFILE, CODE, false).unwrap() {
                            "found".to_owned()
                        } else if script == scripts::anchor(PROFILE, CODE, true).unwrap() {
                            on_post = true;
                            canonical_document = false;
                            "clicked".to_owned()
                        } else if script == scripts::publication(PROFILE, CODE).unwrap() {
                            json!({"kind":"publication","owners":[PROFILE],"candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]}).to_string()
                        } else if script == scripts::worklist_media(PROFILE, CODE).unwrap()
                            || script == scripts::media(PROFILE, CODE).unwrap()
                        {
                            assert!(
                                canonical_document,
                                "Entry must cross the canonical-document barrier"
                            );
                            let ownership_probe = entry_reads < 2;
                            entry_reads += 1;
                            if index == 2 && fixture.interrupt_first_pass && reloads == 0
                                || index == 1 && fixture.interrupt_after_reload && reloads == 1
                            {
                                json!({"kind":"loading","reason":"missing_media_identity"})
                                    .to_string()
                            } else {
                                let mut kind = kinds[index];
                                if !ownership_probe && index + 1 == kinds.len() {
                                    final_reads += 1;
                                }
                                let mut next = index + 1 < kinds.len()
                                    || fixture
                                        .change_final_after
                                        .is_some_and(|at| final_reads >= at);
                                let mut identity = format!("/fixture-{}", index + 1);
                                if index == 1 && fixture.nonfinal_next != NonfinalNext::Normal {
                                    nonfinal_reads += 1;
                                    next = matches!(
                                        fixture.nonfinal_next,
                                        NonfinalNext::Returns | NonfinalNext::ChangesIdentity
                                    ) && nonfinal_reads > 2;
                                    if fixture.nonfinal_next == NonfinalNext::ChangesKind
                                        && nonfinal_reads <= 2
                                    {
                                        kind = "video";
                                    }
                                    if next
                                        && fixture.nonfinal_next == NonfinalNext::ChangesIdentity
                                    {
                                        identity = "/different-owned-media".into();
                                    }
                                }
                                let mut value = json!({"kind":kind,"signature":json!({"v":2,"kind":kind,"strong":[identity],"fallback":[]}).to_string(),
                                    "owners":[PROFILE],"next":next,"nextCount":usize::from(next)});
                                if kind == "photo" {
                                    value["url"] = json!(format!(
                                        "https://cdn.example.test/fixture-{}",
                                        index + 1
                                    ));
                                }
                                value.to_string()
                            }
                        } else {
                            if index == 1 && fixture.nonfinal_next != NonfinalNext::Normal {
                                assert!(
                                    fixture.nonfinal_next == NonfinalNext::Returns
                                        && nonfinal_reads >= 4,
                                    "The contradictory slide must be stably confirmed before Next"
                                );
                            }
                            let signature=json!({"v":2,"kind":kinds[index],"strong":[format!("/fixture-{}",index+1)],"fallback":[]}).to_string();
                            assert_eq!(script, scripts::next(PROFILE, CODE, &signature).unwrap());
                            index += 1;
                            assert!(index < kinds.len());
                            "clicked".to_owned()
                        }
                    }
                    _ => panic!("Only browser requests are allowed; reuse cannot analyze a photo"),
                };
                let mut reply=serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":value})).unwrap();
                reply.push(b'\n');
                if reader.get_mut().write_all(&reply).await.is_err() {
                    break;
                }
            }
        });
        Self {
            pipe,
            requests,
            task,
        }
    }
    async fn finish(self) -> Vec<Value> {
        self.task.abort();
        if let Err(error) = self.task.await {
            assert!(error.is_cancelled());
        }
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

struct Execution {
    outcome: Result<PostOutcome>,
    requests: Vec<HttpObservation>,
    browser_requests: Vec<Value>,
    journal_path: std::path::PathBuf,
    _root: tempfile::TempDir,
}
async fn execute(
    kinds: Vec<&'static str>,
    accepted: &[usize],
    reply: Option<Value>,
    disconnect: bool,
    replay: bool,
    change_final_after: Option<usize>,
) -> Execution {
    execute_from_position(
        kinds,
        accepted,
        reply,
        disconnect,
        replay,
        change_final_after,
        0,
    )
    .await
}

async fn execute_from_position(
    kinds: Vec<&'static str>,
    accepted: &[usize],
    reply: Option<Value>,
    disconnect: bool,
    replay: bool,
    change_final_after: Option<usize>,
    initial_index: usize,
) -> Execution {
    let history = resume(&kinds, accepted);
    execute_with_history(
        kinds,
        history,
        reply,
        disconnect,
        u32::from(replay),
        BrowserFixture {
            initial_index,
            interrupt_first_pass: replay,
            change_final_after,
            ..Default::default()
        },
    )
    .await
}

async fn execute_with_history(
    kinds: Vec<&'static str>,
    history: Value,
    reply: Option<Value>,
    disconnect: bool,
    media_retries: u32,
    fixture: BrowserFixture,
) -> Execution {
    let root = private_root();
    let journal_path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(journal_path.clone()).unwrap());
    let job = claim(Uuid::new_v4());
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
    let peer = HttpPeer::start(&job, history, reply, disconnect).await;
    let mut lease = Lease::start(
        peer.client.clone(),
        job.clone(),
        journal.clone(),
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let checkpoint_profile_pending = fixture.checkpoint_profile_pending;
    let native = NativePeer::start(kinds, fixture, peer.requests.clone());
    let mut settings = Settings::fixture();
    settings.poll = 0.001;
    settings.media = 0.2;
    settings.media_retries = media_retries;
    let mut browser = Browser::begin(
        native.pipe.clone(),
        settings.clone(),
        lease.browser_cancellation(),
    )
    .await
    .unwrap();
    let downloader = media::Downloader::new().unwrap();
    let user_agent = tokio::sync::OnceCell::new_with(Some("owned-fixture".to_owned()));
    let work = Work {
        api: &peer.client,
        job: &job,
        journal: &journal,
        lease: &lease,
        pipe: &native.pipe,
        settings: &settings,
        downloader: &downloader,
        staging: root.path(),
        user_agent: &user_agent,
        checkpoint_profile: Cell::new(if checkpoint_profile_pending {
            CheckpointProfile::Pending
        } else {
            CheckpointProfile::Ready
        }),
    };
    let outcome = work.process(&mut browser, CODE).await;
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    drop(lease);
    drop(journal);
    let requests = peer.finish().await;
    let browser_requests = native.finish().await;
    Execution {
        outcome,
        requests,
        browser_requests,
        journal_path,
        _root: root,
    }
}

fn assert_sealed(execution: &Execution, kinds: &[&str], initializations: usize) {
    let seals = execution
        .requests
        .iter()
        .filter(|(path, _, _)| path.ends_with("/seal"))
        .collect::<Vec<_>>();
    assert_eq!(seals.len(), 1);
    let (_, body, key) = seals[0];
    let request = PostSealRequest::decode(body.clone()).unwrap();
    assert_eq!(request.slides.len(), kinds.len());
    for (offset, slide) in request.slides.iter().enumerate() {
        assert_eq!(slide.slide_index, offset as i64 + 1);
        assert_eq!(
            slide.stable_key,
            format!("instagram:{CODE}:{:04}", offset + 1)
        );
        assert_eq!(serde_json::to_value(slide.kind).unwrap(), kinds[offset]);
    }
    assert!(key.is_some());
    assert_eq!(
        execution
            .requests
            .iter()
            .filter(|(path, _, _)| path.ends_with("/uploads/init"))
            .count(),
        initializations
    );
    assert!(
        execution
            .requests
            .iter()
            .all(|(path, _, _)| !path.contains("/assets/") && !path.contains("/content"))
    );
    assert!(
        execution
            .browser_requests
            .iter()
            .all(|request| request["op"] != "analyze_image")
    );
    assert!(
        Journal::open(execution.journal_path.clone())
            .unwrap()
            .state()
            .unwrap()
            .records
            .is_empty()
    );
}

#[tokio::test]
async fn accepted_photo_and_video_carousels_declare_current_job_closure_without_transfers() {
    for kinds in [
        vec!["photo"],
        vec!["photo", "photo"],
        vec!["photo", "video"],
        vec!["video"],
    ] {
        let accepted = (1..=kinds.len()).collect::<Vec<_>>();
        let execution = execute(kinds.clone(), &accepted, None, false, false, None).await;
        assert_eq!(
            execution.outcome.as_ref().unwrap().reused,
            kinds.len() as u64
        );
        assert_eq!(execution.outcome.as_ref().unwrap().uploaded, 0);
        assert_sealed(&execution, &kinds, 0);
    }
}

#[tokio::test]
async fn mixed_new_video_and_reused_photo_converge_on_one_final_seal() {
    for (kinds, accepted) in [
        // The server lists every record without a gap.
        (vec!["photo", "photo", "video"], vec![1, 2]),
        (vec!["photo", "video"], vec![1]),
        (vec!["video"], vec![]),
    ] {
        let execution = execute(kinds.clone(), &accepted, None, false, false, None).await;
        let result = execution.outcome.as_ref().unwrap();
        assert_eq!(result.videos, 1);
        assert_eq!(result.reused, accepted.len() as u64);
        assert_eq!(result.uploaded, 0);
        assert_sealed(&execution, &kinds, 1);
    }
}

#[tokio::test]
async fn cold_checkpoint_opens_its_first_unfinished_post_directly() {
    let kinds = vec!["video"];
    let history = resume(&kinds, &[1]);
    let execution = execute_with_history(
        kinds.clone(),
        history,
        None,
        false,
        0,
        BrowserFixture {
            checkpoint_profile_pending: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(execution.outcome.as_ref().unwrap().reused, 1);
    assert_sealed(&execution, &kinds, 0);
    assert_eq!(execution.browser_requests[1]["op"], "evaluate");
    assert_eq!(execution.browser_requests[2]["op"], "navigate");
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .filter(|request| request["op"] == "navigate")
            .map(|request| request["args"]["url"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [format!("https://www.instagram.com/p/{CODE}/")]
    );
    assert!(execution.browser_requests.iter().all(|request| {
        request["args"]["script"] != super::super::scripts::grid(PROFILE).unwrap()
    }));
}

#[tokio::test]
async fn cold_checkpoint_does_not_replay_an_unacknowledged_post_load() {
    let kinds = vec!["video"];
    let history = resume(&kinds, &[1]);
    let execution = execute_with_history(
        kinds,
        history,
        None,
        false,
        0,
        BrowserFixture {
            checkpoint_profile_pending: true,
            checkpoint_navigation_refused: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        execution.outcome.as_ref().err().unwrap().kind,
        Kind::PipeTimeout
    );
    // Only the page status is read after the refused load.
    let refused = execution
        .browser_requests
        .iter()
        .position(|request| request["op"] == "navigate")
        .unwrap();
    assert!(
        execution.browser_requests[refused..]
            .iter()
            .all(|request| request["op"] != "evaluate"
                || request["args"]["script"] == *super::super::scripts::STATUS)
    );
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .filter(|request| request["op"] != "evaluate")
            .map(|request| request["op"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["begin", "navigate", "close"]
    );
    assert_eq!(
        execution
            .requests
            .iter()
            .filter(|(path, _, _)| path.ends_with("/resume"))
            .count(),
        1
    );
    assert!(
        execution
            .requests
            .iter()
            .all(|(path, _, _)| !path.ends_with("/inspect") && !path.ends_with("/seal"))
    );
}

#[tokio::test]
async fn retained_later_slide_is_restarted_before_any_ordinal_reuse_or_seal() {
    let kinds = vec!["photo", "photo", "photo"];
    // The old same-post document still shows a later slide. The acknowledged
    // fresh direct commit must reset it before the first media observation.
    let execution =
        execute_from_position(kinds.clone(), &[1, 2, 3], None, false, false, None, 2).await;
    assert_eq!(execution.outcome.as_ref().unwrap().reused, 3);
    assert_sealed(&execution, &kinds, 0);
    let navigated = execution
        .browser_requests
        .iter()
        .position(|request| request["op"] == "navigate")
        .unwrap();
    let observed = execution
        .browser_requests
        .iter()
        .position(|request| {
            request["op"] == "evaluate"
                && request["args"]["script"]
                    == super::super::scripts::worklist_media(PROFILE, CODE).unwrap()
        })
        .unwrap();
    assert!(navigated < observed);
    assert_eq!(next_requests(&execution, "photo", 1), 1);
    assert!(execution.browser_requests.iter().all(|request| {
        request["op"] != "evaluate"
            || (request["args"]["script"] != super::super::scripts::grid(PROFILE).unwrap()
                && request["args"]["script"]
                    != super::super::scripts::association(PROFILE, CODE).unwrap())
    }));
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .filter(|request| request["op"] == "reload")
            .count(),
        0
    );
}

#[tokio::test]
async fn fresh_page_replay_resets_observation_vector_before_sealing() {
    let kinds = vec!["photo", "photo", "photo"];
    let execution = execute(kinds.clone(), &[1, 2, 3], None, false, true, None).await;
    assert_eq!(execution.outcome.as_ref().unwrap().reused, 3);
    assert_sealed(&execution, &kinds, 0);
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .filter(|request| request["op"] == "reload")
            .count(),
        1
    );
    assert_eq!(
        execution
            .requests
            .iter()
            .filter(|(path, _, _)| path.ends_with("/resume"))
            .count(),
        3
    );
}

fn closed_history(kinds: &[&str]) -> Value {
    let ordinals = (1..=kinds.len()).collect::<Vec<_>>();
    let mut history = resume(kinds, &ordinals);
    history["carousel_complete"] = json!(true);
    history["expected_assets"] = json!(kinds.len());
    history
}

fn next_requests(execution: &Execution, kind: &str, index: usize) -> usize {
    let signature =
        json!({"v":2,"kind":kind,"strong":[format!("/fixture-{index}")],"fallback":[]}).to_string();
    let script = super::super::scripts::next(PROFILE, CODE, &signature).unwrap();
    execution
        .browser_requests
        .iter()
        .filter(|request| request["op"] == "evaluate" && request["args"]["script"] == script)
        .count()
}

fn assert_no_media_or_seal(execution: &Execution) {
    assert!(execution.requests.iter().all(|(path, _, _)| {
        path.ends_with("/heartbeat") || path.ends_with("/resume") || path.ends_with("/inspect")
    }));
    assert!(
        execution
            .browser_requests
            .iter()
            .all(|request| request["op"] != "analyze_image")
    );
    assert!(
        Journal::open(execution.journal_path.clone())
            .unwrap()
            .state()
            .unwrap()
            .records
            .is_empty()
    );
}

#[tokio::test]
async fn known_nonfinal_next_reappears_on_same_media_and_seals_actual_traversal() {
    let kinds = vec!["photo", "photo", "photo"];
    let execution = execute_with_history(
        kinds.clone(),
        closed_history(&kinds),
        None,
        false,
        1,
        BrowserFixture {
            nonfinal_next: NonfinalNext::Returns,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(execution.outcome.as_ref().unwrap().reused, 3);
    assert_eq!(execution.outcome.as_ref().unwrap().uploaded, 0);
    assert_eq!(next_requests(&execution, "photo", 1), 1);
    assert_eq!(next_requests(&execution, "photo", 2), 1);
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .filter(|request| request["op"] == "reload")
            .count(),
        0
    );
    assert_sealed(&execution, &kinds, 0);
}

/// A post of three photos whose page ends after the second one, every time.
#[tokio::test]
async fn a_removed_slide_is_told_only_after_a_second_page_ends_there_too() {
    let mut history = closed_history(&["photo", "photo", "photo"]);
    for (index, name) in ["fixture-1", "removed", "fixture-2"].iter().enumerate() {
        history["slides"][index]["source_path"] = json!(format!("/v/{name}"));
    }
    let execution = execute_with_history(
        vec!["photo", "photo"],
        history,
        None,
        false,
        0,
        BrowserFixture::default(),
    )
    .await;
    assert_eq!(execution.outcome.as_ref().unwrap().reused, 2);
    assert_eq!(execution.outcome.as_ref().unwrap().uploaded, 0);
    assert_eq!(reloads(&execution), 1);
    let seals: Vec<_> = execution
        .requests
        .iter()
        .filter(|(path, _, _)| path.ends_with("/seal"))
        .collect();
    assert_eq!(seals.len(), 1);
    let sealed = PostSealRequest::decode(seals[0].1.clone()).unwrap();
    let there: Vec<_> = sealed
        .slides
        .iter()
        .map(|slide| slide.slide_index)
        .collect();
    assert_eq!((there, sealed.absent), (vec![1, 3], Some(vec![2])));
}

#[tokio::test]
async fn a_page_that_ends_early_only_once_takes_nothing_and_is_read_again() {
    let kinds = vec!["photo", "photo", "photo"];
    let mut history = closed_history(&kinds);
    // An unguarded end would fetch this photo.
    history["slides"][1]["state"] = json!("redeclare");
    let execution = execute_with_history(
        kinds,
        history,
        None,
        false,
        0,
        BrowserFixture {
            nonfinal_next: NonfinalNext::MissingOnce,
            interrupt_after_reload: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(execution.outcome.as_ref().err().unwrap().kind, Kind::Media);
    assert_eq!(reloads(&execution), 1);
    assert_no_media_or_seal(&execution);
}

fn reloads(execution: &Execution) -> usize {
    let requests = execution.browser_requests.iter();
    requests.filter(|request| request["op"] == "reload").count()
}

#[tokio::test]
async fn a_wrong_key_or_another_photo_stops_the_post_before_anything_is_taken() {
    for wrong_key in [true, false] {
        let kinds = vec!["photo", "photo", "photo"];
        let mut history = closed_history(&kinds);
        if wrong_key {
            history["slides"][1]["stable_key"] = json!(format!("instagram:{CODE}:9999"));
        }
        let execution = execute_with_history(
            kinds,
            history,
            None,
            false,
            u32::from(wrong_key),
            BrowserFixture {
                nonfinal_next: if wrong_key {
                    NonfinalNext::Returns
                } else {
                    NonfinalNext::ChangesIdentity
                },
                ..Default::default()
            },
        )
        .await;
        let error = execution.outcome.as_ref().err().unwrap();
        if wrong_key {
            assert_eq!(error.kind, Kind::Validation);
            assert!(error.diagnostic().contains("reason=ordinal_key"));
            assert!(recoverable(error).is_none());
        } else {
            assert_eq!(error.kind, Kind::Media);
        }
        assert_eq!(reloads(&execution), 0);
        assert_eq!(
            next_requests(&execution, "photo", 1),
            usize::from(!wrong_key)
        );
        assert_eq!(next_requests(&execution, "photo", 2), 0);
        assert_no_media_or_seal(&execution);
    }
}

#[tokio::test]
async fn known_nonfinal_next_revalidates_stale_lookahead_kind_before_deferral() {
    let kinds = vec!["photo", "photo", "photo"];
    let mut history = closed_history(&kinds);
    history["slides"][1]["state"] = json!("redeclare");
    let execution = execute_with_history(
        kinds,
        history,
        None,
        false,
        0,
        BrowserFixture {
            nonfinal_next: NonfinalNext::ChangesKind,
            ..Default::default()
        },
    )
    .await;
    let error = execution.outcome.as_ref().err().unwrap();
    assert_eq!(error.kind, Kind::Media);
    assert_eq!(
        recoverable(error),
        Some(("carousel", "carousel_incomplete"))
    );
    let first_signature =
        json!({"v":2,"kind":"photo","strong":["/fixture-1"],"fallback":[]}).to_string();
    let advance = super::super::scripts::next(PROFILE, CODE, &first_signature).unwrap();
    let media = super::super::scripts::media(PROFILE, CODE).unwrap();
    assert_eq!(
        execution
            .browser_requests
            .iter()
            .skip_while(|request| request["args"]["script"] != advance)
            .skip(1)
            .filter(|request| request["args"]["script"] == media)
            .count(),
        4,
        "Two lookahead samples and two fresh samples must precede the refusal"
    );
    assert_eq!(next_requests(&execution, "photo", 1), 1);
    assert_eq!(next_requests(&execution, "photo", 2), 0);
    assert_eq!(next_requests(&execution, "video", 2), 0);
    assert!(
        execution
            .browser_requests
            .iter()
            .all(|request| request["op"] != "reload")
    );
    assert_no_media_or_seal(&execution);
}

#[tokio::test]
async fn changed_final_no_next_observation_cannot_seal() {
    let execution = execute(vec!["photo"], &[1], None, false, false, Some(3)).await;
    assert_eq!(execution.outcome.err().unwrap().kind, Kind::Media);
    assert!(
        !execution
            .requests
            .iter()
            .any(|(path, _, _)| path.ends_with("/seal"))
    );
}

#[tokio::test]
async fn final_change_after_new_video_ingestion_cannot_seal() {
    // Initial and pre-initialization reads are valid. The final observation
    // changes only when the common post-ingestion proof begins.
    let execution = execute(vec!["video"], &[], None, false, false, Some(5)).await;
    assert_eq!(execution.outcome.err().unwrap().kind, Kind::Media);
    assert_eq!(
        execution
            .requests
            .iter()
            .filter(|(path, _, _)| path.ends_with("/uploads/init"))
            .count(),
        1
    );
    assert!(
        !execution
            .requests
            .iter()
            .any(|(path, _, _)| path.ends_with("/seal"))
    );
}

#[tokio::test]
async fn malformed_or_misbound_seal_ack_keeps_the_exact_durable_receipt() {
    for response in [
        json!({"post_id":92,"shortcode":CODE,"expected_assets":1}),
        json!({"post_id":91,"shortcode":"WrongPost","expected_assets":1}),
        json!({"post_id":91,"shortcode":CODE,"expected_assets":2}),
        json!({"post_id":91,"shortcode":CODE,"expected_assets":0}),
    ] {
        let execution = execute(vec!["photo"], &[1], Some(response), false, false, None).await;
        assert_eq!(execution.outcome.err().unwrap().kind, Kind::Protocol);
        let state = Journal::open(execution.journal_path)
            .unwrap()
            .state()
            .unwrap();
        assert_eq!(state.records.len(), 1);
        assert_eq!(state.records[0].operation, "post.seal");
        let (path, body, key) = execution.requests.last().unwrap();
        assert!(path.ends_with("/seal"));
        let receipt = envelope(
            state.campaign.unwrap().job.unwrap().job_id,
            Some(CODE),
            None,
            body,
        )
        .unwrap();
        assert_eq!(
            state.records[0].request_sha256,
            crate::records::journal::digest("post.seal", &receipt).unwrap()
        );
        assert_eq!(
            key.as_deref(),
            Some(state.records[0].request_id.to_string().as_str())
        );
    }
}

#[tokio::test]
async fn lost_seal_ack_survives_reopen_without_fabricating_success() {
    let execution = execute(vec!["photo"], &[1], None, true, false, None).await;
    assert_eq!(execution.outcome.err().unwrap().kind, Kind::Transport);
    let journal = Journal::open(execution.journal_path).unwrap();
    let state = journal.state().unwrap();
    assert_eq!(state.records.len(), 1);
    assert_eq!(state.records[0].operation, "post.seal");
    let (_, body, key) = execution.requests.last().unwrap();
    let receipt = envelope(
        state
            .campaign
            .as_ref()
            .unwrap()
            .job
            .as_ref()
            .unwrap()
            .job_id,
        Some(CODE),
        None,
        body,
    )
    .unwrap();
    assert_eq!(
        journal
            .bound_key(
                state.records[0].run_identity,
                "post.seal",
                &receipt,
                state.records[0].response_binding.as_ref()
            )
            .unwrap(),
        state.records[0].request_id
    );
    assert_eq!(
        key.as_deref(),
        Some(state.records[0].request_id.to_string().as_str())
    );
}
