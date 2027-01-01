//! Finite campaign ownership, exact receipt recovery and fenced job lifecycle.
mod answers;
mod claims;
mod connecting;
mod enrollment;
mod failure;
mod job;
mod last_run;
mod listing;
pub(crate) mod make_way;
mod passing;
mod posts;
mod remedies;
mod resuming;
pub mod runtime;
mod skipping;
mod turns;

use crate::{
    app::{
        bootstrap::{self, Bootstrap, ControlPlane},
        pipe::NativePipe,
        progress::{AcquisitionSkip, Phase, Update},
        server_address::ConnectionCode,
    },
    base::{
        cooldown::CooldownReadiness,
        error::{Error, Kind, Result},
        strict_json,
    },
    campaign::{
        make_way::MakeWay,
        runtime::{BROWSER, Runtime, pace_file, state_paths},
    },
    instagram::browser::{
        Browser, discovery,
        workflow::{self, CheckpointProfile, PostOutcome, Work},
    },
    pace::{
        permits::{Begun, Pace},
        settings::{Settings, mutation},
    },
    photos::media,
    platform::{Current, Platform},
    records::{
        journal::{
            AcquisitionSkipExpectation, Journal, OwnershipSkipExpectation,
            ProcessingUpgradeExpectation, ReceiptBinding, RetryIdentity, StateLock, envelope,
            retry_target,
        },
        saved_runs,
    },
    server::{
        api::{ApiClient, Mutation},
        lease::{Lease, lease_body},
        recovery,
    },
    waiting::{cancellation::Cancellation, power::Awake, wake},
};
use answers::*;
use chrono::Utc;
pub use enrollment::enroll;
use listing::*;
use muselens_core::contracts::{
    Validate,
    agents::{AgentHeartbeatResponse, EnrollmentRequest, EnrollmentResponse},
    discovery::{PostDeferResponse, PostDeferResponseState},
    jobs::{ClaimResponse, JobFinalStatusResponse, JobStatusResponse, ResumeDiscoveryMode},
    updates::SERVER_UPDATING,
};
use muselens_core::{
    base::{
        contract::{self, Contract},
        situations::News,
    },
    collection::pace::WaitReason,
};
use reqwest::Method;
use resuming::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::sync::OnceCell;
use uuid::Uuid;

/// Seconds after which a run that ended without a goodbye holds nothing any more: the lease of
/// the server and some room.
const OWN_RUN_ENDS: f64 = 150.0;
const OWN_RUN_ENDING: &str = "own_run_ending";

