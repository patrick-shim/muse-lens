//! Work that goes on by itself.
use super::*;
use muselens_core::contracts::jobs::ProcessingUpgradeRequest;

#[tokio::test]
async fn automatic_resume_authorizes_only_the_exact_settled_queued_checkpoint() {
    let root = private_fixture();
    let directory = root.path().canonicalize().unwrap();
    let path = directory.join("journal.json");
    let journal = Arc::new(Journal::open(path.clone()).unwrap());
    let job = job(Uuid::new_v4());
    let profile = Some(job.profile.username.as_str());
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
    let original = std::fs::read(&path).unwrap();

    let queued = queued_status(&job);
    let mut pending = queued.clone();
    pending["processing"]["pending"] = json!(1);
    pending["processing"]["total"] = json!(4);
    let mut running = queued.clone();
    running["state"] = json!("running");
    let mut succeeded = queued.clone();
    succeeded["state"] = json!("succeeded");
    succeeded["terminal"] = json!(true);
    let mut foreign = queued.clone();
    foreign["job_id"] = json!(Uuid::new_v4());
    let outage = json!({"code":"service_unavailable","message":"Fixture outage."});
    let unauthorized = json!({"code":"invalid_agent_credential","message":"Fixture refusal."});
    let peer = Peer::start(
        vec![
            Reply::Json(200, queued.clone()),
            Reply::Json(200, pending.clone()),
            Reply::Json(200, running),
            Reply::Json(200, succeeded),
            Reply::Json(200, foreign.clone()),
            Reply::Json(200, pending),
            Reply::Json(503, outage.clone()),
            Reply::Json(200, foreign),
            Reply::Json(401, unauthorized),
            Reply::Json(503, outage),
            Reply::Json(200, queued),
        ],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    for (profile, campaign, job_id) in [
        (None, job.campaign_id, job.job_id),
        (profile, Uuid::new_v4(), job.job_id),
        (profile, job.campaign_id, Uuid::new_v4()),
    ] {
        assert_eq!(
            runner
                .authorize_auto_resume(profile, campaign, job_id)
                .await
                .unwrap_err()
                .kind,
            Kind::RecoveryStatus
        );
    }
    runner
        .authorize_auto_resume(profile, job.campaign_id, job.job_id)
        .await
        .unwrap();
    for _ in 0..4 {
        assert_eq!(
            runner
                .authorize_auto_resume(profile, job.campaign_id, job.job_id)
                .await
                .unwrap_err()
                .kind,
            Kind::RecoveryStatus
        );
    }
    for expected in [
        Kind::PreclaimWait,
        Kind::PreclaimWait,
        Kind::RecoveryStatus,
        Kind::Authentication,
    ] {
        assert_eq!(
            runner
                .authorize_first_auto_resume(profile, job.campaign_id, job.job_id)
                .await
                .unwrap_err()
                .kind,
            expected
        );
    }
    // The post-dispatch busy loop never turns a status error into timer authority.
    assert_eq!(
        runner
            .authorize_auto_resume(profile, job.campaign_id, job.job_id)
            .await
            .unwrap_err()
            .kind,
        Kind::Service
    );
    let cancelled = checkpointed_runner(peer.client.clone(), journal.clone());
    cancelled.cancel.cancel();
    assert_eq!(
        cancelled
            .authorize_first_auto_resume(profile, job.campaign_id, job.job_id)
            .await
            .unwrap_err()
            .kind,
        Kind::Stopped
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let all = Arc::new(Journal::open(directory.join("all.json")).unwrap());
    all.begin(job.campaign_id, None, &runtime().readiness.model_manifest)
        .unwrap();
    all.checkpoint(
        job.campaign_id,
        job.job_id,
        job.run_id,
        job.lease_expires_at.utc(),
    )
    .unwrap();
    // A run over all profiles goes on after a wait too, but never as a run of one.
    let all_runner = checkpointed_runner(peer.client.clone(), all);
    assert_eq!(
        all_runner
            .authorize_auto_resume(profile, job.campaign_id, job.job_id)
            .await
            .unwrap_err()
            .kind,
        Kind::RecoveryStatus
    );
    all_runner
        .authorize_auto_resume(None, job.campaign_id, job.job_id)
        .await
        .unwrap();
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 11);
    assert!(requests.iter().all(|request| {
        request.path == format!("/api/v1/jobs/{}/status", job.job_id)
            && request.authenticated
            && request.idempotency.is_none()
    }));
}

#[tokio::test]
async fn a_run_of_all_goes_on_without_a_profile_that_was_switched_off() {
    // By hand and after a wait, and with a server that did not end the job.
    for (automatic, ended) in [(false, true), (true, true), (true, false)] {
        let root = private_fixture();
        let directory = root.path().canonicalize().unwrap();
        let journal = Arc::new(Journal::open(directory.join("journal.json")).unwrap());
        let job = job(Uuid::new_v4());
        journal
            .begin(job.campaign_id, None, &runtime().readiness.model_manifest)
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let queued = queued_status(&job);
        let mut status = queued.clone();
        if ended {
            status["state"] = json!("cancelled");
            status["terminal"] = json!(true);
        }
        let mut replies = Vec::new();
        if !automatic {
            replies.push(Reply::Json(200, queued));
        }
        replies.extend([
            Reply::Json(
                200,
                json!({"agent_status":"online","protocol_version":1,
                        "server_time":Utc::now().to_rfc3339()}),
            ),
            Reply::Json(
                409,
                json!({"code":"claim_profile_unavailable","message":"Fixture refusal."}),
            ),
            Reply::Json(200, status),
        ]);
        if ended {
            replies.push(Reply::Raw(204, "application/json", b""));
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
        let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        runner.pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let done = runner
            .campaign(
                None,
                Some(job.campaign_id),
                &directory.join("staging"),
                automatic.then_some(job.job_id),
                false,
            )
            .await;
        let requests = peer.finish().await;
        let claims: Vec<_> = requests
            .iter()
            .filter(|request| request.path == "/api/v1/jobs/claim")
            .map(|request| request.body["capabilities"]["held_job"].clone())
            .collect();
        if ended {
            done.unwrap();
            assert!(journal.state().unwrap().campaign.is_none());
            assert_eq!(claims, [json!(job.job_id), Value::Null]);
        } else {
            assert_eq!(
                done.unwrap_err().claim_readiness(),
                Some("claim_profile_unavailable")
            );
            assert!(runner.held_job().unwrap().is_some());
            assert_eq!(claims.len(), 1);
        }
    }
}

#[tokio::test]
async fn automatic_resume_no_work_ack_preserves_checkpoint_and_settles_exact_receipt() {
    let root = private_fixture();
    let directory = root.path().canonicalize().unwrap();
    let journal = Arc::new(Journal::open(directory.join("journal.json")).unwrap());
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
    let original = journal.state().unwrap();
    let peer = Peer::start(
        vec![
            Reply::Json(200, queued_status(&job)),
            Reply::Json(
                200,
                json!({"agent_status":"online","protocol_version":1,
                        "server_time":Utc::now().to_rfc3339()}),
            ),
            Reply::Raw(204, "application/json", b""),
        ],
        Uuid::new_v4(),
    )
    .await;
    let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner
        .authorize_auto_resume(
            Some(job.profile.username.as_str()),
            job.campaign_id,
            job.job_id,
        )
        .await
        .unwrap();
    assert_eq!(
        runner
            .campaign(
                Some(job.profile.username.clone()),
                Some(job.campaign_id),
                &directory.join("staging"),
                Some(job.job_id),
                true,
            )
            .await
            .unwrap_err()
            .kind,
        Kind::RecoveryStatus
    );
    assert!(journal.state().unwrap() == original);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].path, "/api/v1/jobs/claim");
    assert!(requests[2].idempotency.is_some());
    assert!(
        requests[2].body["capabilities"]
            .get("queued_profile_selection_contracts")
            .is_none()
    );

    // Simulate a committed no-work receipt whose immediate ACK was lost.
    journal
        .key(job.campaign_id, "job.claim", &requests[2].body)
        .unwrap();
    let ambiguous = journal.state().unwrap();
    let record = &ambiguous.records[0];
    let receipt = json!({"found":true,"request_id":record.request_id,
            "operation":record.operation,"request_sha256":record.request_sha256,
            "response_status":204,"response_body":null});
    let queued = queued_status(&job);
    let mut cancelled = queued.clone();
    cancelled["state"] = json!("cancelled");
    cancelled["terminal"] = json!(true);
    let peer = Peer::start(
        vec![
            Reply::Json(200, receipt.clone()),
            Reply::Json(200, queued),
            Reply::Json(200, receipt),
            Reply::Json(200, cancelled.clone()),
            Reply::Json(200, cancelled),
        ],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    assert_eq!(
        runner.reconcile(job.campaign_id).await.unwrap_err().kind,
        Kind::RecoveryStatus
    );
    assert!(journal.state().unwrap() == ambiguous);
    runner.reconcile(job.campaign_id).await.unwrap();
    assert!(journal.state().unwrap() == original);
    assert_eq!(
        runner.recover(job.campaign_id).await.unwrap_err().kind,
        Kind::CancelledRecovery
    );
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 5);
    assert!(requests.iter().all(|request| {
        request.authenticated
            && request.idempotency.is_none()
            && (request.path == "/api/v1/idempotency/reconcile"
                || request.path == format!("/api/v1/jobs/{}/status", job.job_id))
    }));
}

