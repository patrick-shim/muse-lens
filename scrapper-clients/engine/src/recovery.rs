//! Read-only recovery classification and exact, explicit failed-job retry authorization.
use crate::{
    api::ApiClient,
    error::{Error, Kind, Result},
    journal::State,
};
use scrapper_core::{contracts::jobs::JobFinalStatusResponse, media::APPROVED_MODEL_MANIFEST};
use serde::Serialize;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryIdentity {
    pub campaign_id: Uuid,
    pub job_id: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Resumable,
    RetryableFailed,
    Cancelled,
    NeedsAttention,
}

#[derive(Clone, Serialize)]
pub struct Selection {
    pub profile_username: Option<String>,
    pub campaign_id: Uuid,
    pub job_id: Option<Uuid>,
    pub disposition: Disposition,
}

pub struct Projection {
    pub recovery: Option<Selection>,
    pub can_save_current: bool,
    pub cooldown_readiness: CooldownReadiness,
    /// The server ended this work and nothing of it is still on its way.
    pub ended: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CooldownReadiness {
    Ready,
    PendingProcessing,
    TemporarilyUnverified,
    Blocked,
}

pub(crate) fn cooldown_target<'a>(
    state: &'a State,
    model_manifest: &str,
) -> Option<(Option<&'a str>, RetryIdentity)> {
    let campaign = state.campaign.as_ref()?;
    // None for a run over all profiles.
    let profile = campaign.profile_username.as_deref();
    let job = campaign.job.as_ref()?;
    if campaign.exhausted
        || !state.records.is_empty()
        || campaign.processing_model_manifest != model_manifest
        || job.resolution_intent.is_some()
    {
        return None;
    }
    Some((
        profile,
        RetryIdentity {
            campaign_id: campaign.campaign_id,
            job_id: job.job_id,
        },
    ))
}

/// The server ends a job when its profile was switched off or removed. A run of all
/// profiles goes on with the next one.
pub(crate) fn skipped(
    selected: Option<&str>,
    job: &crate::journal::ActiveJob,
    status: &JobFinalStatusResponse,
) -> bool {
    selected.is_none()
        && job.resolution_intent.is_none()
        && status.terminal
        && status.state.as_str() == "cancelled"
}

pub(crate) fn transient_status_read(error: &Error) -> bool {
    matches!(error.kind, Kind::Transport | Kind::Service)
}

pub(crate) fn cooldown_status(
    selected: Option<&str>,
    job: &crate::journal::ActiveJob,
    status: &JobFinalStatusResponse,
) -> CooldownReadiness {
    if skipped(selected, job, status) {
        CooldownReadiness::Ready
    } else if status.state.as_str() != "queued" || status.terminal {
        CooldownReadiness::Blocked
    } else if status.processing.pending != 0 {
        CooldownReadiness::PendingProcessing
    } else {
        CooldownReadiness::Ready
    }
}

pub(crate) fn unavailable(state: &State, temporary: bool) -> Projection {
    Projection {
        recovery: state.campaign.as_ref().map(|campaign| Selection {
            profile_username: campaign.profile_username.clone(),
            campaign_id: campaign.campaign_id,
            job_id: campaign.job.as_ref().map(|job| job.job_id),
            disposition: Disposition::NeedsAttention,
        }),
        can_save_current: false,
        cooldown_readiness: if temporary
            && cooldown_target(state, APPROVED_MODEL_MANIFEST).is_some()
        {
            CooldownReadiness::TemporarilyUnverified
        } else {
            CooldownReadiness::Blocked
        },
        ended: false,
    }
}

pub async fn job_status(
    api: &ApiClient,
    campaign: Uuid,
    job: Uuid,
) -> Result<JobFinalStatusResponse> {
    let status: JobFinalStatusResponse = api
        .read(&format!("/api/v1/jobs/{job}/status"), None)
        .await
        .map_err(|error| {
            if error.kind == Kind::Protocol {
                let mut unknown = Error::new(Kind::RecoveryStatus);
                unknown.status = error.status;
                unknown
            } else {
                error
            }
        })?;
    if status.job_id != job || status.campaign_id != campaign {
        return Err(Error::new(Kind::RecoveryStatus));
    }
    Ok(status)
}

pub fn retry_target(state: &State, expected: RetryIdentity) -> Result<&str> {
    let campaign = state
        .campaign
        .as_ref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))?;
    let job = campaign
        .job
        .as_ref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))?;
    if campaign.campaign_id != expected.campaign_id
        || job.job_id != expected.job_id
        || campaign.exhausted
        || job.resolution_intent.is_some()
        || !state.records.is_empty()
    {
        return Err(Error::new(Kind::RetryRefused));
    }
    campaign
        .profile_username
        .as_deref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))
}

