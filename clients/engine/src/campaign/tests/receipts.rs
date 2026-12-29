//! What was sent and never answered.
use super::*;

#[tokio::test]
async fn post_skip_receipt_reconciles_without_reacquiring_the_post_after_restart() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Journal::open(path.clone()).unwrap();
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
    let mut body = lease_body(&job);
    body["stage"] = json!("carousel");
    body["reason"] = json!("carousel_incomplete");
    body["attempts"] = json!(1);
    let receipt = envelope(job.job_id, Some("Unavailable"), None, &body).unwrap();
    let expected = ReceiptBinding::AcquisitionSkip(AcquisitionSkipExpectation {
        shortcode: "Unavailable".into(),
    });
    journal
        .bound_key(job.run_id, "post.skip", &receipt, Some(&expected))
        .unwrap();
    let record = journal.state().unwrap().records.remove(0);
    let original_campaign = journal.state().unwrap().campaign;
    drop(journal);
    let journal = Arc::new(Journal::open(path).unwrap());
    let peer=Peer::start(vec![
            Reply::Json(200,json!({"found":true,"request_id":record.request_id,"operation":record.operation,"request_sha256":record.request_sha256,"response_status":200,"response_body":{"post_id":1,"shortcode":"Unavailable","state":"acquisition_skipped"}})),
            Reply::Json(200,queued_status(&job))],Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner.reconcile(job.campaign_id).await.unwrap();
    assert!(journal.state().unwrap().records.is_empty());
    assert!(journal.state().unwrap().campaign == original_campaign);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert_eq!(
        requests[1].path,
        format!("/api/v1/jobs/{}/status", job.job_id)
    );
    assert!(requests.iter().all(|r| r.idempotency.is_none()));
}

#[tokio::test]
async fn acquisition_skip_pending_refusal_keeps_work_retryable_and_other_conflicts_strict() {
    let root = private_fixture();
    let mut job = job(Uuid::new_v4());
    job.post_skip_contract = Some(1);
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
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
    let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
                ),
                Reply::Json(409, json!({"code":"acquisition_skip_pending","message":"Accepted work is awaiting settlement."})),
                Reply::Json(409, json!({"code":"conflict","message":"The selected job changed."})),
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
    native.set_nonblocking(true).unwrap();
    let pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let events = tokio::spawn(async move {
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            assert!(!line.is_empty());
        }
    });
    let runner = Runner {
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    let settings = Settings::fixture();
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
    assert!(
        !runner
            .record_acquisition_skip(&work, "PendingPost", "carousel", "carousel_incomplete")
            .await
            .unwrap()
    );
    assert_eq!(
        runner
            .record_acquisition_skip(&work, "PendingPost", "carousel", "carousel_incomplete")
            .await
            .unwrap_err()
            .kind,
        Kind::Conflict
    );
    assert!(runner.journal.state().unwrap().records.is_empty());
    lease.stop().await.unwrap();
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 3);
    assert!(
        requests[1..]
            .iter()
            .all(|r| r.path.ends_with("/posts/PendingPost/skip"))
    );
    events.abort();
}

#[tokio::test]
async fn post_seal_receipt_reconciles_read_only_after_restart() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Journal::open(path.clone()).unwrap();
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
    let mut body = lease_body(&job);
    body["slides"] = json!([
        {"slide_index":1,"stable_key":"instagram:ObservedPost:0001","kind":"photo"},
        {"slide_index":2,"stable_key":"instagram:ObservedPost:0002","kind":"video"}
    ]);
    let receipt = envelope(job.job_id, Some("ObservedPost"), None, &body).unwrap();
    let expected = crate::records::journal::ReceiptBinding::PostSeal(
        crate::records::journal::PostSealExpectation {
            post_id: 91,
            shortcode: "ObservedPost".to_owned(),
            expected_assets: 2,
        },
    );
    journal
        .bound_key(job.run_id, "post.seal", &receipt, Some(&expected))
        .unwrap();
    let record = journal.state().unwrap().records.remove(0);
    let original_campaign = journal.state().unwrap().campaign;
    drop(journal);
    let journal = Arc::new(Journal::open(path).unwrap());
    let peer = Peer::start(
        vec![
            Reply::Json(
                200,
                json!({"found":true,"request_id":record.request_id,"operation":record.operation,
                "request_sha256":record.request_sha256,"response_status":200,
                "response_body":{"post_id":91,"shortcode":"ObservedPost","expected_assets":2}}),
            ),
            Reply::Json(200, queued_status(&job)),
        ],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner.reconcile(job.campaign_id).await.unwrap();
    assert!(journal.state().unwrap().records.is_empty());
    assert!(journal.state().unwrap().campaign == original_campaign);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert_eq!(
        requests[0].body["request_id"],
        record.request_id.to_string()
    );
    assert_eq!(
        requests[1].path,
        format!("/api/v1/jobs/{}/status", job.job_id)
    );
    assert!(requests.iter().all(|request| request.idempotency.is_none()));
}

