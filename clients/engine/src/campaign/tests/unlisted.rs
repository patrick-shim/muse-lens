//! What is done when no more of a list may be read: a post that is only found through it, and a
//! list of which nothing was seen yet.
use super::*;
use crate::instagram::browser::scripts;

const PROFILE: &str = "fixture_profile";

/// Instagram opens another page for `Linked` and `Shared`. The list shows `Shared`, whose two names
/// prove nothing. The photos of the other posts never come.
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
                if url.ends_with("/p/Linked/") || url.ends_with("/p/Shared/") {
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
            "evaluate" if script == scripts::grid(PROFILE).unwrap() => {
                Ok(json!({"kind":"grid","links":[],"observations":[],"unresolvedMembers":[],
                "coverageIncomplete":false,"postObservationCount":0,"profilePostCount":null,
                "height":2000,"scrollY":0,"viewport":800,"maxScroll":1200,"bottom":false})
                .to_string())
            }
            "evaluate" if script == scripts::anchor(PROFILE, "Shared", false).unwrap() => {
                Ok("found".to_owned())
            }
            "evaluate" if script == scripts::anchor(PROFILE, "Shared", true).unwrap() => {
                path = "/p/Shared/".to_owned();
                Ok("clicked".to_owned())
            }
            "evaluate"
                if scripts::publication(PROFILE, code, true)
                    .is_ok_and(|own| own == script) =>
            {
                Ok(json!({"kind":"loading","reason":"owner_conflict"}).to_string())
            }
            "evaluate"
                if scripts::ownership_check(PROFILE, code).is_ok_and(|own| own == script) =>
            {
                Ok("unavailable".to_owned())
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
    others_go_on(false, &["Linked", "Unavailable"]).await;
}

/// It was the first one that each new run opened, and each time for nothing.
#[tokio::test]
async fn a_post_that_an_earlier_run_left_comes_after_the_new_ones() {
    others_go_on(false, &["Linked", "Linked2", "Unavailable"]).await;
}

/// The page that shows nothing may only have come after one that broke down.
#[tokio::test]
async fn a_post_without_photos_is_not_passed_over_after_a_page_broke_down() {
    others_go_on(true, &["Linked", "Unavailable"]).await;
}

/// The list led to it, and its page was refused. The next run opens it after the new ones.
#[tokio::test]
async fn a_post_that_was_refused_behind_the_list_comes_last_the_next_time() {
    let shown = ["Shared", "Unavailable"];
    let settled = |id: i64, code: &str| {
        json!({"post_id":id,"shortcode":code,"canonical_url":format!("https://www.instagram.com/p/{code}/"),
            "discovery_position":id,"membership_state":"verified","acquisition_skipped":true,
            "skip_stage":"publication","skip_reason":"publication_unavailable"})
    };
    let went = go_through(&shown, 10, false, |job| {
        let mut replies = ended(job, 1, "Shared", "acquisition_skipped");
        replies.extend(ended(job, 2, "Unavailable", "acquisition_skipped"));
        replies.push(Reply::Json(
            200,
            json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":2,"history_terminal_count":0,"ownership_skipped_count":0,
                "coverage_closed":true,"unresolved_count":0,"next_after_post_id":null,
                "acquisition_skipped_count":2,
                "posts":[settled(1, "Shared"), settled(2, "Unavailable")]}),
        ));
        replies
    })
    .await;
    went.result.unwrap();
    let skips = went.asked.iter().filter(|a| a.path.ends_with("/skip"));
    let reasons = skips.map(|a| a.body["reason"].as_str().unwrap());
    assert_eq!(
        reasons.collect::<Vec<_>>(),
        ["publication_unavailable", "carousel_incomplete"]
    );
    // The other one has an address, and keeps its place.
    assert_eq!(went.only_in_list, BTreeSet::from(["Shared".to_owned()]));
}

fn begun(id: i64, code: &str) -> Reply {
    Reply::Json(
        200,
        json!({"shortcode":code,"post_id":id,"carousel_complete":false,"date_action":"process",
            "expected_assets":null,"terminal_for_job":false,"slides":[]}),
    )
}
fn ended(job: &ClaimResponse, id: i64, code: &str, state: &str) -> Vec<Reply> {
    vec![
        begun(id, code),
        Reply::Json(200, json!({"post_id":id,"shortcode":code,"state":state})),
        Reply::Json(
            200,
            json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running",
            "browser_sealed":false,"terminal":false,
            "processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}}),
        ),
    ]
}