struct Runner {
    api: ApiClient,
    runtime: Runtime,
    journal: Arc<Journal>,
    pipe: Arc<NativePipe>,
    cancel: Cancellation,
    pace: Arc<Pace>,
    awake: Awake,
    /// The last sleep after which a job was started again.
    restarted: Option<wake::Mark>,
    /// How many profiles were passed over one after another. The profiles are not to blame for
    /// many.
    passed_in_a_row: u32,
    /// The owner was asked whose the present profile is before its job began, and has not said.
    already_asked: bool,
    /// The job whose posts were gone through once more, because the server refused its end.
    looked_again: Option<Uuid>,
    /// The server had nothing left of a run of before, so this one has looked at no profile.
    nothing_left: bool,
    /// The app collects several profiles in turn, and this run is one visit to one of them.
    visit: bool,
    unread: failure::Unread,
    make_way: MakeWay,
    summary: BTreeMap<String, u64>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClaimContext {
    Execution,
    HistoricalReceipt,
}
impl Runner {
    async fn status(&self, job: Uuid, campaign: Uuid) -> Result<JobFinalStatusResponse> {
        recovery::job_status(&self.api, campaign, job).await
    }
    async fn terminal(
        &self,
        job: Uuid,
        campaign: Uuid,
        poll: f64,
    ) -> Result<JobFinalStatusResponse> {
        self.pipe
            .progress(Update::Phase(Phase::Verification))
            .await?;
        let mut prior = None;
        loop {
            self.cancel.check()?;
            match self.status(job, campaign).await {
                Ok(status) => {
                    self.pipe
                        .progress(Update::Processing(&status.processing))
                        .await?;
                    let fingerprint = (
                        status.state.as_str().to_owned(),
                        status.processing.pending,
                        status.processing.succeeded,
                        status.processing.filtered,
                        status.processing.failed,
                        status.processing.total,
                    );
                    if prior.as_ref() != Some(&fingerprint) {
                        self.pipe.event(&format!("Server processing: {} (pending={}, saved={}, filtered={}, failed={}, total={}).",fingerprint.0,fingerprint.1,fingerprint.2,fingerprint.3,fingerprint.4,fingerprint.5),false).await?;
                        prior = Some(fingerprint);
                    }
                    if status.terminal {
                        return Ok(status);
                    }
                }
                Err(error) if error.kind == Kind::Transport => {}
                Err(error) => return Err(error),
            }
            self.wait(poll).await?;
        }
    }
    async fn refresh_progress(&self, job: &ClaimResponse) -> Result<()> {
        match self.status(job.job_id, job.campaign_id).await {
            Ok(status) => {
                self.pipe
                    .progress(Update::Processing(&status.processing))
                    .await
            }
            // It is only shown.
            Err(error)
                if matches!(error.kind, Kind::Transport | Kind::Service) || error.is_unread() =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    /// Waits for the server, for a place or for the end of a lease. The computer may sleep
    /// meanwhile.
    async fn wait(&self, seconds: f64) -> Result<()> {
        self.awake.wait(seconds, &self.cancel).await
    }
    /// The profile and the new run of work that failed for good.
    async fn retry(&self, expected: RetryIdentity) -> Result<(String, Uuid)> {
        self.cancel.check()?;
        let saved = self.journal.state()?;
        let profile = retry_target(&saved, expected)?.to_owned();
        let status = self.status(expected.job_id, expected.campaign_id).await?;
        recovery::authorize_retry(&saved, &status, expected)?;
        self.cancel.check()?;
        let campaign = self
            .journal
            .prepare_retry(expected, &self.runtime.readiness.model_manifest)?;
        self.pipe.event("Failed recovery was archived privately. Starting a fresh campaign for the same profile using current policy; accepted server history is preserved.", false).await?;
        Ok((profile, campaign))
    }
    fn add(&mut self, key: &str, count: u64) {
        *self.summary.entry(key.to_owned()).or_default() += count;
    }
}
/// What a run begins or goes on with.
#[derive(Default)]
pub struct Going {
    pub profile: Option<String>,
    pub campaign: Option<Uuid>,
    /// It goes on by itself, with this job.
    pub expected_job: Option<Uuid>,
    /// The owner was asked whose this profile is, and said that it still is the same person.
    pub same_profile: Option<String>,
    /// The owner asked for this run just now.
    pub asked: bool,
    /// The app collects several profiles in turn, and this run is one visit to one of them.
    pub visit: bool,
}
pub async fn run(
    path: &Path,
    pipe: Arc<NativePipe>,
    going: Going,
    name: Option<&str>,
    cancel: Cancellation,
) -> Result<BTreeMap<String, u64>> {
    execute(path, pipe, Invocation::Resume(going), name, cancel).await
}

pub async fn retry(
    path: &Path,
    pipe: Arc<NativePipe>,
    expected: RetryIdentity,
    (asked, visit): (bool, bool),
    name: Option<&str>,
    cancel: Cancellation,
) -> Result<BTreeMap<String, u64>> {
    let retry = Invocation::Retry(expected, asked, visit);
    execute(path, pipe, retry, name, cancel).await
}

enum Invocation {
    Resume(Going),
    /// With whether the owner asked for it, and whether it is a visit.
    Retry(RetryIdentity, bool, bool),
}

async fn execute(
    path: &Path,
    pipe: Arc<NativePipe>,
    invocation: Invocation,
    name: Option<&str>,
    cancel: Cancellation,
) -> Result<BTreeMap<String, u64>> {
    let bootstrap = bootstrap::load(path)?;
    let runtime = Runtime::detect(&pipe, name).await?;
    let state = state_paths(&bootstrap)?;
    let _owner = StateLock::acquire(
        &state.join("campaign-run.lock"),
        true,
        Duration::from_secs(1),
    )?;
    runtime::tell_damaged(&pipe, saved_runs::set_damaged_aside(state)?).await?;
    let staging = state.join("staging");
    let journal = Arc::new(Journal::open(state.join("protocol-outbox.json"))?);
    let api = ApiClient::enrolled(&bootstrap)?.with_trace(pipe.clone());
    let pace = Arc::new(Pace::open(&api, pipe.clone(), pace_file(&bootstrap)?)?);
    let mut runner = Runner {
        api,
        pace,
        awake: Awake::working(),
        restarted: None,
        passed_in_a_row: 0,
        already_asked: false,
        looked_again: None,
        nothing_left: false,
        visit: match &invocation {
            Invocation::Resume(going) => going.visit,
            Invocation::Retry(_, _, visit) => *visit,
        },
        unread: Default::default(),
        make_way: MakeWay::default(),
        runtime,
        journal,
        pipe,
        cancel,
        summary: [
            "campaigns",
            "jobs",
            "posts",
            "photos_uploaded",
            "slides_reused",
            "videos_declared",
            "posts_deferred",
            "posts_left",
            "posts_outside_date_window",
        ]
        .into_iter()
        .map(|key| (key.to_owned(), 0))
        .collect(),
    };
    let allow_queued_profile = matches!(&invocation, Invocation::Resume(_));
    let (profile, id, expected_job, asked) = match invocation {
        Invocation::Resume(going) => {
            if let (Some(campaign), Some(profile)) = (going.campaign, &going.same_profile) {
                runner.journal.answer_whose(campaign, profile)?;
            }
            (
                going.profile,
                going.campaign,
                going.expected_job,
                going.asked,
            )
        }
        Invocation::Retry(expected, asked, _) => {
            match runner.retry(expected).await {
                Ok((profile, campaign)) => (Some(profile), Some(campaign), None, asked),
                // The work is not as the app saw it. Going on finds out how it is.
                Err(error) if error.kind == Kind::RetryRefused => (None, None, None, asked),
                Err(error) => return Err(error),
            }
        }
    };
    // Whether it goes on by itself after a rest, and not because the owner just said so.
    let alone = expected_job.is_some();
    let mut expected_job = expected_job;
    if let Some(job) = expected_job {
        let id = id.ok_or_else(|| Error::new(Kind::RecoveryStatus))?;
        match runner
            .authorize_first_auto_resume(profile.as_deref(), id, job)
            .await
        {
            Ok(()) => {}
            // The job is not as it was. The ordinary way finds out what became of it.
            Err(error) if error.kind == Kind::RecoveryStatus => expected_job = None,
            Err(error) => return Err(error),
        }
    }
    let begun = match expected_job {
        Some(_) => Begun::Resumed,
        None if asked => Begun::Asked,
        None => Begun::Unasked,
    };
    let has_job = runner
        .journal
        .state()?
        .campaign
        .is_some_and(|campaign| campaign.job.is_some());
    runner.pace.start(begun, has_job, &runner.cancel).await?;
    let bridge = expected_job.is_none()
        && profile.is_none()
        && runner
            .journal
            .state()?
            .campaign
            .as_ref()
            .is_some_and(|campaign| campaign.profile_username.is_some());
    media::reclaim(&staging)?;
    let by_owner = !alone;
    let done = runner
        .campaign_or_anew(
            profile,
            id,
            &staging,
            expected_job,
            (allow_queued_profile, by_owner),
        )
        .await;
    let done = match done {
        Ok(()) if bridge => runner.campaign(None, None, &staging, None, false).await,
        done => done,
    };
    if let Err(error) = done {
        let phase = if matches!(error.kind, Kind::Cancelled | Kind::Stopped) {
            Phase::Stopped
        } else {
            Phase::NeedsAttention
        };
        let _ = runner.pipe.progress(Update::Phase(phase)).await;
        return Err(error);
    }
    Ok(runner.summary)
}
#[cfg(all(test, unix))]
mod sleep_tests;
#[cfg(all(test, unix))]
mod tests;
