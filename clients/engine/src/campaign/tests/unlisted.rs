//! What is done when no more of a list may be read: a post that is only found through it, and a
//! list of which nothing was seen yet.
use super::*;
use crate::instagram::browser::scripts;

const PROFILE: &str = "fixture_profile";

/// Instagram opens another page for `Linked`. The photos of the other posts never come.
async fn page(native: std::os::unix::net::UnixStream, lost: bool) -> Vec<String> {
    native.set_nonblocking(true).unwrap();
    let mut read = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
    let mut path = "/explore/".to_owned();
    let mut opened = Vec::new();
    loop {
        let mut line = String::new();
        if read.read_line(&mut line).await.unwrap() == 0 {
            return opened;
        }
        let frame: Value = serde_json::from_str(&line).unwrap();
        if frame["type"] != "request" {
            continue;
        }
        let op = frame["op"].as_str().unwrap();
        let script = frame["args"]["script"].as_str().unwrap_or_default();
        let code = path.trim_start_matches("/p/").trim_end_matches('/');
        let result = match op {
            "begin" => Ok("ready".to_owned()),
            "close" => Ok("closed".to_owned()),
            "navigate" => {
                let url = frame["args"]["url"].as_str().unwrap();
                opened.push(url.to_owned());
                if url.ends_with("/p/Linked/") {
                    Err("post_route_refused")
                } else {
                    path = url
                        .trim_start_matches("https://www.instagram.com")
                        .to_owned();
                    Ok("started".to_owned())
                }
            }
            "evaluate" if script == *scripts::STATUS => Ok(json!({"ready":"complete",
                "origin":"https://www.instagram.com","path":path,"state":"ok","reason":"",
                "asksAlone":false,"hasMain":true,"hasArticle":true,"visibility":"hidden","bodyPresent":true,
                "bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,
                "resourceCount":4,"htmlLength":1000})
            .to_string()),
            "evaluate" if scripts::worklist_media(PROFILE, code).is_ok_and(|own| own == script) => {
                Ok(json!({"kind":"loading","reason":"native_media_unavailable",
                    "diagnostic":{"stage":"active_scope","reason":"media_not_ready"}})
                .to_string())
            }
            "evaluate" if scripts::prepare_media(PROFILE, code).is_ok_and(|own| own == script) => {
                Ok("missing".to_owned())
            }
            "evaluate" if script.contains("responseStatus") => Ok("200".to_owned()),
            "pace_facts" => Ok(json!({"v":1,"session":Uuid::from_u128(1),"login":null,
                "requests":1,"by_hand":0,"slow_down":null,"page_lost":lost})
            .to_string()),
            _ => panic!("unexpected {op}: {script}"),
        };
        let mut reply = json!({"v":1,"type":"response","id":frame["id"],
            "generation":frame["generation"],"ok":result.is_ok()});
        match result {
            Ok(result) => reply["result"] = json!(result),
            Err(code) => reply["code"] = json!(code),
        }
        read.get_mut()
            .write_all(format!("{reply}\n").as_bytes())
            .await
            .unwrap();
        if op == "close" {
            return opened;
        }
    }
}

#[tokio::test]
async fn a_post_that_needs_the_list_does_not_hold_up_the_others() {
    others_go_on(false).await;
}

/// The page that shows nothing may only have come after one that broke down.
#[tokio::test]
async fn a_post_without_photos_is_not_passed_over_after_a_page_broke_down() {
    others_go_on(true).await;
}

