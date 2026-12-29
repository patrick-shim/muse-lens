//! What is told while a job runs and how it ends.
use super::*;

#[tokio::test]
async fn live_progress_reads_authoritative_counts_and_keeps_them_on_ambiguous_failure() {
    let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        root.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Arc::new(Journal::open(root.path().join("outbox.json")).unwrap());
    let job = job(Uuid::new_v4());
    let status = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running","browser_sealed":false,"terminal":false,"processing":{"succeeded":2,"filtered":1,"pending":3,"failed":0,"total":6}});
    let mut other_job = status.clone();
    other_job["job_id"] = json!(Uuid::new_v4());
    let peer = Peer::start(
            vec![
                Reply::Json(200, status),
                Reply::Disconnect,
                Reply::Json(503, json!({"code":"service_unavailable","message":"The temporary fixture service is unavailable."})),
                Reply::Json(200, other_job),
            ],
            Uuid::new_v4(),
        )
        .await;
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
    let runner = Runner {
        pipe: pipe.clone(),
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    pipe.begin_progress(&job.profile.username, None)
        .await
        .unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    runner.refresh_progress(&job).await.unwrap();
    line.clear();
    reader.read_line(&mut line).await.unwrap();
    let initial: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(initial["snapshot"]["saved"], 2);
    assert_eq!(initial["snapshot"]["pending"], 3);
    runner.refresh_progress(&job).await.unwrap();
    runner.refresh_progress(&job).await.unwrap();
    assert_eq!(
        runner.refresh_progress(&job).await.unwrap_err().kind,
        Kind::RecoveryStatus
    );
    pipe.progress(Update::Phase(Phase::NeedsAttention))
        .await
        .unwrap();
    line.clear();
    reader.read_line(&mut line).await.unwrap();
    let latest: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(latest["snapshot"]["saved"], 2);
    assert_eq!(latest["snapshot"]["pending"], 3);
    assert_eq!(latest["snapshot"]["phase"], "needs_attention");
    let exchanges = peer.observed.lock().unwrap();
    assert_eq!(exchanges.len(), 4);
    assert!(exchanges.iter().all(|exchange| exchange.path
        == format!("/api/v1/jobs/{}/status", job.job_id)
        && exchange.idempotency.is_none()));
}

#[tokio::test]
async fn failed_post_progress_refresh_preserves_settlement_and_last_valid_counts() {
    use muselens_core::{contracts::jobs::ProcessingCounts, photos::media::AnalysisDecision};

    for case in 0..7 {
        let root = private_fixture();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let job = job(Uuid::new_v4());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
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
        let settlement = match case {
            5 => Reply::Disconnect,
            6 => Reply::Json(200, json!({"status":"cancelled"})),
            _ => Reply::Json(200, json!({"status":"failed"})),
        };
        let mut status = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,
                "state":if case == 6 {"cancelled"} else {"failed"},"browser_sealed":false,"terminal":true,
                "processing":{"succeeded":5,"filtered":0,"pending":0,"failed":0,"total":5}});
        match case {
            2 => status["job_id"] = json!(Uuid::new_v4()),
            3 => status["campaign_id"] = json!(Uuid::new_v4()),
            4 => status["processing"]["total"] = json!(4),
            _ => {}
        }
        let observation = if case == 1 {
            Reply::Disconnect
        } else {
            Reply::Json(200, status)
        };
        let peer = Peer::start(vec![settlement, observation], Uuid::new_v4()).await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let runner = Runner {
            // It was looked at once more already, and is refused again.
            looked_again: Some(job.job_id),
            pipe: pipe.clone(),
            ..checkpointed_runner(peer.client.clone(), journal.clone())
        };
        pipe.begin_progress(&job.profile.username, None)
            .await
            .unwrap();
        pipe.progress(Update::Phase(Phase::Analysis)).await.unwrap();
        let prior_saved = if case == 0 { 0 } else { 2 };
        pipe.progress(Update::Processing(&ProcessingCounts {
            succeeded: prior_saved,
            filtered: 0,
            pending: 0,
            failed: 0,
            total: prior_saved,
        }))
        .await
        .unwrap();
        // These are per-image observations within one unfinished post; no
        // whole-post refresh has published its accepted server receipts yet.
        for asset_id in 1..=5 {
            pipe.progress(Update::Analysis {
                asset_id,
                decision: AnalysisDecision::Human,
                disabled: false,
                had_error: false,
            })
            .await
            .unwrap();
        }
        let mut settings = Settings::fixture();
        settings.download_retries = 0;
        let failure = Error::http(409, "conflict".into()).at_operation("asset.preflight");
        let result = runner
            .resolve_failure_and_refresh(&job, &settings, &failure)
            .await;
        match case {
            5 => assert_eq!(result.unwrap_err().kind, Kind::Transport),
            6 => assert_eq!(result.unwrap_err().kind, Kind::Cancelled),
            _ => result.unwrap(),
        }
        assert_eq!(failure.kind, Kind::Conflict);
        assert_eq!(failure.status, Some(409));
        let final_phase = if case == 6 {
            Phase::Stopped
        } else {
            Phase::NeedsAttention
        };
        let final_phase_name = if case == 6 {
            "stopped"
        } else {
            "needs_attention"
        };
        pipe.progress(Update::Phase(final_phase)).await.unwrap();
        let mut latest = None;
        for _ in 0..12 {
            let mut line = String::new();
            tokio::time::timeout(Duration::from_secs(1), reader.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
            let frame: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(frame["type"], "progress");
            if frame["snapshot"]["phase"] == final_phase_name {
                latest = Some(frame);
                break;
            }
        }
        let latest = latest.unwrap();
        assert_eq!(latest["snapshot"]["human"], 5);
        assert_eq!(
            latest["snapshot"]["saved"],
            if (1..=4).contains(&case) {
                prior_saved
            } else {
                5
            }
        );
        assert_eq!(latest["snapshot"]["posts_processed"], 0);
        assert_eq!(latest["snapshot"]["phase"], final_phase_name);
        assert_eq!(
            journal.state().unwrap().records.len(),
            usize::from(case == 5)
        );
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].path,
            format!("/api/v1/jobs/{}/fail", job.job_id)
        );
        assert!(requests[0].idempotency.is_some());
        assert_eq!(requests[0].body["error_type"], "Conflict");
        assert_eq!(
            requests[1].path,
            format!("/api/v1/jobs/{}/status", job.job_id)
        );
        assert!(requests[1].idempotency.is_none());
        assert!(requests[1].body.is_null());
    }
}