pub fn authorize_retry(
    state: &State,
    status: &JobFinalStatusResponse,
    expected: RetryIdentity,
) -> Result<()> {
    retry_target(state, expected)?;
    if status.campaign_id != expected.campaign_id
        || status.job_id != expected.job_id
        || !status.terminal
        || status.state.as_str() != "failed"
        || status.processing.pending != 0
    {
        return Err(Error::new(Kind::RetryRefused));
    }
    Ok(())
}

pub async fn selection(api: &ApiClient, state: &State) -> Result<Projection> {
    let Some(campaign) = &state.campaign else {
        return Ok(Projection {
            recovery: None,
            can_save_current: false,
            cooldown_readiness: CooldownReadiness::Blocked,
            ended: false,
        });
    };
    let mut can_save_current = !campaign.exhausted && state.records.is_empty();
    let mut selection = Selection {
        profile_username: campaign.profile_username.clone(),
        campaign_id: campaign.campaign_id,
        job_id: campaign.job.as_ref().map(|job| job.job_id),
        disposition: Disposition::Resumable,
    };
    // Resume owns the existing read-only receipt reconciliation, never Retry.
    if !state.records.is_empty() {
        return Ok(Projection {
            recovery: Some(selection),
            can_save_current: false,
            cooldown_readiness: CooldownReadiness::Blocked,
            ended: false,
        });
    }
    let mut cooldown_readiness = CooldownReadiness::Blocked;
    let mut ended = false;
    if let Some(job) = &campaign.job {
        let status = match job_status(api, campaign.campaign_id, job.job_id).await {
            Ok(status) => status,
            Err(error) if transient_status_read(&error) => return Ok(unavailable(state, true)),
            Err(error) => return Err(error),
        };
        if cooldown_target(state, APPROVED_MODEL_MANIFEST).is_some() {
            cooldown_readiness =
                cooldown_status(campaign.profile_username.as_deref(), job, &status);
        }
        can_save_current &= !matches!(status.state.as_str(), "leased" | "running");
        selection.disposition = if status.state.as_str() == "paused"
            || (!status.terminal
                && job.resolution_intent.is_some()
                && status.state.as_str() != "processing")
        {
            Disposition::NeedsAttention
        } else if skipped(campaign.profile_username.as_deref(), job, &status) {
            Disposition::Resumable
        } else if status.terminal && status.state.as_str() == "cancelled" {
            ended = status.processing.pending == 0;
            Disposition::Cancelled
        } else if status.terminal && status.state.as_str() == "failed" {
            if job.resolution_intent.as_deref() == Some("park_profile") {
                Disposition::Resumable
            } else if authorize_retry(
                state,
                &status,
                RetryIdentity {
                    campaign_id: campaign.campaign_id,
                    job_id: job.job_id,
                },
            )
            .is_ok()
            {
                Disposition::RetryableFailed
            } else {
                Disposition::NeedsAttention
            }
        } else {
            Disposition::Resumable
        };
    }
    Ok(Projection {
        recovery: Some(selection),
        can_save_current,
        cooldown_readiness,
        ended,
    })
}

