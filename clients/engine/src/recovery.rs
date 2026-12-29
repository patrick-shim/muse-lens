//! Read-only recovery classification and exact, explicit failed-job retry authorization.
use crate::{
    api::ApiClient,
    error::{Error, Kind, Result},
    journal::State,
};
use muselens_core::{contracts::jobs::JobFinalStatusResponse, media::APPROVED_MODEL_MANIFEST};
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
    /// The server could not be asked.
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
    pub cooldown_readiness: CooldownReadiness,
    pub over: Option<Over>,
}

/// Why work that is kept here never goes on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Over {
    /// It is done, or the server ended it, and nothing of it is still on its way. What a request
    /// that was cut off came to changes nothing about that any more.
    Ended,
    /// The server has no such job for this computer, as after its database went back to an
    /// older backup. An unsettled receipt of that job can never be settled either.
    Unknown,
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

/// The work on one profile ended: the server ends it when the profile was switched off or
/// removed, and the app when it cannot go on there. A run of all profiles stopped then and told
/// why. When it is taken up again it goes on with the next one, and the next run looks at this
/// profile anew. It would otherwise stop at the same place for ever.
pub(crate) fn skipped(
    selected: Option<&str>,
    job: &crate::journal::ActiveJob,
    status: &JobFinalStatusResponse,
) -> bool {
    selected.is_none()
        && job.resolution_intent.is_none()
        && status.terminal
        && matches!(status.state.as_str(), "cancelled" | "failed")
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
    } else if matches!(status.state.as_str(), "leased" | "running") {
        // The word that this run ended was lost. The server ends it by itself in a moment.
        CooldownReadiness::PendingProcessing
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
        cooldown_readiness: if temporary
            && cooldown_target(state, APPROVED_MODEL_MANIFEST).is_some()
        {
            CooldownReadiness::TemporarilyUnverified
        } else {
            CooldownReadiness::Blocked
        },
        over: None,
    }
}

fn unknown(state: &State) -> Projection {
    Projection {
        over: Some(Over::Unknown),
        ..unavailable(state, false)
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
                unknown.code.clone_from(&error.code);
                unknown.because_of(&error)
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
        || !status.may_begin_again()
    {
        return Err(Error::new(Kind::RetryRefused));
    }
    Ok(())
}

pub async fn selection(api: &ApiClient, state: &State) -> Result<Projection> {
    let Some(campaign) = &state.campaign else {
        return Ok(Projection {
            recovery: None,
            cooldown_readiness: CooldownReadiness::Blocked,
            over: None,
        });
    };
    let mut selection = Selection {
        profile_username: campaign.profile_username.clone(),
        campaign_id: campaign.campaign_id,
        job_id: campaign.job.as_ref().map(|job| job.job_id),
        disposition: Disposition::Resumable,
    };
    // Resume asks the server first what became of the requests that were cut off.
    let unsettled = !state.records.is_empty();
    let mut cooldown_readiness = CooldownReadiness::Blocked;
    // Stopped between its last answer and its end.
    let mut over = campaign.exhausted.then_some(Over::Ended);
    if let Some(job) = &campaign.job {
        let status = match job_status(api, campaign.campaign_id, job.job_id).await {
            Ok(status) => status,
            Err(error) if error.is_not_found() => return Ok(unknown(state)),
            Err(error) if transient_status_read(&error) => return Ok(unavailable(state, true)),
            Err(_) if unsettled => {
                return Ok(Projection {
                    recovery: Some(selection),
                    cooldown_readiness,
                    over,
                });
            }
            // It is only shown here, and takes no other profile away.
            Err(error) if error.is_unread() => return Ok(unavailable(state, false)),
            Err(error) => return Err(error),
        };
        if cooldown_target(state, APPROVED_MODEL_MANIFEST).is_some() {
            cooldown_readiness =
                cooldown_status(campaign.profile_username.as_deref(), job, &status);
        }
        let identity = RetryIdentity {
            campaign_id: campaign.campaign_id,
            job_id: job.job_id,
        };
        selection.disposition = if skipped(campaign.profile_username.as_deref(), job, &status) {
            Disposition::Resumable
        } else if status.terminal && status.state.as_str() == "cancelled" {
            over = (status.processing.pending == 0).then_some(Over::Ended);
            Disposition::Cancelled
        } else if authorize_retry(state, &status, identity).is_ok() {
            Disposition::RetryableFailed
        } else {
            // Going on finds a way for all others, if need be with a new run, or says why not: the
            // owner may have paused it on the server.
            Disposition::Resumable
        };
    }
    Ok(Projection {
        recovery: Some(selection),
        cooldown_readiness,
        over,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        journal::{ActiveJob, Campaign, Record},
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
        let told = muselens_core::situations::Situation::ServerUnread;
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
            saved.campaign.as_mut().unwrap().processing_model_manifest =
                APPROVED_MODEL_MANIFEST.into();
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
}
