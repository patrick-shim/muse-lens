//! Giving a job back without losing where it was.
use super::*;

#[tokio::test]
async fn deferred_acquisition_blocks_completion_without_changing_post_limit_or_stop() {
    for (deferred, stopped) in [(true, false), (false, false), (true, true)] {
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
        let mut replies = vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )];
        if !deferred {
            replies.push(Reply::Json(200, json!({"status":"processing"})));
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let runner = checkpointed_runner(peer.client.clone(), journal.clone());
        let settings = Settings::fixture();
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal.clone(),
            runner.cancel.clone(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        if stopped {
            runner.cancel.cancel();
        }
        let discovered = discovery::Discovery {
            shown_total: 0,
            shortcodes: vec!["LimitFixture".into(), "PendingFixture".into()],
            membership_skip_candidates: Vec::new(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: Vec::new(),
            finished: Vec::new(),
            reached_end: true,
            left: false,
            scope_total: 3,
            history_terminal: 1,
            coverage_closed: true,
            unresolved_count: 0,
            passes: vec![],
        };
        let posts = [
            PostOutcome {
                limited: true,
                ..Default::default()
            },
            PostOutcome {
                deferred,
                ..Default::default()
            },
        ];
        let result = runner
            .complete_browser_work(
                &job,
                &settings,
                &lease,
                &discovered,
                &posts.iter().collect::<Vec<_>>(),
            )
            .await;
        if stopped {
            assert_eq!(result.unwrap_err().kind, Kind::Stopped);
        } else if deferred {
            assert_eq!(result.unwrap_err().kind, Kind::IncompleteWork);
        } else {
            result.unwrap();
        }
        lease.stop().await.unwrap();
        let state = journal.state().unwrap();
        assert!(state.records.is_empty());
        assert_eq!(state.campaign.unwrap().job.unwrap().job_id, job.job_id);
        assert!(journal.finish(job.campaign_id).is_err());
        let requests = peer.finish().await;
        assert!(requests[0].path.ends_with("/heartbeat"));
        assert_eq!(requests.len(), if deferred { 1 } else { 2 });
        if !deferred {
            assert_eq!(
                requests[1].path,
                format!("/api/v1/jobs/{}/complete", job.job_id)
            );
            assert!(requests[1].idempotency.is_some());
            assert_eq!(requests[1].body["summary"]["history_terminal"], 1);
        }
    }
}

#[tokio::test]
async fn ceiling_release_preserves_checkpoint_across_restart_and_same_job_reclaim() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::PostFailureCeiling)
        .await;
}

#[tokio::test]
async fn deferred_acquisition_release_preserves_checkpoint_across_restart_and_same_job_reclaim() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::IncompleteWork).await;
}

#[tokio::test]
async fn grid_route_refusal_release_preserves_checkpoint_across_restart_and_same_job_reclaim() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::Validation).await;
}

#[tokio::test]
async fn a_person_check_that_does_not_work_releases_the_job_and_keeps_the_checkpoint() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::Analysis).await;
}

#[tokio::test]
async fn a_release_without_the_network_keeps_the_checkpoint() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::NetworkAway).await;
}

#[tokio::test]
async fn a_release_without_the_storage_keeps_the_checkpoint() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::StorageAway).await;
}

#[tokio::test]
async fn a_release_for_another_login_keeps_the_checkpoint() {
    release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::OtherLogin).await;
}

/// A full disk is told as a failure that may be tried again, and not as a release.
#[tokio::test]
async fn a_full_disk_keeps_the_checkpoint_and_may_be_tried_again() {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path.clone()).unwrap());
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
    let peer = Peer::start(
        vec![Reply::Json(200, json!({"status":"queued"}))],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner
        .resolve_failure(&job, &Settings::fixture(), &Error::new(Kind::DiskFull))
        .await
        .unwrap();
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        format!("/api/v1/jobs/{}/fail", job.job_id)
    );
    assert_eq!(requests[0].body["retryable"], true);
    let saved = journal.state().unwrap().campaign.unwrap();
    assert_eq!(saved.job.unwrap().job_id, job.job_id);
    assert!(journal.finish(job.campaign_id).is_err());
}