/// The owner pressed the button three times, and each time the server refused to go on with the
/// run of the earlier detector. Nobody is asked now: a new run asks for the same profile.
#[tokio::test]
async fn a_run_of_the_earlier_detector_goes_on_as_a_new_one_by_itself() {
    for (named, open_receipt) in [(false, false), (true, false), (false, true)] {
        let root = private_fixture();
        let directory = root.path().canonicalize().unwrap();
        let journal = Arc::new(Journal::open(directory.join("journal.json")).unwrap());
        let job = job(Uuid::new_v4());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                muselens_core::photos::media::HISTORICAL_MODEL_MANIFEST,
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
        if open_receipt {
            journal
                .key(job.run_id, "asset.preflight", &json!({"job_id":job.job_id}))
                .unwrap();
        }
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"agent_status":"online","protocol_version":1,
                            "server_time":Utc::now().to_rfc3339()}),
                ),
                Reply::Raw(204, "application/json", b""),
            ],
            Uuid::new_v4(),
        )
        .await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
        let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        runner.pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        runner
            .campaign(
                Some(job.profile.username.clone()),
                Some(job.campaign_id),
                &directory.join("staging"),
                named.then_some(job.job_id),
                false,
            )
            .await
            .unwrap();
        // Neither the old run nor the old job is asked about.
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].path, "/api/v1/jobs/claim");
        let claim = &requests[1].body;
        assert_eq!(claim["profile_username"], json!(job.profile.username));
        assert_ne!(claim["campaign_id"], json!(job.campaign_id));
        assert!(
            claim["capabilities"]
                .get("held_job")
                .is_none_or(Value::is_null)
        );
        assert!(journal.state().unwrap().campaign.is_none());
    }
}