#[tokio::test]
async fn restarted_post_seal_refuses_misbound_or_missing_positive_responses() {
    for response in [
        Some(json!({"post_id":92,"shortcode":"ObservedPost","expected_assets":2})),
        Some(json!({"post_id":91,"shortcode":"AnotherPost","expected_assets":2})),
        Some(json!({"post_id":91,"shortcode":"ObservedPost","expected_assets":3})),
        None,
    ] {
        let root = private_fixture();
        let path = root.path().canonicalize().unwrap().join("journal.json");
        let journal = Journal::open(path.clone()).unwrap();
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
        let mut body = lease_body(&job);
        body["slides"] = json!([
            {"slide_index":1,"stable_key":"instagram:ObservedPost:0001","kind":"photo"},
            {"slide_index":2,"stable_key":"instagram:ObservedPost:0002","kind":"video"}
        ]);
        let receipt = envelope(job.job_id, Some("ObservedPost"), None, &body).unwrap();
        let binding = crate::records::journal::ReceiptBinding::PostSeal(
            crate::records::journal::PostSealExpectation {
                post_id: 91,
                shortcode: "ObservedPost".into(),
                expected_assets: 2,
            },
        );
        journal
            .bound_key(job.run_id, "post.seal", &receipt, Some(&binding))
            .unwrap();
        let original = journal.state().unwrap();
        let record = original.records[0].clone();
        drop(journal);
        let journal = Arc::new(Journal::open(path).unwrap());
        let peer=Peer::start(vec![Reply::Json(200,json!({"found":true,"request_id":record.request_id,
                "operation":record.operation,"request_sha256":record.request_sha256,"response_status":200,"response_body":response}))],Uuid::new_v4()).await;
        let runner = checkpointed_runner(peer.client.clone(), journal.clone());
        assert_eq!(
            runner.reconcile(job.campaign_id).await.unwrap_err().kind,
            Kind::Protocol
        );
        assert!(journal.state().unwrap() == original);
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
        assert!(requests[0].idempotency.is_none());
    }
}

#[tokio::test]
async fn undispatched_post_seal_absence_reconciles_read_only_without_inventing_closure() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Journal::open(path.clone()).unwrap();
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
    let mut body = lease_body(&job);
    body["slides"] =
        json!([{"slide_index":1,"stable_key":"instagram:ObservedPost:0001","kind":"photo"}]);
    let receipt = envelope(job.job_id, Some("ObservedPost"), None, &body).unwrap();
    let binding = crate::records::journal::ReceiptBinding::PostSeal(
        crate::records::journal::PostSealExpectation {
            post_id: 91,
            shortcode: "ObservedPost".into(),
            expected_assets: 1,
        },
    );
    journal
        .bound_key(job.run_id, "post.seal", &receipt, Some(&binding))
        .unwrap();
    let original = journal.state().unwrap();
    let record = original.records[0].clone();
    drop(journal);
    let journal = Arc::new(Journal::open(path).unwrap());
    let peer=Peer::start(vec![
            Reply::Json(200,json!({"found":false,"request_id":record.request_id,"operation":record.operation,
                "request_sha256":record.request_sha256,"response_status":null,"response_body":null})),
            Reply::Json(200,queued_status(&job))
        ],Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner.reconcile(job.campaign_id).await.unwrap();
    let state = journal.state().unwrap();
    assert!(state.records.is_empty() && state.campaign == original.campaign);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert_eq!(
        requests[1].path,
        format!("/api/v1/jobs/{}/status", job.job_id)
    );
    assert!(requests.iter().all(|request| request.idempotency.is_none()));
}

/// After a rest the same job goes on by itself. What the end of the last run cut off is settled
/// before anything new is asked for.
#[tokio::test]
async fn what_was_cut_off_is_settled_before_a_rested_job_goes_on() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path).unwrap());
    let job = job(Uuid::new_v4());
    let profile = Some(job.profile.username.clone());
    journal
        .begin(
            job.campaign_id,
            profile.clone(),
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
    journal
        .key(job.run_id, "job.release", &json!({"fixture":true}))
        .unwrap();
    let record = journal.state().unwrap().records.remove(0);
    let peer = Peer::start(
        vec![
            Reply::Json(200, queued_status(&job)),
            Reply::Json(200, json!({"found":false,"request_id":record.request_id,"operation":record.operation,"request_sha256":record.request_sha256,"response_status":null,"response_body":null})),
            Reply::Json(200, queued_status(&job)),
        ],
        Uuid::new_v4(),
    )
    .await;
    let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner
        .authorize_first_auto_resume(profile.as_deref(), job.campaign_id, job.job_id)
        .await
        .unwrap();
    runner
        .settle(job.campaign_id, profile, Some(job.job_id))
        .await
        .unwrap();
    assert!(journal.state().unwrap().records.is_empty());
    assert_eq!(runner.held_job().unwrap(), Some(job.job_id));
    assert_eq!(peer.finish().await.len(), 3);
}

