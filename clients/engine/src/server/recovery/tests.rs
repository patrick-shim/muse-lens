use super::*;
use crate::{
    records::journal::{ActiveJob, Campaign, Record},
    test_http::{Peer, Reply},
};
use muselens_core::contracts::Validate;
use serde_json::json;

pub fn saved() -> (State, RetryIdentity) {
    let expected = RetryIdentity {
        campaign_id: Uuid::new_v4(),
        job_id: Uuid::new_v4(),
    };
    (
        State {
            version: 3,
            records: Vec::new(),
            campaign: Some(Campaign {
                campaign_id: expected.campaign_id,
                profile_username: Some("fixture_profile".into()),
                exhausted: false,
                processing_model_manifest: "a".repeat(64),
                processing_upgrade: None,
                job: Some(ActiveJob {
                    job_id: expected.job_id,
                    run_id: Uuid::new_v4(),
                    lease_expires_at: "2026-01-01T00:00:00.000000Z".into(),
                    resolution_intent: None,
                }),
            }),
        },
        expected,
    )
}
fn status(expected: RetryIdentity, state: &str, pending: u64) -> serde_json::Value {
    json!({"job_id":expected.job_id,"campaign_id":expected.campaign_id,"state":state,
            "terminal":(["failed","succeeded","cancelled"].contains(&state)),"browser_sealed":false,
            "processing":{"succeeded":119,"filtered":18,"pending":pending,"failed":0,"total":137+pending}})
}
#[tokio::test]
async fn cooldown_readiness_requires_exact_eligible_current_and_settled_server_status() {
    let (mut saved, expected) = saved();
    saved.campaign.as_mut().unwrap().processing_model_manifest = APPROVED_MODEL_MANIFEST.into();
    let mut foreign = status(expected, "queued", 0);
    foreign["job_id"] = json!(Uuid::new_v4());
    let peer = Peer::start(
        vec![
            Reply::Json(200, status(expected, "queued", 0)),
            Reply::Json(200, status(expected, "queued", 1)),
            Reply::Json(
                503,
                json!({"code":"service_unavailable","message":"Fixture outage."}),
            ),
            Reply::Json(200, status(expected, "paused", 0)),
            Reply::Json(200, foreign),
            Reply::Json(
                401,
                json!({"code":"invalid_agent_credential","message":"Fixture refusal."}),
            ),
        ],
        Uuid::new_v4(),
    )
    .await;
    for (readiness, disposition) in [
        (CooldownReadiness::Ready, Disposition::Resumable),
        (CooldownReadiness::PendingProcessing, Disposition::Resumable),
        (
            CooldownReadiness::TemporarilyUnverified,
            Disposition::NeedsAttention,
        ),
        (CooldownReadiness::Blocked, Disposition::Resumable),
    ] {
        let projection = selection(&peer.client, &saved).await.unwrap();
        assert_eq!(projection.cooldown_readiness, readiness);
        assert_eq!(projection.recovery.unwrap().disposition, disposition);
    }
    for kind in [Kind::RecoveryStatus, Kind::Authentication] {
        assert!(matches!(selection(&peer.client, &saved).await, Err(error) if error.kind == kind));
    }
    assert_eq!(
        unavailable(&saved, true).cooldown_readiness,
        CooldownReadiness::TemporarilyUnverified
    );
    assert_eq!(
        unavailable(&saved, false).cooldown_readiness,
        CooldownReadiness::Blocked
    );
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 6);
    assert!(requests.iter().all(|request| request.authenticated
        && request.body.is_null()
        && request.idempotency.is_none()
        && request.path.ends_with("/status")));

    for reason in ["model", "exhausted", "intent", "no_job"] {
        let mut state = saved.clone();
        let campaign = state.campaign.as_mut().unwrap();
        match reason {
            "model" => campaign.processing_model_manifest = "a".repeat(64),
            "exhausted" => campaign.exhausted = true,
            "intent" => {
                campaign.job.as_mut().unwrap().resolution_intent = Some("park_profile".into())
            }
            _ => campaign.job = None,
        }
        assert!(
            cooldown_target(&state, APPROVED_MODEL_MANIFEST).is_none(),
            "{reason}"
        );
        assert_eq!(
            unavailable(&state, true).cooldown_readiness,
            CooldownReadiness::Blocked
        );
    }
}
#[tokio::test]
async fn actual_failed_checkpoint_projects_retry_without_a_mutation() {
    let (saved, expected) = saved();
    let peer = Peer::start(
        vec![Reply::Json(200, status(expected, "failed", 0))],
        Uuid::new_v4(),
    )
    .await;
    let value = selection(&peer.client, &saved)
        .await
        .unwrap()
        .recovery
        .unwrap();
    assert_eq!(value.disposition, Disposition::RetryableFailed);
    assert_eq!(value.campaign_id, expected.campaign_id);
    assert_eq!(value.job_id, Some(expected.job_id));
    assert_eq!(
        serde_json::to_value(value)
            .unwrap()
            .as_object()
            .unwrap()
            .len(),
        4
    );
    let requests = peer.finish().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        format!("/api/v1/jobs/{}/status", expected.job_id)
    );
    assert!(requests[0].idempotency.is_none());
}
#[tokio::test]
async fn dispositions_preserve_valid_settlement_and_refuse_unsafe_retry() {
    for (kind, pending, park, targeted, expected_disposition) in [
        ("succeeded", 0, false, false, Disposition::Resumable),
        ("queued", 0, false, true, Disposition::Resumable),
        ("paused", 0, false, true, Disposition::Resumable),
        ("paused", 0, true, true, Disposition::Resumable),
        ("queued", 0, true, true, Disposition::Resumable),
        ("leased", 0, true, true, Disposition::Resumable),
        ("running", 0, true, true, Disposition::Resumable),
        ("processing", 1, true, true, Disposition::Resumable),
        ("failed", 0, true, false, Disposition::Resumable),
        ("cancelled", 0, false, true, Disposition::Cancelled),
        ("cancelled", 1, false, false, Disposition::Resumable),
        ("failed", 1, false, true, Disposition::Resumable),
        ("failed", 0, false, false, Disposition::Resumable),
        ("failed", 1, false, false, Disposition::Resumable),
    ] {
        let (mut saved, expected) = saved();
        let campaign = saved.campaign.as_mut().unwrap();
        if !targeted {
            campaign.profile_username = None;
        }
        if park {
            campaign.job.as_mut().unwrap().resolution_intent = Some("park_profile".into());
        }
        let peer = Peer::start(
            vec![Reply::Json(200, status(expected, kind, pending))],
            Uuid::new_v4(),
        )
        .await;
        assert_eq!(
            selection(&peer.client, &saved)
                .await
                .unwrap()
                .recovery
                .unwrap()
                .disposition,
            expected_disposition
        );
        assert_eq!(peer.finish().await.len(), 1);
    }
}
#[tokio::test]
async fn unavailable_status_never_enables_retry() {
    let (saved, _) = saved();
    let peer = Peer::start(
        vec![Reply::Json(
            503,
            json!({"code":"service_unavailable","message":"Temporary fixture outage."}),
        )],
        Uuid::new_v4(),
    )
    .await;
    assert_eq!(
        selection(&peer.client, &saved)
            .await
            .unwrap()
            .recovery
            .unwrap()
            .disposition,
        Disposition::NeedsAttention
    );
    peer.finish().await;
}
/// It is only shown, and the other profiles have to be shown as well.
#[tokio::test]
async fn a_status_that_cannot_be_read_takes_only_its_own_run_away() {
    let (saved, expected) = saved();
    let mut unread = status(expected, "failed", 0);
    unread["processing"]["total"] = json!(-1);
    let peer = Peer::start(
        vec![Reply::Json(200, unread.clone()), Reply::Json(200, unread)],
        Uuid::new_v4(),
    )
    .await;
    let projection = selection(&peer.client, &saved).await.unwrap();
    let kept = projection.recovery.unwrap().disposition;
    assert_eq!(kept, Disposition::NeedsAttention);
    assert_eq!(projection.over, None);
    // Where the status decides, the error says what it is.
    let error = job_status(&peer.client, expected.campaign_id, expected.job_id)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::RecoveryStatus);
    assert_eq!(
        error.misfit(),
        Some("JobFinalStatusResponse.processing.total:minimum")
    );
    let told = muselens_core::base::situations::Situation::ServerUnread;
    assert_eq!(error.situation(), told);
    peer.finish().await;
}
#[tokio::test]
async fn wrong_server_binding_is_fatal_and_cannot_authorize_retry() {
    let (saved, expected) = saved();
    let mut wrong = status(expected, "failed", 0);
    wrong["campaign_id"] = json!(Uuid::new_v4());
    let peer = Peer::start(vec![Reply::Json(200, wrong.clone())], Uuid::new_v4()).await;
    assert!(
        matches!(selection(&peer.client,&saved).await,Err(error) if error.kind==Kind::RecoveryStatus)
    );
    peer.finish().await;
    let status = JobFinalStatusResponse::decode(wrong).unwrap();
    assert!(authorize_retry(&saved, &status, expected).is_err());
}
#[test]
fn authorization_requires_exact_settled_targeted_failed_job() {
    let (saved, expected) = saved();
    let failed = JobFinalStatusResponse::decode(status(expected, "failed", 0)).unwrap();
    authorize_retry(&saved, &failed, expected).unwrap();
    for kind in ["succeeded", "cancelled", "queued", "processing"] {
        let other = JobFinalStatusResponse::decode(status(expected, kind, 0)).unwrap();
        assert!(authorize_retry(&saved, &other, expected).is_err());
    }
    assert!(
        authorize_retry(
            &saved,
            &failed,
            RetryIdentity {
                job_id: Uuid::new_v4(),
                ..expected
            }
        )
        .is_err()
    );
    let pending = JobFinalStatusResponse::decode(status(expected, "failed", 1)).unwrap();
    assert!(authorize_retry(&saved, &pending, expected).is_err());
}
#[tokio::test]
async fn a_request_that_was_cut_off_stands_in_nobodys_way() {
    for (kind, pending, disposition, over) in [
        ("leased", 0, Disposition::Resumable, None),
        ("running", 0, Disposition::Resumable, None),
        ("queued", 0, Disposition::Resumable, None),
        ("paused", 0, Disposition::Resumable, None),
        ("processing", 1, Disposition::Resumable, None),
        ("succeeded", 0, Disposition::Resumable, None),
        ("failed", 0, Disposition::RetryableFailed, None),
        ("failed", 1, Disposition::Resumable, None),
        ("cancelled", 0, Disposition::Cancelled, Some(Over::Ended)),
        ("cancelled", 1, Disposition::Cancelled, None),
        ("away", 0, Disposition::NeedsAttention, None),
    ] {
        // The run that rested goes on by itself, whatever its end cut off.
        let readiness = match kind {
            "leased" | "running" => CooldownReadiness::PendingProcessing,
            "queued" => CooldownReadiness::Ready,
            "away" => CooldownReadiness::TemporarilyUnverified,
            _ => CooldownReadiness::Blocked,
        };
        let (mut saved, expected) = saved();
        saved.campaign.as_mut().unwrap().processing_model_manifest = APPROVED_MODEL_MANIFEST.into();
        saved.records.push(Record {
            request_id: Uuid::new_v4(),
            run_identity: Uuid::new_v4(),
            operation: "post.resume".into(),
            request_sha256: "b".repeat(64),
            created_at: "2026-01-01T00:00:00Z".into(),
            response_binding: None,
        });
        let reply = if kind == "away" {
            Reply::Json(
                503,
                json!({"code":"service_unavailable","message":"Fixture outage."}),
            )
        } else {
            Reply::Json(200, status(expected, kind, pending))
        };
        let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
        let projection = selection(&peer.client, &saved).await.unwrap();
        assert_eq!(
            projection.recovery.unwrap().disposition,
            disposition,
            "{kind}"
        );
        assert_eq!(projection.over, over, "{kind}");
        assert_eq!(projection.cooldown_readiness, readiness, "{kind}");
        peer.finish().await;
    }
}
/// The app ended between the last answer of the server and the end of the run.
#[tokio::test]
async fn a_finished_run_is_not_kept() {
    let (mut saved, _) = saved();
    let campaign = saved.campaign.as_mut().unwrap();
    campaign.exhausted = true;
    campaign.job = None;
    let peer = Peer::start(vec![], Uuid::new_v4()).await;
    let projection = selection(&peer.client, &saved).await.unwrap();
    assert_eq!(projection.over, Some(Over::Ended));
    assert!(peer.finish().await.is_empty());
}