#[tokio::test]
async fn processing_upgrade_reconciles_committed_receipt_or_replays_exact_original_request() {
    for found in [true, false] {
        let root = private_fixture();
        let job = job(Uuid::new_v4());
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                muselens_core::photos::media::HISTORICAL_MODEL_MANIFEST,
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
        let expected = ProcessingUpgradeExpectation {
            job_id: job.job_id,
            request: ProcessingUpgradeRequest {
                campaign_id: job.campaign_id,
                previous_run_id: job.run_id,
                previous_model_manifest_sha256:
                    muselens_core::photos::media::HISTORICAL_MODEL_MANIFEST.into(),
                model_manifest_sha256: runtime().readiness.model_manifest.clone(),
                capabilities: runtime().capabilities(),
            },
        };
        let response = json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"previous_run_id":job.run_id,
                "previous_configuration_sha256":"a".repeat(64),"configuration_sha256":job.configuration.sha256,
                "previous_policy_sha256":"b".repeat(64),"policy":job.configuration.document["processing"],
                "previous_model_manifest_sha256":expected.request.previous_model_manifest_sha256,
                "model_manifest_sha256":expected.request.model_manifest_sha256,
                "configuration_revision_id":job.configuration.revision_id,"upgraded_job_count":1});
        let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
        journal
            .bound_key(
                job.run_id,
                "job.processing_upgrade",
                &expected.receipt().unwrap(),
                Some(&binding),
            )
            .unwrap();
        let record = journal.state().unwrap().records[0].clone();
        let mut replies = vec![Reply::Json(
            200,
            json!({"found":found,"request_id":record.request_id,
                "operation":record.operation,"request_sha256":record.request_sha256,
                "response_status":if found {json!(200)} else {Value::Null},
                "response_body":if found {response.clone()} else {Value::Null}}),
        )];
        if !found {
            replies.push(Reply::Json(200, response.clone()));
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let runner = checkpointed_runner(peer.client.clone(), journal.clone());
        runner.reconcile(job.campaign_id).await.unwrap();
        let state = Journal::existing(&root.path().join("journal.json")).unwrap();
        assert!(state.records.is_empty());
        let current = state.campaign.unwrap();
        assert_eq!(current.campaign_id, job.campaign_id);
        assert_eq!(current.job.unwrap().job_id, job.job_id);
        assert_eq!(
            serde_json::to_value(current.processing_upgrade.unwrap()).unwrap(),
            response
        );
        let mut next = job.clone();
        next.run_id = Uuid::new_v4();
        runner
            .check_claim(&next, job.campaign_id, ClaimContext::Execution)
            .unwrap();
        next.configuration.revision_id += 1;
        assert!(
            runner
                .check_claim(&next, job.campaign_id, ClaimContext::Execution)
                .is_err()
        );
        let requests = peer.finish().await;
        assert_eq!(requests.len(), if found { 1 } else { 2 });
        if !found {
            assert_eq!(
                requests[1].path,
                format!("/api/v1/jobs/{}/processing-upgrade", job.job_id)
            );
            assert_eq!(
                requests[1].idempotency.as_deref(),
                Some(record.request_id.to_string().as_str())
            );
            assert_eq!(requests[1].body, expected.body().unwrap());
        }
    }
}
#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn empty_document_recovery_loads_profile_before_next_registered_post() {
    use crate::instagram::browser::scripts;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf, sync::Mutex};
    const PROFILE: &str = "fixture_profile";
    const PROFILE_URL: &str = "https://www.instagram.com/fixture_profile/";
    const EMPTY: &str = "EmptyPost";
    const NEXT: &str = "NextPost";

    let parent = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let root = tempfile::Builder::new()
        .prefix("empty-document-campaign-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .unwrap();
    let job = job(Uuid::new_v4());
    let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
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
    let status = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running",
            "browser_sealed":false,"terminal":false,
            "processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}});
    let resume = |code: &str, id: i64, slides: Value| {
        json!({"shortcode":code,"post_id":id,
            "carousel_complete":false,"date_action":"process","expected_assets":null,
            "terminal_for_job":false,"slides":slides})
    };
    let next_resume = resume(
        NEXT,
        1,
        json!([{"slide_index":1,"stable_key":"instagram:NextPost:0001",
            "kind":"video","state":"skipped_video"}]),
    );
    let peer = Peer::start(vec![
            Reply::Json(200, json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at})),
            Reply::Json(200, json!({"accepted":[
                {"shortcode":NEXT,"post_id":1,"disposition":"new","frontier_member":false},
                {"shortcode":EMPTY,"post_id":2,"disposition":"new","frontier_member":false}],
                "scan_state":"accepting","duplicate":false})),
            Reply::Json(200, json!({"accepted":[],"scan_state":"accepting","duplicate":false})),
            Reply::Json(200, json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":2,"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":false,"unresolved_count":0,
                "next_after_post_id":null,"posts":[
                    {"post_id":1,"shortcode":NEXT,"canonical_url":"https://www.instagram.com/p/NextPost/","discovery_position":1,"membership_state":"verified"},
                    {"post_id":2,"shortcode":EMPTY,"canonical_url":"https://www.instagram.com/p/EmptyPost/","discovery_position":2,"membership_state":"verified"}]})),
            Reply::Json(200, status.clone()),
            Reply::Json(200, resume(EMPTY, 2, json!([]))),
            Reply::Json(200, json!({"post_id":2,"shortcode":EMPTY,"state":"deferred_error"})),
            Reply::Json(200, status.clone()),
            Reply::Json(200, next_resume.clone()),
            Reply::Json(200, json!({"date_action":"process","post_id":1,"shortcode":NEXT,"terminal_for_job":false})),
            Reply::Json(200, next_resume),
            Reply::Json(200, json!({"post_id":1,"shortcode":NEXT,"expected_assets":1})),
            Reply::Json(200, status),
        ], Uuid::new_v4()).await;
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
    let observed = Arc::new(Mutex::new(Vec::new()));
    let captured = observed.clone();
    let native = tokio::spawn(async move {
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut line = String::new();
        let mut path = "/fixture_profile/".to_owned();
        let mut loaded = true;
        let mut canonical_next = false;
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
            let op = request["op"].as_str().unwrap();
            let response: std::result::Result<String, &str> = match op {
                    "begin" => Ok("ready".into()),
                    "close" => Ok("closed".into()),
                    "replace" => {
                        assert_eq!(
                            request["generation"].as_u64().unwrap(),
                            request["args"]["previous_generation"].as_u64().unwrap() + 1
                        );
                        loaded = false;
                        path.clear();
                        canonical_next = false;
                        Ok("replaced".into())
                    }
                    "navigate" => {
                        let url = request["args"]["url"].as_str().unwrap();
                        if !loaded {
                            assert_eq!(
                                url, PROFILE_URL,
                                "Replacement must first load the selected profile"
                            );
                        }
                        assert!(
                            [
                                PROFILE_URL,
                                "https://www.instagram.com/p/EmptyPost/",
                                "https://www.instagram.com/p/NextPost/"
                            ]
                            .contains(&url)
                        );
                        path = url
                            .trim_start_matches("https://www.instagram.com")
                            .to_owned();
                        canonical_next = path == "/p/NextPost/";
                        loaded = true;
                        Ok("started".into())
                    }
                    "reload" => {
                        assert!(loaded);
                        assert_eq!(
                            request["args"]["url"],
                            "https://www.instagram.com/p/NextPost/"
                        );
                        canonical_next = true;
                        Ok("reload_scheduled".into())
                    }
                    "evaluate" if !loaded => Err("command_timeout"),
                    "evaluate" => {
                        let script = request["args"]["script"].as_str().unwrap();
                        if script == *scripts::STATUS {
                            let empty = path == "/p/EmptyPost/";
                            Ok(json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
                                "state":"ok","reason":"","asksAlone":false,"hasMain":!empty,"hasArticle":!empty && path == "/p/NextPost/",
                                "visibility":"hidden","bodyPresent":true,"bodyChildCount":if empty {0}else{3},
                                "bodyNodeCount":if empty {0}else{3},"scriptCount":if empty {0}else{2},
                                "styleSheetCount":if empty {0}else{1},"resourceCount":if empty {0}else{4},
                                "htmlLength":if empty {0}else{1000}}).to_string())
                        } else if script == scripts::grid(PROFILE).unwrap() {
                            assert_eq!(path, "/fixture_profile/");
                            let urls = [
                                "https://www.instagram.com/p/NextPost/",
                                "https://www.instagram.com/p/EmptyPost/",
                            ];
                            Ok(json!({"kind":"grid","links":urls,"observations":urls.iter().enumerate().map(|(index, url)|json!({
                                "url":url,"owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":index + 1})).collect::<Vec<_>>(),
                                "unresolvedMembers":[],"coverageIncomplete":false,
                                "postObservationCount":2,"profilePostCount":2,"height":800,"scrollY":0,
                                "viewport":800,"maxScroll":0,"bottom":true}).to_string())
                        } else if script == scripts::scroll(PROFILE).unwrap() {
                            Ok("bottom".into())
                        } else if script == "navigator.userAgent" {
                            Ok("fixture-runtime-user-agent".into())
                        } else if script == scripts::worklist_media(PROFILE, NEXT).unwrap()
                            || script == scripts::media(PROFILE, NEXT).unwrap()
                        {
                            assert!(canonical_next && path == "/p/NextPost/");
                            Ok(
                                json!({"kind":"video","signature":json!({"v":2,"kind":"video",
                                "strong":["/next-video"],"fallback":[]}).to_string(),
                                "owners":[PROFILE],"next":false,"nextCount":0})
                                .to_string(),
                            )
                        } else if script == scripts::publication(PROFILE, NEXT, false).unwrap() {
                            Ok(
                                json!({"kind":"publication","owners":[PROFILE],"candidates":[{
                                "source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})
                                .to_string(),
                            )
                        } else {
                            panic!("Unexpected campaign browser operation");
                        }
                    }
                    "pace_facts" => Ok(json!({"v":1,"session":Uuid::from_u128(1),"login":null,"requests":1,"by_hand":0,"slow_down":null}).to_string()),
                    _ => panic!("Unexpected campaign browser command"),
                };
            let mut bytes = serde_json::to_vec(&match response {
                    Ok(value) => json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":value}),
                    Err(code) => json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":false,"code":code}),
                }).unwrap();
            bytes.push(b'\n');
            reader.get_mut().write_all(&bytes).await.unwrap();
            if op == "close" {
                break;
            }
        }
    });
    let mut settings = Settings::fixture();
    // Long enough for a computer with other work. Only the empty page uses up its time.
    settings.automation = 5.0;
    settings.navigation = 1.0;
    settings.media = 1.0;
    settings.poll = 0.001;
    settings.idle_checks = 1;
    settings.max_scrolls = 3;
    let mut browser = Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
        .await
        .unwrap();
    let runner = Runner {
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    runner.pipe.begin_progress(PROFILE, None).await.unwrap();
    let outcome = runner
        .browser_work(
            &job,
            root.path(),
            &settings,
            &lease,
            &mut browser,
            &media::Downloader::new().unwrap(),
        )
        .await;
    browser.close().await.unwrap();
    lease.stop().await.unwrap();
    native.await.unwrap();
    let requests = observed.lock().unwrap().clone();
    let replacement = requests
        .iter()
        .position(|request| request["op"] == "replace")
        .unwrap_or_else(|| {
            panic!(
                "Readable-empty member must reach its existing continuation recovery: {:?}",
                outcome.as_ref().err().map(|error| error.diagnostic())
            )
        });
    assert_eq!(
        requests[replacement + 1]["op"],
        "navigate",
        "An unloaded replacement must be loaded before any evaluation"
    );
    assert_eq!(requests[replacement + 1]["args"]["url"], PROFILE_URL);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request["op"] == "replace")
            .count(),
        1
    );
    assert_eq!(
        requests
            .iter()
            .filter(|request| request["args"]["script"] == "navigator.userAgent")
            .count(),
        0
    );
    assert_eq!(outcome.err().unwrap().kind, Kind::IncompleteWork);
    drop(requests);
    let exchanges = peer.finish().await;
    assert!(exchanges.iter().all(|request| request.authenticated));
    let deferred = exchanges
        .iter()
        .filter(|request| request.path.ends_with("/defer"))
        .collect::<Vec<_>>();
    assert_eq!(deferred.len(), 1);
    assert!(deferred[0].path.ends_with("/posts/EmptyPost/defer"));
    assert_eq!(deferred[0].body["stage"], "navigation");
    assert_eq!(deferred[0].body["reason"], "navigation_failed");
    let sealed = exchanges
        .iter()
        .filter(|request| request.path.ends_with("/seal"))
        .collect::<Vec<_>>();
    assert_eq!(sealed.len(), 1);
    assert!(sealed[0].path.ends_with("/posts/NextPost/seal"));
    assert_eq!(
        sealed[0].body["slides"],
        json!([{"slide_index":1,"stable_key":"instagram:NextPost:0001","kind":"video"}])
    );
    assert!(
        exchanges
            .iter()
            .any(|request| request.path.ends_with("/posts/NextPost/inspect"))
    );
    assert!(
        !exchanges
            .iter()
            .any(|request| request.path.ends_with("/complete")
                || request.path.contains("/uploads/")
                || request.path.ends_with("/posts/EmptyPost/inspect"))
    );
}

/// The clock of this computer is ten minutes ahead, far more than a lease lasts.
#[tokio::test]
async fn a_lease_counts_by_the_clock_of_the_server() {
    wake::testing::set_wrong(Duration::from_secs(600));
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path).unwrap());
    let job = job(Uuid::new_v4());
    let end = job.lease_expires_at.utc();
    assert!(wake::now() > end);
    journal
        .begin(job.campaign_id, None, &runtime().readiness.model_manifest)
        .unwrap();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, end)
        .unwrap();
    let beat = json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at});
    let replies = vec![Reply::Json(200, json!({})), Reply::Json(200, beat)];
    let peer = Peer::start(replies, Uuid::new_v4()).await;
    // The answer that brought the job told the time.
    let path = format!("/api/v1/jobs/{}/status", job.job_id);
    let asked = peer.client.request(Method::GET, &path, None, None, false);
    asked.await.unwrap();
    let operator = Cancellation::default();
    let lease = Lease::start(peer.client.clone(), job, journal, operator, 0, 0.0, 0.0).await;
    let mut lease = lease.map_err(|error| error.kind).unwrap();
    lease.check().await.unwrap();
    lease.browser_cancellation().check().unwrap();
    lease.stop().await.unwrap();
}