async fn release_preserves_checkpoint_across_restart_and_same_job_reclaim(kind: Kind) {
    let error = if kind == Kind::Validation {
        Error::grid_route_refusal(crate::base::error::GridRouteRefusal::Scroll)
    } else if kind == Kind::Analysis {
        Error::person_check_unavailable()
    } else {
        Error::new(kind)
    };
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path.clone()).unwrap());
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
    let original = std::fs::read(&path).unwrap();
    let peer = Peer::start(
        vec![Reply::Json(200, json!({"status":"queued"}))],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    runner
        .resolve_failure(&job, &Settings::fixture(), &error)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(journal.finish(job.campaign_id).is_err());
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        format!("/api/v1/jobs/{}/release", job.job_id)
    );
    assert_eq!(
        requests[0].body["reason"],
        match kind {
            Kind::IncompleteWork => "deferred_acquisition_errors",
            Kind::Validation => "profile_grid_route_refused",
            Kind::Analysis => "person_check_unavailable",
            Kind::NetworkAway => "network_away",
            Kind::StorageAway => "storage_away",
            Kind::OtherLogin => "operator_requested",
            _ => "consecutive_recoverable_post_failures",
        }
    );
    assert_eq!(requests[0].body["run_id"], job.run_id.to_string());
    assert_eq!(requests[0].body["fence_generation"], job.fence_generation);
    assert!(requests[0].idempotency.is_some());
    drop(runner);
    drop(journal);

    let reopened = Arc::new(Journal::open(path.clone()).unwrap());
    let mut reclaimed = job.clone();
    reclaimed.run_id = Uuid::new_v4();
    reclaimed.fence_generation += 1;
    let peer = Peer::start(
        vec![
            Reply::Json(200, queued_status(&job)),
            Reply::Json(200, json!(reclaimed)),
        ],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), reopened.clone());
    runner.recover(job.campaign_id).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let claimed = reclaim_checkpoint(&runner, &job).await;
    assert_eq!(claimed.job_id, job.job_id);
    assert_eq!(claimed.campaign_id, job.campaign_id);
    assert_eq!(claimed.run_id, reclaimed.run_id);
    assert_eq!(claimed.fence_generation, job.fence_generation + 1);
    assert_eq!(json!(claimed.configuration), json!(job.configuration));
    let state = reopened.state().unwrap();
    assert!(state.records.is_empty());
    let saved = state.campaign.unwrap();
    assert!(!saved.exhausted);
    let saved_job = saved.job.unwrap();
    assert_eq!(saved_job.job_id, job.job_id);
    assert_eq!(saved_job.run_id, reclaimed.run_id);
    assert!(saved_job.resolution_intent.is_none());
    assert!(reopened.finish(job.campaign_id).is_err());
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 2);
    assert!(requests[0].path.ends_with("/status") && requests[0].idempotency.is_none());
    assert_eq!(requests[1].path, "/api/v1/jobs/claim");
    assert_eq!(requests[1].body["campaign_id"], job.campaign_id.to_string());
    // No fail, seal, media or accepted-history mutation occurs during recovery.
}

#[tokio::test]
async fn ambiguous_ceiling_release_is_reconciled_after_restart_before_reclaim() {
    ambiguous_release_is_reconciled_after_restart_before_reclaim(Kind::PostFailureCeiling).await;
}

#[tokio::test]
async fn ambiguous_deferred_acquisition_release_is_reconciled_after_restart_before_reclaim() {
    ambiguous_release_is_reconciled_after_restart_before_reclaim(Kind::IncompleteWork).await;
}

async fn ambiguous_release_is_reconciled_after_restart_before_reclaim(kind: Kind) {
    let root = private_fixture();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    let journal = Arc::new(Journal::open(path.clone()).unwrap());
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
    let original_job = journal.state().unwrap().campaign.unwrap();
    let peer = Peer::start(vec![Reply::Disconnect], Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    let mut settings = Settings::fixture();
    settings.download_retries = 0;
    let error = runner
        .resolve_failure(&job, &settings, &Error::new(kind))
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Transport);
    let pending = journal.state().unwrap();
    assert_eq!(pending.records.len(), 1);
    assert!(
        pending
            .campaign
            .as_ref()
            .is_some_and(|campaign| campaign == &original_job)
    );
    let record = pending.records[0].clone();
    assert_eq!(record.operation, "job.release");
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].idempotency.as_deref(),
        Some(record.request_id.to_string().as_str())
    );
    drop(runner);
    drop(journal);

    let reopened = Arc::new(Journal::open(path).unwrap());
    let mut reclaimed = job.clone();
    reclaimed.run_id = Uuid::new_v4();
    reclaimed.fence_generation += 1;
    let peer = Peer::start(vec![
            Reply::Json(200,json!({"found":true,"request_id":record.request_id,"operation":record.operation,
                "request_sha256":record.request_sha256,"response_status":200,"response_body":{"status":"queued"}})),
            Reply::Json(200,queued_status(&job)),
            Reply::Json(200,queued_status(&job)),
            Reply::Json(200,json!(reclaimed)),
        ],Uuid::new_v4()).await;
    let runner = checkpointed_runner(peer.client.clone(), reopened.clone());
    runner.reconcile(job.campaign_id).await.unwrap();
    assert!(reopened.state().unwrap().records.is_empty());
    assert!(
        reopened
            .state()
            .unwrap()
            .campaign
            .as_ref()
            .is_some_and(|campaign| campaign == &original_job)
    );
    runner.recover(job.campaign_id).await.unwrap();
    assert_eq!(reclaim_checkpoint(&runner, &job).await.job_id, job.job_id);
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert!(requests[0].idempotency.is_none());
    assert_eq!(
        requests[0].body["request_id"],
        record.request_id.to_string()
    );
    assert!(
        requests[1..3]
            .iter()
            .all(|request| request.path.ends_with("/status") && request.idempotency.is_none())
    );
    assert_eq!(requests[3].path, "/api/v1/jobs/claim");
    assert!(
        !requests
            .iter()
            .any(|request| request.path.ends_with("/fail") || request.path.ends_with("/complete"))
    );
}

#[tokio::test]
async fn ceiling_release_refuses_terminal_failure_without_dropping_receipt() {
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
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let peer = Peer::start(
        vec![Reply::Json(200, json!({"status":"failed"}))],
        Uuid::new_v4(),
    )
    .await;
    let runner = checkpointed_runner(peer.client.clone(), journal.clone());
    assert_eq!(
        runner
            .resolve_failure(
                &job,
                &Settings::fixture(),
                &Error::new(Kind::PostFailureCeiling)
            )
            .await
            .unwrap_err()
            .kind,
        Kind::Protocol
    );
    let state = journal.state().unwrap();
    assert_eq!(state.records.len(), 1);
    assert_eq!(state.records[0].operation, "job.release");
    assert_eq!(state.campaign.unwrap().job.unwrap().job_id, job.job_id);
    assert_eq!(peer.finish().await.len(), 1);
}