#[tokio::test]
async fn browser_begin_failure_stops_lease_before_failure_exchange() {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Arc::new(Journal::open(dir.path().join("journal.json")).unwrap());
    let campaign = Uuid::new_v4();
    let runtime = runtime();
    journal
        .begin(campaign, None, &runtime.readiness.model_manifest)
        .unwrap();
    let job = job(campaign);
    journal
        .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
        .unwrap();
    let peer = Peer::start(
        vec![
            Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            ),
            Reply::Json(200, json!({"status":"queued"})),
        ],
        Uuid::new_v4(),
    )
    .await;
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let browser = tokio::spawn(async move {
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let progress: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(progress["type"], "progress");
        let snapshot: crate::app::progress::Snapshot =
            serde_json::from_value(progress["snapshot"].clone()).unwrap();
        snapshot.validate().unwrap();
        assert_eq!(snapshot.phase, Phase::Preparing);
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["op"], "begin");
        let mut response=serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":false,"code":"navigation_failed"})).unwrap();
        response.push(b'\n');
        reader.get_mut().write_all(&response).await.unwrap();
    });
    let mut runner = Runner {
        runtime,
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal.clone())
    };
    let downloader = media::Downloader::new().unwrap();
    let error = runner
        .job(&job, &dir.path().join("staging"), &downloader)
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Navigation);
    browser.await.unwrap();
    let records = peer.finish().await;
    assert_eq!(records.len(), 2);
    assert!(records[0].path.ends_with("/heartbeat"));
    assert!(records[1].path.ends_with("/fail"));
    assert!(journal.state().unwrap().records.is_empty());
    assert!(journal.state().unwrap().campaign.unwrap().job.is_some());
}
/// The first page answers with 429, or asks twice to try again later without a reason. Later the
/// server asks for a long wait.
#[tokio::test]
async fn a_429_and_a_long_wait_give_the_job_back_without_another_action() {
    let mut fixture = crate::pace::permits::tests::Fixture::new();
    for (reason, pages) in [
        ("rate_limit_unclear", 2),
        ("rate_limit_response", 1),
        ("the server", 0),
    ] {
        let limited = pages > 0;
        if limited {
            fixture = crate::pace::permits::tests::Fixture::new();
        }
        let dir = private_fixture();
        let journal = Arc::new(Journal::open(dir.path().join("journal.json")).unwrap());
        let campaign = Uuid::new_v4();
        let job = job(campaign);
        let runtime = runtime();
        journal
            .begin(campaign, None, &runtime.readiness.model_manifest)
            .unwrap();
        journal
            .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
            .unwrap();
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
                ),
                Reply::Json(200, json!({"status":"queued"})),
                Reply::Json(200, queued_status(&job)),
            ],
            Uuid::new_v4(),
        )
        .await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let browser = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut navigations = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    return navigations;
                }
                let request: Value = serde_json::from_str(&line).unwrap();
                if request["type"] != "request" {
                    continue;
                }
                let result = match request["op"].as_str().unwrap() {
                    "begin" => "ready".to_owned(),
                    "navigate" => {
                        navigations += 1;
                        "started".to_owned()
                    }
                    "close" => "closed".to_owned(),
                    "replace" => "replaced".to_owned(),
                    _ => json!({"ready":"complete","origin":"https://www.instagram.com",
                            "path":"/fixture_profile/","state":"rate_limited",
                            "reason":reason,"asksAlone":false,"hasMain":true,"hasArticle":false,
                            "visibility":"visible","bodyPresent":true,"bodyChildCount":3,
                            "bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,
                            "resourceCount":4,"htmlLength":1000})
                    .to_string(),
                };
                let mut response = serde_json::to_vec(&json!({"v":1,"type":"response",
                        "id":request["id"],"generation":request["generation"],"ok":true,
                        "result":result}))
                .unwrap();
                response.push(b'\n');
                reader.get_mut().write_all(&response).await.unwrap();
            }
        });
        let mut runner = Runner {
            runtime,
            pipe,
            pace: fixture.hurried(),
            ..checkpointed_runner(peer.client.clone(), journal.clone())
        };
        let downloader = media::Downloader::new().unwrap();
        let error = runner
            .job(&job, &dir.path().join("staging"), &downloader)
            .await
            .unwrap_err();
        let hold = error.hold().unwrap();
        assert_eq!(hold.release_reason(), "instagram_rate_limit");
        assert!((28_700..=28_800).contains(&hold.seconds.unwrap()));
        assert_eq!(
            error.kind,
            if limited {
                Kind::RateLimited
            } else {
                Kind::PaceWait
            }
        );
        drop(runner);
        assert_eq!(browser.await.unwrap(), pages, "{reason}");
        assert_eq!(fixture.rules().slow_downs.len(), 1);
        let records = peer.finish().await;
        assert!(records[1].path.ends_with("/release"));
        assert_eq!(records[1].body["reason"], "instagram_rate_limit");
        // The app has something to resume.
        assert!(journal.state().unwrap().campaign.unwrap().job.is_some());
    }
}
#[test]
fn wrong_completion_state_is_not_accepted() {
    assert!(accept_status(Some(json!({"status":"queued"})), &["processing"]).is_err());
    assert_eq!(
        accept_terminal_state("cancelled").unwrap_err().kind,
        Kind::Cancelled
    );
    assert!(accept_terminal_state("failed").is_err());
    assert!(accept_terminal_state("succeeded").is_ok());
}

