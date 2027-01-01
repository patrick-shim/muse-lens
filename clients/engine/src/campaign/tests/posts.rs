//! From the list of posts to the last of them.
use super::*;

#[tokio::test]
async fn finite_scope_open_coverage_cannot_seal_even_after_verified_work() {
    let root = private_fixture();
    let job = job(Uuid::new_v4());
    let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let peer = Peer::start(
        vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    let mut lease = Lease::start(
        peer.client.clone(),
        job.clone(),
        journal,
        runner.cancel.clone(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let discovered = discovery::Discovery {
        shortcodes: vec!["Verified".into()],
        membership_skip_candidates: Vec::new(),
        ownership_skipped: Vec::new(),
        acquisition_skipped: Vec::new(),
        finished: Vec::new(),
        reached_end: true,
        left: false,
        scope_total: 1,
        shown_total: 0,
        history_terminal: 0,
        coverage_closed: false,
        unresolved_count: 0,
        passes: vec![],
    };
    let result = runner
        .complete_browser_work(
            &job,
            &Settings::fixture(),
            &lease,
            &discovered,
            &[&PostOutcome::default()],
        )
        .await;
    assert_eq!(result.unwrap_err().kind, Kind::IncompleteWork);
    lease.stop().await.unwrap();
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert!(requests[0].path.ends_with("/heartbeat"));
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn resume_checkpoint_drains_verified_work_before_any_required_fresh_discovery() {
    use crate::instagram::browser::scripts;
    const PROFILE: &str = "fixture_profile";
    const CODE: &str = "RetainedPost";
    const URL: &str = "https://www.instagram.com/p/RetainedPost/";
    let processing = json!({"succeeded":1,"filtered":0,"pending":0,"failed":0,"total":1});
    // "open": the app was closed before the list had an end.
    for mode in ["closed", "finalize", "refresh", "open"] {
        let reads_list = matches!(mode, "refresh" | "open");
        let root = private_fixture();
        let mut claim = serde_json::to_value(job(Uuid::new_v4())).unwrap();
        claim["fence_generation"] = json!(2);
        claim["resume_discovery"] = json!({
            "mode":"bootstrap","state":if mode == "open" { "refresh" } else { mode },
            "reached_end":mode != "open",
            "passes":if mode == "finalize" {
                json!([{"pass_number":1,"next_batch_sequence":3,"reload_id":null}])
            } else { json!([]) }
        });
        let job = ClaimResponse::decode(claim).unwrap();
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
        journal
            .begin(
                job.campaign_id,
                Some(PROFILE.into()),
                &runtime().readiness.model_manifest,
            )
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,
                "state":"running","browser_sealed":false,"terminal":false,"processing":processing});
        let worklist = |closed| {
            json!({
                "job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":1,"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":closed,"unresolved_count":0,
                "next_after_post_id":null,"posts":[{"post_id":1,"shortcode":CODE,
                    "canonical_url":URL,"discovery_position":1,"membership_state":"verified"}]
            })
        };
        let mut found = worklist(mode == "closed");
        if mode == "open" {
            // Nothing is decided about this one before the list has an end.
            found["scope_total"] = json!(2);
            found["unresolved_count"] = json!(1);
            found["posts"].as_array_mut().unwrap().push(json!({"post_id":2,
                    "shortcode":"Unresolved","canonical_url":"https://www.instagram.com/p/Unresolved/",
                    "discovery_position":2,"membership_state":"unresolved","ownership_skip_eligible":true}));
        }
        let again = found.clone();
        let mut replies = vec![
            Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            ),
            Reply::Json(200, found),
            Reply::Json(200, running.clone()),
            Reply::Json(
                200,
                json!({"shortcode":CODE,"post_id":1,"carousel_complete":true,
                    "date_action":"process","expected_assets":1,"terminal_for_job":true,
                    "slides":[{"slide_index":1,"stable_key":"instagram:RetainedPost:0001",
                        "kind":"photo","state":"retained"}]}),
            ),
            Reply::Json(200, running.clone()),
        ];
        if reads_list {
            // By the posts that were found before, the list is known to be of the same person.
            replies.push(Reply::Json(200, again));
            replies.extend([
                Reply::Json(
                    200,
                    json!({"accepted":[{"shortcode":CODE,"post_id":1,
                        "disposition":"known_terminal","frontier_member":false}],
                        "scan_state":"accepting"}),
                ),
                Reply::Json(200, json!({"accepted":[],"scan_state":"accepting"})),
                Reply::Json(200, worklist(false)),
                Reply::Json(200, running),
            ]);
        }
        if mode != "closed" {
            replies.push(Reply::Json(
                200,
                json!({"accepted":[],"scan_state":"closed"}),
            ));
        }
        if mode == "finalize" {
            replies.push(Reply::Json(200, worklist(true)));
        }
        replies.push(Reply::Json(200, json!({"status":"processing"})));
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
        native.set_nonblocking(true).unwrap();
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let http = peer.observed.clone();
        let native = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut frames = Vec::new();
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap() != 0 {
                let frame: Value = serde_json::from_str(&line).unwrap();
                line.clear();
                if frame["type"] != "request" {
                    frames.push(frame);
                    continue;
                }
                let op = frame["op"].as_str().unwrap();
                let reply = match op {
                    "begin" => "ready".into(),
                    "close" => "closed".into(),
                    "navigate" => {
                        assert!(reads_list);
                        assert_eq!(
                            frame["args"]["url"],
                            "https://www.instagram.com/fixture_profile/"
                        );
                        assert!(http.lock().unwrap().iter().any(|request| {
                            request.path.ends_with("/posts/RetainedPost/resume")
                        }));
                        "started".into()
                    }
                    "evaluate" if reads_list => {
                        let script = frame["args"]["script"].as_str().unwrap();
                        if script == *scripts::STATUS {
                            json!({"ready":"complete","origin":"https://www.instagram.com",
                                    "path":"/fixture_profile/","state":"ok","reason":"",
                                    "asksAlone":false,"hasMain":true,"hasArticle":false,"visibility":"hidden",
                                    "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,
                                    "scriptCount":2,"styleSheetCount":1,"resourceCount":4,
                                    "htmlLength":1000000})
                            .to_string()
                        } else if script == scripts::grid(PROFILE).unwrap() {
                            json!({"kind":"grid","links":[URL],"observations":[{"url":URL,
                                    "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}],
                                    "unresolvedMembers":[],"coverageIncomplete":false,
                                    "postObservationCount":1,"profilePostCount":1,"height":800,"scrollY":0,
                                    "viewport":800,"maxScroll":0,"bottom":true}).to_string()
                        } else if script == scripts::scroll(PROFILE).unwrap() {
                            "bottom".into()
                        } else {
                            panic!("Terminal work must not evaluate media or the user agent");
                        }
                    }
                    _ => panic!("Unexpected checkpoint browser operation"),
                };
                let mut bytes = serde_json::to_vec(&json!({"v":1,"type":"response",
                        "id":frame["id"],"generation":frame["generation"],"ok":true,"result":reply}))
                        .unwrap();
                bytes.push(b'\n');
                reader.get_mut().write_all(&bytes).await.unwrap();
                let closed = op == "close";
                frames.push(frame);
                if closed {
                    return frames;
                }
            }
            panic!("Checkpoint browser did not close");
        });
        let mut settings = Settings::fixture();
        settings.media = 0.02;
        settings.poll = 0.001;
        settings.idle_checks = 1;
        settings.max_scrolls = 3;
        let mut browser =
            Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
                .await
                .unwrap();
        let runner = Runner {
            pipe,
            ..checkpointed_runner(peer.client.clone(), journal)
        };
        runner.pipe.begin_progress(PROFILE, None).await.unwrap();
        let posts = runner
            .browser_work(
                &job,
                root.path(),
                &settings,
                &lease,
                &mut browser,
                &media::Downloader::new().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(posts.len(), 1, "{mode}");
        assert_eq!(posts[0].reused, 1, "{mode}");
        assert!(posts[0].without_navigation, "{mode}");
        assert!(runner.journal.state().unwrap().records.is_empty());
        assert_eq!(
            runner
                .journal
                .state()
                .unwrap()
                .campaign
                .unwrap()
                .job
                .unwrap()
                .job_id,
            job.job_id
        );
        browser.close().await.unwrap();
        lease.stop().await.unwrap();
        let frames = native.await.unwrap();
        let scope = frames
            .iter()
            .rev()
            .find(|frame| frame["type"] == "progress")
            .unwrap();
        assert_eq!(scope["snapshot"]["posts_processed"], 1, "{mode}");
        assert_eq!(scope["snapshot"]["coverage_closed"], true, "{mode}");
        assert_eq!(scope["snapshot"]["saved"], 1, "{mode}");
        assert_eq!(
            frames
                .iter()
                .filter(|frame| frame["op"] == "navigate")
                .count(),
            usize::from(reads_list),
            "{mode}"
        );
        let exchanges = peer.finish().await;
        assert!(exchanges.iter().all(|request| request.authenticated));
        assert!(exchanges[1].path.ends_with("/worklist"));
        assert_eq!(exchanges[1].body["fence_generation"], 2);
        assert_eq!(exchanges[1].body["run_id"], json!(job.run_id));
        assert_eq!(
            exchanges
                .iter()
                .filter(|request| request.path.ends_with("/resume"))
                .count(),
            1
        );
        let discovery = exchanges
            .iter()
            .filter(|request| request.path.ends_with("/discoveries"))
            .collect::<Vec<_>>();
        match mode {
            "closed" => assert!(discovery.is_empty()),
            "finalize" => {
                assert_eq!(discovery.len(), 1);
                assert_eq!(discovery[0].body["scan"]["batch_sequence"], 3);
                assert_eq!(discovery[0].body["scan"]["final_batch"], true);
                assert_eq!(discovery[0].body["posts"], json!([]));
                assert!(exchanges[exchanges.len() - 2].path.ends_with("/worklist"));
            }
            "refresh" | "open" => {
                assert_eq!(discovery.len(), 3);
                assert_eq!(discovery[0].body["scan"]["batch_sequence"], 1);
                assert_eq!(discovery[0].body["scan"]["restart_checkpoint"], true);
                assert!(
                    discovery[1..]
                        .iter()
                        .all(|r| r.body["scan"].get("restart_checkpoint").is_none())
                );
            }
            _ => unreachable!(),
        }
        assert!(exchanges.last().unwrap().path.ends_with("/complete"));
    }
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn membership_ignores_visit_missing_registered_members_and_close_all_433_without_acquisition()
{
    use crate::instagram::browser::scripts;
    use muselens_core::contracts::discovery::{
        PostDeferRequestReason as R, PostDeferRequestStage as S,
    };
    const PROFILE: &str = "fixture_profile";
    let root = private_fixture();
    let job = job(Uuid::new_v4());
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    journal
        .begin(
            job.campaign_id,
            Some(PROFILE.into()),
            &runtime().readiness.model_manifest,
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let codes = (0..28)
        .map(|i| format!("Registered{i}"))
        .collect::<Vec<_>>();
    let accepted = (0..403).map(|i| format!("Retained{i}")).collect::<Vec<_>>();
    let earlier = ["EarlierOne", "EarlierTwo"].map(|code| AcquisitionSkip {
        shortcode: code.into(),
        stage: S::Publication,
        reason: R::PublicationUnavailable,
    });
    let all = earlier
        .iter()
        .cloned()
        .chain(codes.iter().enumerate().map(|(i, code)| AcquisitionSkip {
            shortcode: code.clone(),
            stage: S::Membership,
            reason: if i % 2 == 0 {
                R::MembershipUnverified
            } else {
                R::MembershipUnavailable
            },
        }))
        .collect::<Vec<_>>();
    let mut replies = vec![Reply::Json(
        200,
        json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
    )];
    let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running","browser_sealed":false,"terminal":false,
            "processing":{"succeeded":3455,"filtered":0,"pending":0,"failed":0,"total":3455}});
    for (i, code) in accepted.iter().enumerate() {
        replies.push(Reply::Json(200,json!({"post_id":i+1,"shortcode":code,"carousel_complete":true,
                "date_action":"process","expected_assets":1,"terminal_for_job":true,
                "slides":[{"slide_index":1,"stable_key":format!("instagram:{code}:0001"),"kind":"photo","state":"retained"}]})));
        replies.push(Reply::Json(200, running.clone()));
    }
    for (i, code) in codes.iter().enumerate() {
        replies.push(Reply::Json(
            200,
            json!({"post_id":i+406,"shortcode":code,"state":"acquisition_skipped"}),
        ));
    }
    let mut rows = accepted.iter().enumerate().map(|(i,code)|json!({"post_id":i+1,"shortcode":code,
            "canonical_url":format!("https://www.instagram.com/p/{code}/"),"discovery_position":i+1,"membership_state":"verified"})).collect::<Vec<_>>();
    rows.extend(all.iter().enumerate().map(|(i,skip)|json!({"post_id":i+404,"shortcode":skip.shortcode,
            "canonical_url":format!("https://www.instagram.com/p/{}/",skip.shortcode),"discovery_position":i+404,
            "membership_state":if i<2 {"verified"}else{"unresolved"},"acquisition_skipped":true,
            "skip_stage":skip.stage,"skip_reason":skip.reason})));
    for (page, posts) in rows.chunks(200).enumerate() {
        replies.push(Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":433,"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":false,"unresolved_count":0,
                "next_after_post_id":if page<2 {Some((page+1)*200)}else{None},"acquisition_skipped_count":30,"posts":posts})));
    }
    replies.push(Reply::Json(
        200,
        json!({"accepted":[],"scan_state":"closed","duplicate":false}),
    ));
    replies.push(Reply::Json(200, json!({"status":"processing"})));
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
    native.set_nonblocking(true).unwrap();
    let pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let native = tokio::spawn(async move {
        let mut read = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut path = String::new();
        let mut frames = Vec::new();
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            let frame: Value = serde_json::from_str(&line).unwrap();
            if frame["type"] != "request" {
                frames.push(frame);
                continue;
            }
            let op = frame["op"].as_str().unwrap().to_owned();
            let result = match op.as_str() {
                "begin" => "ready".to_owned(),
                "close" => "closed".to_owned(),
                "navigate" => {
                    let url = frame["args"]["url"].as_str().unwrap();
                    if path.is_empty() {
                        assert_eq!(
                            url, "https://www.instagram.com/fixture_profile/",
                            "A cold checkpoint must load its selected profile before any read"
                        );
                    } else {
                        assert!(url.starts_with("https://www.instagram.com/p/Registered"));
                    }
                    path = url.trim_start_matches("https://www.instagram.com").into();
                    "started".into()
                }
                "evaluate" => {
                    assert!(
                        !path.is_empty(),
                        "No status or metadata evaluation is allowed on the cold blank view"
                    );
                    let script = frame["args"]["script"].as_str().unwrap();
                    if script == *scripts::STATUS {
                        json!({"ready":"complete","origin":"https://www.instagram.com","path":path,"state":"ok","reason":"",
                                "asksAlone":false,"hasMain":true,"hasArticle":false,"visibility":"hidden","bodyPresent":true,"bodyChildCount":3,
                                "bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1000}).to_string()
                    } else {
                        let code = path.trim_start_matches("/p/").trim_end_matches('/');
                        assert_eq!(script, scripts::membership_check(PROFILE, code).unwrap());
                        assert_eq!(
                            frame["args"]["ownership_document"]["entry"],
                            "membership_check"
                        );
                        if code
                            .trim_start_matches("Registered")
                            .parse::<usize>()
                            .unwrap()
                            % 2
                            == 0
                        {
                            "membership_unverified".into()
                        } else {
                            "membership_unavailable".into()
                        }
                    }
                }
                _ => panic!("Membership ignores must not request media or inference"),
            };
            let mut bytes=serde_json::to_vec(&json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":result})).unwrap();
            bytes.push(b'\n');
            read.get_mut().write_all(&bytes).await.unwrap();
            frames.push(frame);
            if op == "close" {
                break;
            }
        }
        frames
    });
    let mut settings = Settings::fixture();
    settings.navigation_delay = 0.001;
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let runner = Runner {
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    runner
        .pipe
        .progress(Update::Scope {
            total: 433,
            history: 0,
            coverage_closed: false,
            unresolved_count: 28,
            ownership_skipped: &[],
            acquisition_skipped: &earlier,
            finished: &[],
        })
        .await
        .unwrap();
    let mut discovered = discovery::Discovery {
        shortcodes: accepted.clone(),
        membership_skip_candidates: codes.clone(),
        ownership_skipped: Vec::new(),
        acquisition_skipped: earlier.to_vec(),
        finished: Vec::new(),
        scope_total: 433,
        shown_total: 0,
        history_terminal: 0,
        coverage_closed: false,
        unresolved_count: 28,
        reached_end: true,
        left: false,
        passes: vec![discovery::PassClosure {
            mode: "bootstrap".into(),
            pass: 1,
            reload: None,
            sequence: 3,
            coverage_incomplete: false,
        }],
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
        checkpoint_profile: Cell::new(CheckpointProfile::Pending),
    };
    let mut looked = Looked::default();
    runner
        .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
        .await
        .unwrap();
    assert_eq!(discovered.scope_total, 433);
    assert_eq!(discovered.unresolved_count, 0);
    assert_eq!(discovered.acquisition_skipped.len(), 30);
    assert_eq!(looked.posts.len(), 403);
    assert!(
        looked
            .posts
            .values()
            .all(|post| post.without_navigation && post.reused == 1 && !post.deferred)
    );
    assert!(work.checkpoint_profile.get() == CheckpointProfile::Ready);
    assert!(discovered.membership_skip_candidates.is_empty());
    // The second traversal consumes only remembered markers, with no post visits.
    runner
        .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
        .await
        .unwrap();
    discovery::close(
        &mut discovered,
        &runner.api,
        &job,
        &runner.journal,
        &settings,
        &lease,
        &runner.pipe,
    )
    .await
    .unwrap();
    runner
        .pipe
        .progress(Update::Scope {
            total: 433,
            history: 0,
            coverage_closed: discovered.coverage_closed,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &discovered.acquisition_skipped,
            finished: &[],
        })
        .await
        .unwrap();
    let posts = looked.posts.into_values().collect::<Vec<_>>();
    runner
        .complete_browser_work(
            &job,
            &settings,
            &lease,
            &discovered,
            &posts.iter().collect::<Vec<_>>(),
        )
        .await
        .unwrap();
    runner
        .pipe
        .progress(Update::Finished { successful: true })
        .await
        .unwrap();
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    let frames = native.await.unwrap();
    assert_eq!(frames.iter().filter(|f| f["op"] == "navigate").count(), 29);
    let first_read = frames.iter().position(|f| f["op"] == "evaluate").unwrap();
    let first_navigation = frames.iter().position(|f| f["op"] == "navigate").unwrap();
    assert!(first_navigation < first_read);
    assert_eq!(
        frames[first_navigation]["args"]["url"],
        "https://www.instagram.com/fixture_profile/"
    );
    assert_eq!(
        frames
            .iter()
            .filter(|f| f["op"] == "navigate"
                && f["args"]["url"] == "https://www.instagram.com/fixture_profile/")
            .count(),
        1
    );
    let first_skip = frames
        .iter()
        .position(|f| f["type"] == "progress" && f["snapshot"]["acquisition_skipped_count"] == 3)
        .unwrap();
    let second_visit = frames
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f["op"] == "navigate"
                && f["args"]["url"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("https://www.instagram.com/p/"))
        })
        .nth(1)
        .unwrap()
        .0;
    assert!(
        first_skip < second_visit,
        "Skip presentation must precede the next candidate visit"
    );
    let final_progress = frames
        .iter()
        .rev()
        .find(|f| f["type"] == "progress")
        .unwrap();
    assert_eq!(final_progress["snapshot"]["phase"], "completed");
    assert_eq!(final_progress["snapshot"]["scope_total"], 433);
    assert_eq!(final_progress["snapshot"]["saved"], 3455);
    assert_eq!(final_progress["snapshot"]["posts_processed"], 403);
    let requests = peer.finish().await;
    assert!(requests.iter().all(|r| r.authenticated));
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.path.ends_with("/skip"))
            .count(),
        28
    );
    assert!(
        requests
            .iter()
            .filter(|r| r.path.ends_with("/skip"))
            .all(|r| r.body["stage"] == "membership" && r.body["attempts"] == 1)
    );
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.path.ends_with("/resume"))
            .count(),
        403
    );
    assert!(
        !requests
            .iter()
            .any(|r| r.path.ends_with("/inspect") || r.path.contains("/assets"))
    );
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.path.ends_with("/worklist"))
            .count(),
        3
    );
    assert_eq!(requests.last().unwrap().body["summary"]["discovered"], 433);
    assert_eq!(requests.last().unwrap().body["summary"]["processed"], 403);
    assert_eq!(
        requests.last().unwrap().body["summary"]["acquisition_skipped"],
        30
    );
    assert!(runner.journal.state().unwrap().records.is_empty());
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn acquisition_skips_continue_past_six_media_failures_and_close_the_original_scope() {
    use crate::instagram::browser::scripts;
    const PROFILE: &str = "fixture_profile";
    let root = private_fixture();
    let job = job(Uuid::new_v4());
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    journal
        .begin(
            job.campaign_id,
            Some(PROFILE.into()),
            &runtime().readiness.model_manifest,
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let codes = (1..=6)
        .map(|i| format!("Unavailable{i}"))
        .collect::<Vec<_>>();
    let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running","browser_sealed":false,"terminal":false,"processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}});
    let mut replies = vec![Reply::Json(
        200,
        json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
    )];
    for (index, code) in codes.iter().enumerate() {
        replies.push(Reply::Json(200,json!({"shortcode":code,"post_id":index+1,"carousel_complete":false,"date_action":"process","expected_assets":null,"terminal_for_job":false,"slides":[]})));
        replies.push(Reply::Json(
            200,
            json!({"post_id":index+1,"shortcode":code,"state":"acquisition_skipped"}),
        ));
        replies.push(Reply::Json(200, running.clone()));
    }
    replies.push(Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,"scope_total":6,"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":true,"unresolved_count":0,"next_after_post_id":null,"acquisition_skipped_count":6,"posts":codes.iter().enumerate().map(|(i,code)|json!({"post_id":i+1,"shortcode":code,"canonical_url":format!("https://www.instagram.com/p/{code}/"),"discovery_position":i+1,"membership_state":"verified","acquisition_skipped":true,"skip_stage":"carousel","skip_reason":"carousel_incomplete"})).collect::<Vec<_>>()})));
    replies.push(Reply::Json(200, json!({"status":"processing"})));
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
    native.set_nonblocking(true).unwrap();
    let pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let native = tokio::spawn(async move {
        let mut read = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut path = String::new();
        let mut cold_status_refused = false;
        let mut replacement_acknowledged = false;
        let mut frames = Vec::new();
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            let frame: Value = serde_json::from_str(&line).unwrap();
            if frame["type"] != "request" {
                frames.push(frame);
                continue;
            }
            let op = frame["op"].as_str().unwrap();
            let result: std::result::Result<String, &str> = match op {
                    "begin" => Ok("ready".into()),
                    "close" => Ok("closed".into()),
                    "replace" => {
                        assert!(
                            cold_status_refused && !replacement_acknowledged && path.is_empty()
                        );
                        assert_eq!(
                            frame["generation"].as_u64().unwrap(),
                            frame["args"]["previous_generation"].as_u64().unwrap() + 1
                        );
                        replacement_acknowledged = true;
                        Ok("replaced".into())
                    }
                    "navigate" => {
                        let url = frame["args"]["url"].as_str().unwrap();
                        assert!(url.starts_with("https://www.instagram.com/p/Unavailable"));
                        if path.is_empty() {
                            assert!(replacement_acknowledged);
                            assert_eq!(
                                url, "https://www.instagram.com/p/Unavailable1/",
                                "A verified checkpoint enters its exact first post without a profile warm-up"
                            );
                        }
                        path = url.trim_start_matches("https://www.instagram.com").into();
                        Ok("started".into())
                    }
                    "evaluate" if path.is_empty() => {
                        assert_eq!(frame["args"]["script"], *scripts::STATUS);
                        assert!(!cold_status_refused && !replacement_acknowledged);
                        cold_status_refused = true;
                        Err("command_timeout")
                    }
                    "evaluate" => {
                        let script = frame["args"]["script"].as_str().unwrap();
                        if script == *scripts::STATUS {
                            Ok(json!({"ready":"complete","origin":"https://www.instagram.com","path":path,"state":"ok","reason":"","asksAlone":false,"hasMain":true,"hasArticle":true,"visibility":"hidden","bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1000}).to_string())
                        } else {
                            let code = path.trim_start_matches("/p/").trim_end_matches('/');
                            if script == scripts::worklist_media(PROFILE, code).unwrap() {
                                Ok(json!({"kind":"loading","reason":"native_media_unavailable","diagnostic":{"stage":"active_scope","reason":"media_not_ready"}}).to_string())
                            } else if script == scripts::prepare_media(PROFILE, code).unwrap() {
                                Ok("missing".into())
                            } else if script == scripts::ownership_check(PROFILE, code).unwrap() {
                                Ok("unavailable".into())
                            } else {
                                panic!(
                                    "Unexpected browser action while checking unavailable media"
                                );
                            }
                        }
                    }
                    "pace_facts" => Ok(json!({"v":1,"session":Uuid::from_u128(1),"login":null,"requests":1,"by_hand":0,"slow_down":null}).to_string()),
                    _ => panic!("Unexpected browser command"),
                };
            let mut bytes = serde_json::to_vec(&match result {
                    Ok(result) => json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":result}),
                    Err(code) => json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":false,"code":code}),
                }).unwrap();
            bytes.push(b'\n');
            read.get_mut().write_all(&bytes).await.unwrap();
            let closed = op == "close";
            frames.push(frame);
            if closed {
                break;
            }
        }
        frames
    });
    let mut settings = Settings::fixture();
    settings.media = 0.005;
    settings.poll = 0.001;
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let runner = Runner {
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    runner
        .pipe
        .progress(Update::Scope {
            total: 6,
            history: 0,
            coverage_closed: true,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &[],
            finished: &[],
        })
        .await
        .unwrap();
    let mut discovered = discovery::Discovery {
        shortcodes: codes.clone(),
        membership_skip_candidates: Vec::new(),
        ownership_skipped: Vec::new(),
        acquisition_skipped: Vec::new(),
        finished: Vec::new(),
        scope_total: 6,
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
        checkpoint_profile: Cell::new(CheckpointProfile::Pending),
    };
    let mut looked = Looked::default();
    runner
        .process_discovered(&mut browser, &work, &mut discovered, &mut looked)
        .await
        .unwrap();
    assert!(looked.posts.is_empty());
    assert_eq!(looked.row.failed, 0);
    assert_eq!(discovered.acquisition_skipped.len(), 6);
    assert!(discovered.shortcodes.is_empty());
    assert!(work.checkpoint_profile.get() == CheckpointProfile::Pending);
    runner
        .complete_browser_work(&job, &settings, &lease, &discovered, &[])
        .await
        .unwrap();
    runner
        .pipe
        .progress(Update::Finished { successful: true })
        .await
        .unwrap();
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    let frames = native.await.unwrap();
    let final_progress = frames
        .iter()
        .rev()
        .find(|v| v["type"] == "progress")
        .unwrap();
    assert_eq!(final_progress["snapshot"]["phase"], "completed");
    assert_eq!(final_progress["snapshot"]["acquisition_skipped_count"], 6);
    assert_eq!(frames.iter().filter(|f| f["op"] == "replace").count(), 1);
    assert_eq!(frames.iter().filter(|f| f["op"] == "navigate").count(), 6);
    let first_navigation = frames.iter().find(|f| f["op"] == "navigate").unwrap();
    assert_eq!(
        first_navigation["args"]["url"],
        "https://www.instagram.com/p/Unavailable1/"
    );
    assert!(runner.journal.state().unwrap().records.is_empty());
    let observed = peer.finish().await;
    assert!(observed.iter().all(|r| r.authenticated));
    let skips = observed
        .iter()
        .filter(|r| r.path.ends_with("/skip"))
        .collect::<Vec<_>>();
    assert_eq!(skips.len(), 6);
    assert!(skips.iter().all(|r| r.body["stage"] == "carousel"
        && r.body["reason"] == "carousel_incomplete"
        && r.body["attempts"] == 1));
    assert!(
        observed
            .iter()
            .filter(|r| r.path.ends_with("/resume"))
            .all(|r| r.body["post_skips"] == true)
    );
    assert!(
        observed
            .iter()
            .all(|r| !r.path.ends_with("/defer") && !r.path.contains("/discoveries"))
    );
    assert!(observed.last().unwrap().path.ends_with("/complete"));
}