/// The app was killed in the middle of its work: its journal is as it was then.
async fn cut_off(answer: Reply) -> Option<&'static str> {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let mut job = job(Uuid::new_v4());
    // Its place would be held for another second.
    job.lease_expires_at = serde_json::from_value(json!(
        (Utc::now() + chrono::Duration::seconds(1)).to_rfc3339()
    ))
    .unwrap();
    let journal = Arc::new(Journal::open(path.clone()).unwrap());
    let profile = Some(job.profile.username.clone());
    let manifest = runtime().readiness.model_manifest;
    journal
        .begin(job.campaign_id, profile.clone(), &manifest)
        .unwrap();
    let mut running: Value = queued_status(&job);
    running["state"] = json!("running");
    let peer = Peer::start(vec![Reply::Json(200, running), answer], Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal);
    runner
        .checkpoint_claim(
            job.campaign_id,
            Some(json!(job)),
            ClaimContext::HistoricalReceipt,
        )
        .unwrap();
    drop(runner);

    let mut runner =
        checkpointed_runner(peer.client.clone(), Arc::new(Journal::open(path).unwrap()));
    let (engine, _window) = std::os::unix::net::UnixStream::pair().unwrap();
    runner.pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    let waited = runner.settle(job.campaign_id, profile, None).await.unwrap();
    let requests = peer.finish().await;
    assert_eq!(
        requests[1].path,
        format!("/api/v1/jobs/{}/release", job.job_id)
    );
    assert_eq!(requests[1].body["run_id"], job.run_id.to_string());
    assert_eq!(requests[1].body["lease_token"], job.lease_token);
    assert!(requests[1].idempotency.is_some());
    assert!(runner.journal.state().unwrap().records.is_empty());
    waited
}

#[tokio::test]
async fn a_run_that_ended_without_a_goodbye_is_handed_back_at_once() {
    let waited = cut_off(Reply::Json(200, json!({"status":"queued"}))).await;
    assert_eq!(waited, None);
}

#[tokio::test]
async fn whoever_has_to_wait_for_the_last_run_says_so() {
    let refused = json!({"code":"stale_lease","message":"Another run has this job."});
    let waited = cut_off(Reply::Json(409, refused)).await;
    assert_eq!(waited, Some("own_run_ending"));
}

/// The app was killed at one profile, that run was put aside, and another one is begun.
async fn begun_beside_one_that_was_cut_off(answers: Vec<Reply>) -> (Result<()>, Vec<String>, bool) {
    let root = private_fixture();
    let directory = root.path().canonicalize().unwrap();
    let journal = Arc::new(Journal::open(directory.join("journal.json")).unwrap());
    let left = job(Uuid::new_v4());
    let peer = Peer::start(answers, Uuid::new_v4()).await;
    let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
    let (engine, _window) = std::os::unix::net::UnixStream::pair().unwrap();
    runner.pipe =
        NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into()).unwrap();
    journal
        .keep_last_run(&crate::records::journal::LastRun {
            job_id: left.job_id,
            lease: lease_body(&left),
        })
        .unwrap();
    let done = runner
        .campaign_or_anew(
            Some(left.profile.username.clone()),
            None,
            &directory.join("staging"),
            None,
            (true, true),
        )
        .await;
    let release = format!("/api/v1/jobs/{}/release", left.job_id);
    let asked = peer
        .finish()
        .await
        .into_iter()
        .map(|request| match request.path {
            path if path == release => "release".to_owned(),
            path if path == "/api/v1/jobs/claim" => "claim".to_owned(),
            _ => "other".to_owned(),
        })
        .collect();
    (done, asked, journal.last_run().unwrap().is_some())
}

#[tokio::test]
async fn a_run_that_was_cut_off_and_put_aside_never_holds_the_next_one_up() {
    let online = || {
        Reply::Json(
            200,
            json!({"agent_status":"online","protocol_version":1,"server_time":Utc::now().to_rfc3339()}),
        )
    };
    let gone = json!({"code":"stale_lease","message":"Another run has this job."});
    // Whether it is handed back now or was over already, the next one begins at once.
    for answer in [
        Reply::Json(200, json!({"status":"queued"})),
        Reply::Json(409, gone),
    ] {
        let nothing = Reply::Raw(204, "application/json", b"");
        let (done, asked, kept) =
            begun_beside_one_that_was_cut_off(vec![online(), answer, nothing]).await;
        done.unwrap();
        assert_eq!(asked, ["other", "release", "claim"]);
        assert!(!kept);
    }
    // Without an answer it may still have its place, so nothing else is asked for before it.
    let away = json!({"code":"service_unavailable","message":"Fixture outage."});
    let (done, asked, kept) =
        begun_beside_one_that_was_cut_off(vec![online(), Reply::Json(503, away)]).await;
    assert_eq!(done.unwrap_err().kind, Kind::Service);
    assert_eq!(asked, ["other", "release"]);
    assert!(kept);
}