#[tokio::test]
async fn cancellation_wins_failure_cleanup_without_clearing_the_saved_job() {
    for kind in [
        Kind::Grid,
        Kind::Protocol,
        Kind::Stopped,
        Kind::PostFailureCeiling,
        Kind::IncompleteWork,
        Kind::PaceWait,
        Kind::RateLimited,
    ] {
        let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            root.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let campaign = Uuid::new_v4();
        let job = job(campaign);
        journal
            .begin(
                campaign,
                Some("fixture_profile".into()),
                &runtime().readiness.model_manifest,
            )
            .unwrap();
        journal
            .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
            .unwrap();
        let peer = Peer::start(
            vec![Reply::Json(200, json!({"status":"cancelled"}))],
            Uuid::new_v4(),
        )
        .await;
        let (engine, _native) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let runner = Runner {
            pipe: NativePipe::from_descriptors(engine.into(), output).unwrap(),
            ..checkpointed_runner(peer.client.clone(), journal.clone())
        };
        let error = runner
            .resolve_failure(&job, &Settings::fixture(), &Error::new(kind))
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Cancelled);
        let state = journal.state().unwrap();
        assert!(state.records.is_empty());
        assert_eq!(state.campaign.unwrap().job.unwrap().job_id, job.job_id);
        assert!(!root.path().join("retry-recovery").exists());
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 1);
        assert!(requests[0].path.ends_with(
            if matches!(
                kind,
                Kind::Stopped
                    | Kind::PostFailureCeiling
                    | Kind::IncompleteWork
                    | Kind::PaceWait
                    | Kind::RateLimited
            ) {
                "/release"
            } else {
                "/fail"
            }
        ));
    }
}
#[tokio::test]
async fn saved_terminal_failure_is_actionable_and_never_reclaimed_by_resume() {
    for (state, park, all, expected_error) in [
        ("failed", false, false, Some(Kind::FailedRecovery)),
        ("cancelled", false, false, Some(Kind::CancelledRecovery)),
        // Its profile was switched off, so a run of all goes on without it.
        ("cancelled", false, true, None),
        // It ended there for good, and the other profiles do not wait for it.
        ("failed", false, true, None),
        ("failed", true, false, None),
        ("succeeded", false, false, None),
        ("queued", false, false, None),
    ] {
        let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            root.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let campaign = Uuid::new_v4();
        let job = job(campaign);
        journal
            .begin(
                campaign,
                (!all).then(|| "fixture_profile".into()),
                &runtime().readiness.model_manifest,
            )
            .unwrap();
        journal
            .checkpoint(
                campaign,
                job.job_id,
                job.run_id,
                Utc::now() - chrono::Duration::seconds(30),
            )
            .unwrap();
        if park {
            let mut saved = journal.state().unwrap();
            saved
                .campaign
                .as_mut()
                .unwrap()
                .job
                .as_mut()
                .unwrap()
                .resolution_intent = Some("park_profile".into());
            bootstrap::atomic_private(
                &root.path().join("journal.json"),
                &muselens_core::base::canonical::to_string(&saved)
                    .unwrap()
                    .into_bytes(),
                true,
            )
            .unwrap();
        }
        let before = std::fs::read(root.path().join("journal.json")).unwrap();
        let terminal = ["failed", "cancelled", "succeeded"].contains(&state);
        let peer=Peer::start(vec![Reply::Json(200,json!({"job_id":job.job_id,"campaign_id":campaign,"state":state,
                "terminal":terminal,"browser_sealed":false,"processing":{"succeeded":119,"filtered":18,"pending":0,"failed":0,"total":137}}))],Uuid::new_v4()).await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let runner = Runner {
            pipe,
            ..checkpointed_runner(peer.client.clone(), journal.clone())
        };
        let result = runner.recover(campaign).await;
        match expected_error {
            Some(kind) => {
                assert_eq!(result.unwrap_err().kind, kind);
                assert_eq!(
                    std::fs::read(root.path().join("journal.json")).unwrap(),
                    before
                );
            }
            None => {
                result.unwrap();
                assert_eq!(
                    journal.state().unwrap().campaign.unwrap().job.is_none(),
                    terminal
                );
            }
        }
        assert!(!root.path().join("retry-recovery").exists());
        native.set_nonblocking(true).unwrap();
        let mut byte = [0u8; 1];
        // Only a profile that is left behind is worth a word here.
        assert_eq!(
            std::io::Read::read(&mut &native, &mut byte).map_err(|error| error.kind()),
            if state == "failed" && all {
                Ok(1)
            } else {
                Err(std::io::ErrorKind::WouldBlock)
            }
        );
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 1);
        assert!(requests[0].path.ends_with("/status") && requests[0].idempotency.is_none());
    }
}
