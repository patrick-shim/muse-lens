//! Read-only recovery classification and exact, explicit failed-job retry authorization.
use crate::{
    base::{
        cooldown::CooldownReadiness,
        error::{Error, Kind, Result},
    },
    records::journal::{RetryIdentity, State, retry_target},
    server::api::ApiClient,
};
use muselens_core::{
    contracts::jobs::JobFinalStatusResponse, photos::media::APPROVED_MODEL_MANIFEST,
};
use serde::Serialize;
use uuid::Uuid;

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
    job: &crate::records::journal::ActiveJob,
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
    job: &crate::records::journal::ActiveJob,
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
mod tests;