/// A move never executes/reconciles network mutations. Uncertain receipts or
/// an authoritative live browser run must first settle through normal Resume.
pub async fn authorize_transition(
    api: &ApiClient,
    state: &State,
    expected: crate::saved_runs::Identity,
) -> Result<()> {
    if !expected.matches(state) || !state.records.is_empty() {
        return Err(Error::new(Kind::SavedRunRefused));
    }
    if let Some(job) = state
        .campaign
        .as_ref()
        .and_then(|campaign| campaign.job.as_ref())
    {
        let status = job_status(api, expected.campaign_id, job.job_id).await?;
        if matches!(status.state.as_str(), "leased" | "running") {
            return Err(Error::new(Kind::SavedRunRefused));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        journal::{ActiveJob, Campaign, Record},
        test_http::{Peer, Reply},
    };
    use scrapper_core::contracts::Validate;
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
            (CooldownReadiness::Blocked, Disposition::NeedsAttention),
        ] {
            let projection = selection(&peer.client, &saved).await.unwrap();
            assert_eq!(projection.cooldown_readiness, readiness);
            assert_eq!(projection.recovery.unwrap().disposition, disposition);
        }
        for kind in [Kind::RecoveryStatus, Kind::Authentication] {
            assert!(
                matches!(selection(&peer.client, &saved).await, Err(error) if error.kind == kind)
            );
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
            ("paused", 0, false, true, Disposition::NeedsAttention),
            ("paused", 0, true, true, Disposition::NeedsAttention),
            ("queued", 0, true, true, Disposition::NeedsAttention),
            ("leased", 0, true, true, Disposition::NeedsAttention),
            ("running", 0, true, true, Disposition::NeedsAttention),
            ("processing", 1, true, true, Disposition::Resumable),
            ("failed", 0, true, false, Disposition::Resumable),
            ("cancelled", 0, false, true, Disposition::Cancelled),
            ("cancelled", 1, false, false, Disposition::Resumable),
            ("failed", 1, false, true, Disposition::NeedsAttention),
            ("failed", 0, false, false, Disposition::NeedsAttention),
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
    async fn pending_receipts_keep_reconciliation_and_unavailable_status_never_enables_retry() {
        let (mut saved, expected) = saved();
        saved.records.push(Record {
            request_id: Uuid::new_v4(),
            run_identity: saved
                .campaign
                .as_ref()
                .unwrap()
                .job
                .as_ref()
                .unwrap()
                .run_id,
            operation: "post.resume".into(),
            request_sha256: "b".repeat(64),
            created_at: "2026-01-01T00:00:00Z".into(),
            response_binding: None,
        });
        saved
            .campaign
            .as_mut()
            .unwrap()
            .job
            .as_mut()
            .unwrap()
            .resolution_intent = Some("park_profile".into());
        let peer = Peer::start(vec![], Uuid::new_v4()).await;
        let projection = selection(&peer.client, &saved).await.unwrap();
        assert_eq!(
            projection.recovery.unwrap().disposition,
            Disposition::Resumable
        );
        assert_eq!(projection.cooldown_readiness, CooldownReadiness::Blocked);
        assert!(peer.finish().await.is_empty());
        assert!(retry_target(&saved, expected).is_err());
        saved.records.clear();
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
    async fn moving_checks_server_lease_without_changing_recovery_disposition() {
        for kind in [
            "leased",
            "running",
            "queued",
            "paused",
            "processing",
            "failed",
            "succeeded",
            "cancelled",
        ] {
            let (saved, expected) = saved();
            let pending = u64::from(kind == "processing");
            let peer = Peer::start(
                vec![
                    Reply::Json(200, status(expected, kind, pending)),
                    Reply::Json(200, status(expected, kind, pending)),
                ],
                Uuid::new_v4(),
            )
            .await;
            let projection = selection(&peer.client, &saved).await.unwrap();
            let allowed = !matches!(kind, "leased" | "running");
            assert_eq!(projection.can_save_current, allowed);
            assert_eq!(
                authorize_transition(
                    &peer.client,
                    &saved,
                    crate::saved_runs::Identity {
                        campaign_id: expected.campaign_id,
                        job_id: Some(expected.job_id)
                    }
                )
                .await
                .is_ok(),
                allowed
            );
            let requests = peer.finish().await;
            assert_eq!(requests.len(), 2);
            assert!(requests.iter().all(|request| request.authenticated
                && request.idempotency.is_none()
                && request.body.is_null()
                && request.path.ends_with("/status")));
        }
    }
    #[tokio::test]
    async fn move_refuses_stale_optional_job_and_unsettled_receipts_without_http() {
        let (mut saved, expected) = saved();
        let peer = Peer::start(vec![], Uuid::new_v4()).await;
        assert!(
            authorize_transition(
                &peer.client,
                &saved,
                crate::saved_runs::Identity {
                    campaign_id: expected.campaign_id,
                    job_id: None
                }
            )
            .await
            .is_err()
        );
        saved.records.push(Record {
            request_id: Uuid::new_v4(),
            run_identity: Uuid::new_v4(),
            operation: "job.claim".into(),
            request_sha256: "b".repeat(64),
            created_at: "2026-01-01T00:00:00Z".into(),
            response_binding: None,
        });
        let projection = selection(&peer.client, &saved).await.unwrap();
        assert!(!projection.can_save_current);
        assert!(
            authorize_transition(
                &peer.client,
                &saved,
                crate::saved_runs::Identity {
                    campaign_id: expected.campaign_id,
                    job_id: Some(expected.job_id)
                }
            )
            .await
            .is_err()
        );
        assert!(peer.finish().await.is_empty());
    }
}
