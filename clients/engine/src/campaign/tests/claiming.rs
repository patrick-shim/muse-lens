//! What work this computer takes.
use super::*;

#[tokio::test]
async fn single_profile_claim_refuses_foreign_profile_before_checkpointing() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path).unwrap());
    let mut foreign = job(Uuid::new_v4());
    journal
        .begin(
            foreign.campaign_id,
            Some("intended_profile".into()),
            &runtime().readiness.model_manifest,
        )
        .unwrap();
    let original = journal.state().unwrap();
    let runner = checkpointed_runner(
        ApiClient::enrollment("http://192.168.0.10:8081").unwrap(),
        journal.clone(),
    );
    for context in [ClaimContext::Execution, ClaimContext::HistoricalReceipt] {
        assert_eq!(
            runner
                .checkpoint_claim(foreign.campaign_id, Some(json!(foreign)), context)
                .err()
                .unwrap()
                .kind,
            Kind::Protocol
        );
        assert!(journal.state().unwrap() == original);
    }
    foreign.profile.username = "intended_profile".into();
    runner
        .checkpoint_claim(
            foreign.campaign_id,
            Some(json!(foreign)),
            ClaimContext::Execution,
        )
        .unwrap();
    assert_eq!(
        journal
            .state()
            .unwrap()
            .campaign
            .unwrap()
            .job
            .unwrap()
            .job_id,
        foreign.job_id
    );
}

#[tokio::test]
async fn recovery_of_valid_long_lease_waits_cancellably_without_changing_checkpoint() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path).unwrap());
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
            Utc::now() + chrono::Duration::seconds(600),
        )
        .unwrap();
    let original = journal.state().unwrap();
    let mut status = queued_status(&job);
    status["state"] = json!("running");
    let peer = Peer::start(vec![Reply::Json(200, status)], Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner.cancel.cancel();
    assert_eq!(
        runner.recover(job.campaign_id).await.unwrap_err().kind,
        Kind::Stopped
    );
    assert!(journal.state().unwrap() == original);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert!(requests[0].path.ends_with("/status"));
}

#[tokio::test]
async fn idle_pacing_adoption_claim_preserves_recovery_and_historical_guards() {
    let root = private_fixture();
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    let mut original = job(Uuid::new_v4());
    original.configuration.revision_id = 5;
    original.configuration.document["browsing"]["speed"] = json!(2.0);
    original.configuration.sha256 =
        muselens_core::base::canonical::sha256(&original.configuration.document).unwrap();
    journal
        .begin(
            original.campaign_id,
            Some(original.profile.username.clone()),
            &runtime().readiness.model_manifest,
        )
        .unwrap();
    let runner = checkpointed_runner(
        ApiClient::enrollment("http://192.168.0.10:8081").unwrap(),
        journal.clone(),
    );
    runner
        .checkpoint_claim(
            original.campaign_id,
            Some(json!(original)),
            ClaimContext::Execution,
        )
        .unwrap();
    let mut adopted = original.clone();
    adopted.run_id = Uuid::new_v4();
    adopted.fence_generation += 1;
    adopted.configuration.revision_id = 6;
    for field in [
        "navigation_delay_seconds",
        "scroll_delay_seconds",
        "post_delay_seconds",
        "carousel_delay_seconds",
    ] {
        adopted.configuration.document["browsing"][field] = json!(
            original.configuration.document["browsing"][field]
                .as_f64()
                .unwrap()
                / 3.0
        );
    }
    adopted.configuration.sha256 =
        muselens_core::base::canonical::sha256(&adopted.configuration.document).unwrap();
    let claimed = runner
        .checkpoint_claim(
            original.campaign_id,
            Some(json!(adopted)),
            ClaimContext::Execution,
        )
        .unwrap()
        .unwrap();
    assert_eq!(claimed.campaign_id, original.campaign_id);
    assert_eq!(claimed.job_id, original.job_id);
    assert_eq!(json!(claimed.scope), json!(original.scope));
    assert_eq!(claimed.configuration.revision_id, 6);
    assert_eq!(
        claimed.configuration.document,
        adopted.configuration.document
    );
    assert_eq!(
        claimed.configuration.document["processing"],
        original.configuration.document["processing"]
    );
    let checkpoint = journal.state().unwrap();
    assert!(checkpoint.records.is_empty());
    let current = checkpoint.campaign.as_ref().unwrap();
    assert!(current.processing_upgrade.is_none());
    assert_eq!(
        current.processing_model_manifest,
        runtime().readiness.model_manifest
    );
    assert_eq!(current.job.as_ref().unwrap().run_id, adopted.run_id);
    runner
        .check_claim(
            &original,
            original.campaign_id,
            ClaimContext::HistoricalReceipt,
        )
        .unwrap();
    let mut invalid_digest = adopted.clone();
    invalid_digest.configuration.sha256 = original.configuration.sha256.clone();
    assert_eq!(
        runner
            .check_claim(
                &invalid_digest,
                original.campaign_id,
                ClaimContext::Execution,
            )
            .err()
            .unwrap()
            .kind,
        Kind::Protocol
    );
    let mut foreign_job = adopted;
    foreign_job.job_id = Uuid::new_v4();
    assert_eq!(
        runner
            .checkpoint_claim(
                original.campaign_id,
                Some(json!(foreign_job)),
                ClaimContext::Execution,
            )
            .err()
            .unwrap()
            .kind,
        Kind::Protocol
    );
    assert!(journal.state().unwrap() == checkpoint);
}