async fn others_go_on(lost: bool, shown: &[&str]) {
    // With a third post an earlier run has met the limit already, with both that need the list.
    let again = shown.len() > 2;
    let went = go_through(shown, 0, lost, |job| {
        let state = if lost {
            "deferred_error"
        } else {
            "acquisition_skipped"
        };
        let mut replies = ended(job, 2, "Unavailable", state);
        replies.insert(if again { replies.len() } else { 0 }, begun(1, "Linked"));
        replies
    })
    .await;
    // The job is given back until a list may be read again.
    let rest = went.result.unwrap_err();
    assert!(rest.is_list_limit(), "{rest:?}");
    assert!(rest.hold().unwrap().seconds.unwrap() > 0);
    let looked = went.looked;
    assert_eq!(looked.row.failed, u32::from(lost));
    let later = looked.posts.values().filter(|post| post.deferred).count();
    assert_eq!((looked.posts.len(), later), (lost as usize, lost as usize));
    let left = shown.iter().filter(|code| looked.unlisted.has(code));
    assert_eq!(left.count(), shown.len() - 1);
    assert!(went.only_in_list.contains("Linked"));
    let mut opened = [
        "https://www.instagram.com/p/Linked/",
        "https://www.instagram.com/p/Unavailable/",
    ];
    if again {
        opened.reverse();
    }
    assert_eq!(went.opened, opened);
    // Nothing was written down about the post that waits.
    let told = |route| {
        went.asked
            .iter()
            .filter(|a| a.path.ends_with(route))
            .count()
    };
    assert_eq!(
        (told("/skip"), told("/defer")),
        if lost { (0, 1) } else { (1, 0) }
    );
}

pub(super) struct Went {
    pub(super) result: Result<()>,
    pub(super) looked: Looked,
    only_in_list: BTreeSet<String>,
    pub(super) opened: Vec<String>,
    pub(super) asked: Vec<crate::test_http::Observation>,
    /// The posts that are done, of all of them, as the window counts them at the end.
    pub(super) counted: Option<(u64, u64)>,
}
/// Works on these posts, while so many lists may still be read.
async fn go_through(
    shown: &[&str],
    lists: usize,
    lost: bool,
    replies: impl FnOnce(&ClaimResponse) -> Vec<Reply>,
) -> Went {
    go_through_on(job(Uuid::new_v4()), (shown, &[], &[]), lists, lost, replies).await
}
/// The same for this job, of whose posts an earlier run took some. Then more of the list is read,
/// which shows the later ones, and the work goes on with them.
pub(super) async fn go_through_on(
    job: ClaimResponse,
    (shown, finished, later): (&[&str], &[String], &[&str]),
    lists: usize,
    lost: bool,
    replies: impl FnOnce(&ClaimResponse) -> Vec<Reply>,
) -> Went {
    let root = private_fixture();
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    if shown.len() > 2 {
        journal.keep_only_in_list("Linked").unwrap();
        journal.keep_only_in_list("Linked2").unwrap();
    }
    let models = runtime().readiness.model_manifest;
    journal
        .begin(job.campaign_id, Some(PROFILE.into()), &models)
        .unwrap();
    let lease_ends = job.lease_expires_at.utc();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, lease_ends)
        .unwrap();
    let lease = Reply::Json(
        200,
        json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
    );
    let replies = [vec![lease], replies(&job)].into_iter().flatten().collect();
    let peer = Peer::start(replies, Uuid::new_v4()).await;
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
    let pace = fixture.lists_left(lists).await;
    let mut settings = Settings::fixture();
    settings.media = 0.005;
    settings.poll = 0.001;
    settings.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let mut runner = checkpointed_runner(peer.client.clone(), journal);
    runner.pipe = pipe;
    runner.pace = pace;
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    let scope = |total: usize| Update::Scope {
        total: total as i64,
        history: 0,
        coverage_closed: true,
        unresolved_count: 0,
        ownership_skipped: &[],
        acquisition_skipped: &[],
        finished,
    };
    runner.pipe.progress(scope(shown.len())).await.unwrap();
    let mut discovered = discovery::Discovery {
        shortcodes: shown.iter().map(|&code| code.into()).collect(),
        membership_skip_candidates: Vec::new(),
        ownership_skipped: Vec::new(),
        acquisition_skipped: Vec::new(),
        finished: finished.to_vec(),
        scope_total: shown.len() as i64,
        shown_total: 0,
        history_terminal: 0,
        coverage_closed: true,
        unresolved_count: 0,
        reached_end: true,
        left: false,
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
    let mut result = runner
        .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
        .await;
    if result.is_ok() && !later.is_empty() {
        let more = later.iter().map(|&code| code.to_owned());
        discovered.shortcodes.extend(more);
        discovered.scope_total = discovered.shortcodes.len() as i64;
        let all = scope(discovered.shortcodes.len());
        runner.pipe.progress(all).await.unwrap();
        result = runner
            .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
            .await;
    }
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    let opened = native.await.unwrap();
    let asked = peer.finish().await;
    crate::pace::permits::tests::unpaced();
    Went {
        result,
        looked,
        only_in_list: runner.journal.only_in_list(),
        opened,
        asked,
        counted: runner.pipe.posts().await,
    }
}

/// The server has no list of this run, and says so with a conflict. That is no fault of the work.
#[tokio::test]
async fn a_list_that_may_not_even_begin_waits_for_its_day() {
    let root = private_fixture();
    let mut job = job(Uuid::new_v4());
    job.job_type = serde_json::from_value(json!("sync")).unwrap();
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