async fn others_go_on(lost: bool) {
    let root = private_fixture();
    let mut job = job(Uuid::new_v4());
    job.post_skip_contract = Some(1);
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    let models = runtime().readiness.model_manifest;
    journal
        .begin(job.campaign_id, Some(PROFILE.into()), &models)
        .unwrap();
    let lease_ends = job.lease_expires_at.utc();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, lease_ends)
        .unwrap();
    let work = |id: i64, code: &str| {
        Reply::Json(
            200,
            json!({"shortcode":code,"post_id":id,"carousel_complete":false,"date_action":"process",
            "expected_assets":null,"terminal_for_job":false,"slides":[]}),
        )
    };
    let peer = Peer::start(
        vec![
            Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            ),
            work(1, "Linked"),
            work(2, "Unavailable"),
            Reply::Json(
                200,
                json!({"post_id":2,"shortcode":"Unavailable",
                    "state":if lost { "deferred_error" } else { "acquisition_skipped" }}),
            ),
            Reply::Json(
                200,
                json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running",
                "browser_sealed":false,"terminal":false,
                "processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}}),
            ),
        ],
        Uuid::new_v4(),
    )
    .await;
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
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    let pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let native = tokio::spawn(page(native, lost));

    let fixture = crate::pace::permits::tests::Fixture::new();
    let pace = fixture.lists_left(0).await;
    let mut settings = Settings::fixture();
    settings.media = 0.005;
    settings.poll = 0.001;
    settings.post_delay = 0.001;
    settings.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let mut runner = checkpointed_runner(peer.client.clone(), journal);
    runner.pipe = pipe;
    runner.pace = pace;
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    let scope = Update::Scope {
        total: 2,
        history: 0,
        coverage_closed: true,
        unresolved_count: 0,
        ownership_skipped: &[],
        acquisition_skipped: &[],
    };
    runner.pipe.progress(scope).await.unwrap();
    let mut discovered = discovery::Discovery {
        shortcodes: vec!["Linked".into(), "Unavailable".into()],
        ownership_skip_candidates: Vec::new(),
        membership_skip_candidates: Vec::new(),
        ownership_skipped: Vec::new(),
        acquisition_skipped: Vec::new(),
        scope_total: 2,
        shown_total: 0,
        history_terminal: 0,
        coverage_closed: true,
        unresolved_count: 0,
        reached_end: true,
        passes: Vec::new(),
    };
    let downloader = media::Downloader::new().unwrap();
    let user_agent = OnceCell::new();
    let work = Work {
        api: &runner.api,
        job: &job,
        journal: &runner.journal,
        lease: &lease,
        pipe: &runner.pipe,
        settings: &settings,
        downloader: &downloader,
        staging: root.path(),
        user_agent: &user_agent,
        checkpoint_profile: Cell::new(CheckpointProfile::Ready),
    };
    let mut looked = Looked::default();
    // The job is given back until a list may be read again.
    let rest = runner
        .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
        .await
        .unwrap_err();
    assert!(rest.is_list_limit(), "{rest:?}");
    assert!(rest.hold().unwrap().seconds.unwrap() > 0);
    assert_eq!(looked.row.failed, u32::from(lost));
    let later = looked.posts.values().filter(|post| post.deferred).count();
    assert_eq!((looked.posts.len(), later), (lost as usize, lost as usize));
    assert!(looked.unlisted.has("Linked"));
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    assert_eq!(
        native.await.unwrap(),
        [
            "https://www.instagram.com/p/Linked/",
            "https://www.instagram.com/p/Unavailable/"
        ]
    );
    // Nothing was written down about the post that waits.
    let asked = peer.finish().await;
    let told = |route| asked.iter().filter(|a| a.path.ends_with(route)).count();
    assert_eq!(
        (told("/skip"), told("/defer")),
        if lost { (0, 1) } else { (1, 0) }
    );
    crate::pace::permits::tests::unpaced();
}

/// The server has no list of this run, and says so with a conflict. That is no fault of the work.
#[tokio::test]
async fn a_list_that_may_not_even_begin_waits_for_its_day() {
    let root = private_fixture();
    let mut job = job(Uuid::new_v4());
    job.job_type = serde_json::from_value(json!("sync")).unwrap();
    job.open_list_contract = Some(1);
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    let models = runtime().readiness.model_manifest;
    journal
        .begin(job.campaign_id, Some(PROFILE.into()), &models)
        .unwrap();
    let lease_ends = job.lease_expires_at.utc();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, lease_ends)
        .unwrap();
    let peer = Peer::start(
        vec![
            Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            ),
            Reply::Json(
                409,
                json!({"code":"conflict","message":"A worklist requires accepted discovery."}),
            ),
        ],
        Uuid::new_v4(),
    )
    .await;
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
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    let pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let native = tokio::spawn(page(native, false));
    let fixture = crate::pace::permits::tests::Fixture::new();
    let pace = fixture.lists_left(0).await;
    let mut settings = Settings::fixture();
    settings.poll = 0.001;
    settings.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let mut runner = checkpointed_runner(peer.client.clone(), journal);
    runner.pipe = pipe;
    runner.pace = pace;
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    let downloader = media::Downloader::new().unwrap();
    let user_agent = OnceCell::new();
    let work = Work {
        api: &runner.api,
        job: &job,
        journal: &runner.journal,
        lease: &lease,
        pipe: &runner.pipe,
        settings: &settings,
        downloader: &downloader,
        staging: root.path(),
        user_agent: &user_agent,
        checkpoint_profile: Cell::new(CheckpointProfile::Ready),
    };
    let mut looked = Looked::default();
    let read = runner
        .read_list(&mut browser, &work, None, &mut looked)
        .await;
    let rest = read.err().unwrap();
    assert!(rest.is_list_limit(), "{rest:?}");
    assert!(rest.hold().unwrap().seconds.unwrap() > 0);
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    assert!(native.await.unwrap().is_empty(), "Instagram was asked");
    let asked = peer.finish().await;
    assert!(asked.last().unwrap().path.ends_with("/worklist"));
    crate::pace::permits::tests::unpaced();
}