#[tokio::test]
async fn claim_readiness_is_structured_and_temporary_waits_are_cancellable() {
    for (code, temporary) in [
        ("claim_archive_unavailable", true),
        ("claim_processing", true),
        ("claim_not_due", true),
        ("claim_archive_disabled", false),
        ("claim_profile_unavailable", false),
        ("claim_paused", false),
    ] {
        let root = private_fixture();
        let directory = root.path().canonicalize().unwrap();
        let journal = Arc::new(Journal::open(directory.join("journal.json")).unwrap());
        let campaign = Uuid::new_v4();
        journal
            .begin(
                campaign,
                Some("fixture_profile".into()),
                &runtime().readiness.model_manifest,
            )
            .unwrap();
        let original = journal.state().unwrap();
        let refusal = || Reply::Json(409, json!({"code":code,"message":"Fixture refusal."}));
        let mut replies = vec![
            Reply::Json(
                200,
                json!({"agent_status":"online","protocol_version":1,
                    "server_time":Utc::now().to_rfc3339()}),
            ),
            refusal(),
        ];
        if temporary {
            replies.push(refusal());
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let mut runner = Runner {
            pipe,
            ..checkpointed_runner(peer.client.clone(), journal.clone())
        };
        let cancel = runner.cancel.clone();
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let observe = async {
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] == "claim_wait" {
                    assert_eq!(frame["reason"], code);
                    if temporary {
                        cancel.cancel();
                    }
                    break;
                }
            }
        };
        let staging = directory.join("staging");
        let run = runner.campaign(
            Some("fixture_profile".into()),
            Some(campaign),
            &staging,
            None,
            true,
        );
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(run, observe) })
                .await
                .expect("Readiness refuses or Stop cancels the bounded wait");
        let error = result.unwrap_err();
        assert_eq!(
            error.kind,
            if temporary {
                Kind::Stopped
            } else {
                Kind::Conflict
            }
        );
        assert!(journal.state().unwrap() == original);
        let requests = peer.finish().await;
        assert_eq!(requests.len(), if temporary { 3 } else { 2 });
        assert!(requests.iter().skip(1).all(|request| {
            request.path == "/api/v1/jobs/claim"
                && request.body["capabilities"]["claim_readiness_contracts"] == json!([1])
                && Contract::told(&request.body["capabilities"]) == Contract::CLIENT
        }));
    }
}

#[tokio::test]
async fn chromium_reconciles_historical_webkit_claim_before_same_job_reclaim() {
    let root = private_fixture();
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    let historical = crate::test_http::claim(Uuid::new_v4());
    journal
        .begin(
            historical.campaign_id,
            Some(historical.profile.username.clone()),
            &runtime().readiness.model_manifest,
        )
        .unwrap();
    let mut historical_capabilities = runtime().capabilities();
    historical_capabilities["browser"] = json!("webkit");
    let original_request = json!({"capabilities":historical_capabilities,"browser_preference":"webkit",
            "campaign_id":historical.campaign_id,"profile_username":historical.profile.username,
            "human_analysis_enabled":true});
    journal
        .key(historical.campaign_id, "job.claim", &original_request)
        .unwrap();
    let record = journal.state().unwrap().records.remove(0);
    let mut fresh = job(historical.campaign_id);
    fresh.job_id = historical.job_id;
    fresh.fence_generation = historical.fence_generation + 1;
    let peer = Peer::start(vec![
            Reply::Json(200,json!({"found":true,"request_id":record.request_id,"operation":record.operation,
                "request_sha256":record.request_sha256,"response_status":200,"response_body":historical})),
            Reply::Json(200,queued_status(&historical)),
            Reply::Json(200,json!(fresh)),
        ],Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    assert!(
        runner
            .check_claim(&historical, historical.campaign_id, ClaimContext::Execution)
            .is_err()
    );
    runner.reconcile(historical.campaign_id).await.unwrap();
    let reconciled = journal.state().unwrap();
    assert!(reconciled.records.is_empty());
    assert_eq!(
        reconciled.campaign.unwrap().job.unwrap().run_id,
        historical.run_id
    );
    runner.recover(historical.campaign_id).await.unwrap();
    let claimed = reclaim_checkpoint(&runner, &historical).await;
    assert_eq!(claimed.job_id, historical.job_id);
    assert_eq!(claimed.campaign_id, historical.campaign_id);
    assert_eq!(claimed.run_id, fresh.run_id);
    assert_eq!(claimed.browser.as_str(), BROWSER);
    assert_eq!(
        claimed.configuration.revision_id,
        historical.configuration.revision_id
    );
    let mut original_policy = historical.configuration.document.clone();
    original_policy["browser"]["provider"] = json!(BROWSER);
    assert_eq!(claimed.configuration.document, original_policy);
    assert!(journal.state().unwrap().records.is_empty());
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert!(requests[0].idempotency.is_none());
    assert_eq!(requests[0].body["request_sha256"], record.request_sha256);
    assert!(requests[1].path.ends_with("/status") && requests[1].idempotency.is_none());
    assert_eq!(requests[2].path, "/api/v1/jobs/claim");
    assert_eq!(requests[2].body["browser_preference"], BROWSER);
    assert_eq!(requests[2].body["capabilities"]["browser"], BROWSER);
    assert_eq!(
        requests[2].body["campaign_id"],
        historical.campaign_id.to_string()
    );
}

#[tokio::test]
async fn chromium_claim_refuses_mismatched_projection_and_foreign_historical_browser() {
    let root = private_fixture();
    let journal =
        Arc::new(Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap());
    let runner = checkpointed_runner(
        ApiClient::enrollment("http://192.168.0.10:8081").unwrap(),
        journal,
    );
    let mut claim = job(Uuid::new_v4());
    claim.configuration.document["browser"]["provider"] = json!("webkit");
    claim.configuration.sha256 =
        muselens_core::base::canonical::sha256(&claim.configuration.document).unwrap();
    for context in [ClaimContext::Execution, ClaimContext::HistoricalReceipt] {
        assert!(
            runner
                .check_claim(&claim, claim.campaign_id, context)
                .is_err()
        );
    }
    let mut value = json!(claim);
    value["browser"] = json!("edge");
    value["configuration"]["document"]["browser"]["provider"] = json!("edge");
    value["configuration"]["sha256"] =
        json!(muselens_core::base::canonical::sha256(&value["configuration"]["document"]).unwrap());
    let claim = ClaimResponse::decode(value).unwrap();
    assert!(
        runner
            .check_claim(&claim, claim.campaign_id, ClaimContext::HistoricalReceipt)
            .is_err()
    );
}
