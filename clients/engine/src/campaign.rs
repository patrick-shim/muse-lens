//! Finite campaign ownership, exact receipt recovery and fenced job lifecycle.
use crate::{
    api::{ApiClient, Mutation},
    bootstrap::{self, Bootstrap, ControlPlane},
    browser::{
        Browser,
        discovery::{self, mutation},
        settings::Settings,
        workflow::{self, CheckpointProfile, PostOutcome, Work},
    },
    error::{Error, Kind, Result},
    journal::{
        AcquisitionSkipExpectation, Journal, OwnershipSkipExpectation,
        ProcessingUpgradeExpectation, ReceiptBinding, StateLock, envelope,
    },
    lease::{Cancellation, Lease, lease_body},
    make_way::MakeWay,
    media,
    pace::Pace,
    pipe::NativePipe,
    platform::{Current, Platform},
    power::Awake,
    progress::{AcquisitionSkip, Phase, Update},
    recovery::{self, RetryIdentity},
    runtime::{BROWSER, Runtime, pace_file, state_paths},
    server_address::ConnectionCode,
    strict_json, wake,
};
use chrono::Utc;
use muselens_core::contracts::{
    Validate,
    agents::{AgentHeartbeatResponse, EnrollmentResponse},
    discovery::{PostDeferResponse, PostDeferResponseState},
    jobs::{
        ClaimResponse, JobFinalStatusResponse, JobStatusResponse, ProcessingUpgradeRequest,
        ResumeDiscoveryMode,
    },
    updates::SERVER_UPDATING,
};
use muselens_core::situations::News;
use reqwest::Method;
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
    make_way: MakeWay,
    summary: BTreeMap<String, u64>,
}
/// What a sleep can break. Everything else is an answer, and stays one.
fn sleep_can_cause(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::LeaseLost
            | Kind::Transport
            | Kind::Service
            | Kind::Pipe
            | Kind::PipeTimeout
            | Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Grid
            | Kind::Publication
            | Kind::Media
            | Kind::Download
            | Kind::Analysis
    )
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
            Err(error) if matches!(error.kind, Kind::Transport | Kind::Service) => Ok(()),
            Err(error) => Err(error),
        }
    }
    /// Whether a job stopped only because the computer slept. It then continues by itself.
    /// A page that fails again after the restart is a failure like any other.
    fn slept_through(&self, error: &Error) -> bool {
        sleep_can_cause(error.kind)
            && wake::recent()
            && (matches!(error.kind, Kind::LeaseLost | Kind::Transport)
                || self.restarted != Some(wake::mark()))
    }
    /// A page or a photo that failed because there is no way to Instagram. No post is to blame
    /// for it, so none is put off, and the job uses up no attempt.
    async fn or_network_away(&self, error: Error) -> Error {
        let unreachable = match error.kind {
            Kind::Transport => error.is_photo_download(),
            _ if error.is_grid_route_refusal() => false,
            Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Grid
            | Kind::Publication
            | Kind::Media
            | Kind::Download
            | Kind::PipeTimeout
            | Kind::PostFailureCeiling => crate::pace::Host::facts(&*self.pipe)
                .await
                .is_ok_and(|facts| facts.unreachable),
            _ => false,
        };
        if unreachable {
            Error::new(Kind::NetworkAway)
        } else {
            error
        }
    }
    /// Once a job continues after a sleep, a lost answer never ends it either.
    fn asleep_or_away(&self, error: &Error, continuing: bool) -> bool {
        self.slept_through(error)
            || (continuing && matches!(error.kind, Kind::Transport | Kind::Service))
    }
    /// Wait for the server, settle what it did not answer and learn whether the job is
    /// still there for this computer. The caller then claims it again.
    async fn continue_after_sleep(&mut self, campaign: Uuid) -> Result<()> {
        self.restarted = Some(wake::mark());
        self.pipe
            .news(if wake::recent() { News::Woke } else { News::ServerRenewed },None,
                if wake::recent() {
                    "The computer slept. The same job continues by itself as soon as the server answers."
                } else {
                    "The server is being renewed. The same job continues by itself as soon as it answers."
                },
                false,
            )
            .await?;
        let mut pauses = wake::Pauses::new();
        let mut told = false;
        loop {
            self.wait(pauses.next()).await?;
            let settled = match self.reconcile(campaign).await {
                Ok(()) => self.recover(campaign).await,
                Err(error) => Err(error),
            };
            let unreachable = matches!(&settled, Err(error)
                if matches!(error.kind, Kind::Transport | Kind::Service));
            // The window lets the computer sleep meanwhile, as the engine does.
            if unreachable != told {
                self.pipe
                    .claim_wait(unreachable.then_some("server_unreachable"))
                    .await?;
                told = unreachable;
            }
            match settled {
                Err(_) if unreachable => {}
                Err(error) if error.status == Some(404) => {
                    self.pipe
                        .event(
                            "The job no longer waits for this computer. Another computer has it, or it was removed.",
                            true,
                        )
                        .await?;
                    return Err(error);
                }
                settled => return settled,
            }
        }
    }
    /// Whether the job may still resume. Only an answer decides that after a sleep.
    async fn still_authorized(
        &mut self,
        profile: Option<&str>,
        campaign: Uuid,
        job: Uuid,
        continuing: bool,
    ) -> Result<()> {
        loop {
            match self.authorize_auto_resume(profile, campaign, job).await {
                Err(error) if self.asleep_or_away(&error, continuing) => {
                    self.continue_after_sleep(campaign).await?;
                    // A run of all let the job of a profile go that is off.
                    if self.held_job()?.is_none() {
                        return self.cancel.check();
                    }
                }
                authorized => return authorized,
            }
        }
    }
    /// Waits for the server, for a place or for the end of a lease. The computer may sleep
    /// meanwhile.
    async fn wait(&self, seconds: f64) -> Result<()> {
        self.awake.wait(seconds, &self.cancel).await
    }
    fn check_claim(
        &self,
        job: &ClaimResponse,
        campaign: Uuid,
        context: ClaimContext,
    ) -> Result<()> {
        job.validate()?;
        let current = self.journal.state()?.campaign;
        if current.as_ref().is_some_and(|current| {
            current.campaign_id != campaign
                || current
                    .profile_username
                    .as_ref()
                    .is_some_and(|profile| profile != &job.profile.username)
        }) {
            return Err(Error::new(Kind::Protocol));
        }
        if job.campaign_id != campaign
            || job.scope.as_ref().is_some_and(|scope| scope.version != 1)
            || (context == ClaimContext::Execution && job.scope.is_none())
            || !(job.browser.as_str() == BROWSER
                || (context == ClaimContext::HistoricalReceipt && job.browser.as_str() == "webkit"))
            || job.configuration.document["browser"]["provider"] != job.browser.as_str()
            || job.execution_contract.as_str() != "client_analysis_v1"
            || job.configuration.version != 2
            || job.configuration.sha256
                != muselens_core::canonical::sha256(&job.configuration.document)?
        {
            return Err(Error::new(Kind::Protocol));
        }
        let policy: muselens_core::media::AnalysisPolicy =
            serde_json::from_value(job.configuration.document["processing"].clone())
                .map_err(crate::error::protocol)?;
        if context == ClaimContext::Execution {
            policy.validate_supported()?;
            if policy.model_manifest_sha256 != self.runtime.readiness.model_manifest {
                return Err(Error::new(Kind::Protocol));
            }
            if let Some(upgrade) = self
                .journal
                .state()?
                .campaign
                .and_then(|campaign| campaign.processing_upgrade)
                && upgrade.job_id == job.job_id
                && (upgrade.configuration_sha256 != job.configuration.sha256
                    || upgrade.configuration_revision_id != job.configuration.revision_id
                    || upgrade.policy != policy)
            {
                return Err(Error::new(Kind::Protocol));
            }
        } else {
            policy.validate()?;
            if self.journal.state()?.campaign.is_none_or(|campaign| {
                campaign.processing_model_manifest != policy.model_manifest_sha256
            }) {
                return Err(Error::new(Kind::Protocol));
            }
        }
        Ok(())
    }
    fn checkpoint_claim(
        &self,
        campaign: Uuid,
        value: Option<Value>,
        context: ClaimContext,
    ) -> Result<Option<ClaimResponse>> {
        match value {
            None => {
                self.journal.exhausted(campaign)?;
                Ok(None)
            }
            Some(value) => {
                let job = ClaimResponse::decode(value)?;
                self.check_claim(&job, campaign, context)?;
                self.journal.checkpoint(
                    campaign,
                    job.job_id,
                    job.run_id,
                    job.lease_expires_at.utc(),
                )?;
                Ok(Some(job))
            }
        }
    }
    async fn reconcile(&self, campaign: Uuid) -> Result<()> {
        for record in self.journal.state()?.records {
            self.cancel.check()?;
            let receipt = self.api.reconcile(&record).await?;
            if receipt.request_id != record.request_id
                || receipt.operation != record.operation
                || receipt.request_sha256 != record.request_sha256
            {
                return Err(Error::new(Kind::Protocol));
            }
            if record.operation == "job.processing_upgrade" {
                let Some(ReceiptBinding::ProcessingUpgrade(expected)) =
                    record.response_binding.as_ref()
                else {
                    return Err(Error::new(Kind::Protocol));
                };
                if receipt.found {
                    if receipt.response_status != Some(200) {
                        return Err(Error::new(Kind::Protocol));
                    }
                    self.journal.commit_processing_upgrade(
                        expected,
                        receipt
                            .response_body
                            .ok_or_else(|| Error::new(Kind::Protocol))?,
                    )?;
                } else {
                    self.send_processing_upgrade(expected).await?;
                }
                continue;
            }
            if receipt.found {
                if record.operation == "job.claim" && receipt.response_status == Some(204) {
                    if record.run_identity != campaign || receipt.response_body.is_some() {
                        return Err(Error::new(Kind::Protocol));
                    }
                    let checkpoint = self
                        .journal
                        .state()?
                        .campaign
                        .filter(|current| current.campaign_id == campaign)
                        .and_then(|current| current.job);
                    if let Some(job) = checkpoint {
                        // A lost no-work acknowledgement cannot finish an existing
                        // checkpoint. Settle only its receipt after an exact terminal
                        // status check, and let ordinary recovery classify the job.
                        let status = self.status(job.job_id, campaign).await?;
                        if !status.terminal
                            || !matches!(
                                status.state.as_str(),
                                "succeeded" | "failed" | "cancelled"
                            )
                            || status.processing.pending != 0
                        {
                            return Err(Error::new(Kind::RecoveryStatus));
                        }
                    } else {
                        self.checkpoint_claim(campaign, None, ClaimContext::HistoricalReceipt)?;
                    }
                } else {
                    if receipt.response_status != Some(200) {
                        return Err(Error::new(Kind::Protocol));
                    }
                    let body = receipt
                        .response_body
                        .ok_or_else(|| Error::new(Kind::Protocol))?;
                    if record.operation == "job.claim" {
                        // This response is immutable evidence of a previous run,
                        // never authority to execute its browser in this process.
                        self.checkpoint_claim(
                            campaign,
                            Some(body),
                            ClaimContext::HistoricalReceipt,
                        )?;
                    } else {
                        validate_receipt(&record, body)?;
                    }
                }
            }
            if !matches!(record.operation.as_str(), "agent.heartbeat" | "job.claim") {
                let checkpoint = self
                    .journal
                    .state()?
                    .campaign
                    .and_then(|c| c.job)
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
                self.status(checkpoint.job_id, campaign).await?;
            }
            self.journal.complete(record.request_id)?;
        }
        Ok(())
    }
    async fn send_processing_upgrade(&self, expected: &ProcessingUpgradeExpectation) -> Result<()> {
        let body = expected.body()?;
        let receipt = expected.receipt()?;
        self.api
            .mutation(
                &Mutation {
                    journal: &self.journal,
                    run: expected.request.previous_run_id,
                    operation: "job.processing_upgrade",
                    receipt: &receipt,
                    attempts: 3,
                    backoff: 1.0,
                    max_backoff: 5.0,
                    guard: None,
                    response_binding: Some(ReceiptBinding::ProcessingUpgrade(expected.clone())),
                }
                .fenced(&self.cancel),
                &format!("/api/v1/jobs/{}/processing-upgrade", expected.job_id),
                &body,
                false,
                |value| {
                    self.journal.commit_processing_upgrade(
                        expected,
                        value.ok_or_else(|| Error::new(Kind::Protocol))?,
                    )
                },
            )
            .await
    }
    async fn upgrade_processing(&self, campaign_id: Uuid) -> Result<()> {
        let state = self.journal.state()?;
        let campaign = state.campaign.ok_or_else(|| Error::new(Kind::Protocol))?;
        if campaign.campaign_id != campaign_id || campaign.exhausted || !state.records.is_empty() {
            return Err(Error::new(Kind::Protocol));
        }
        if campaign.processing_model_manifest == self.runtime.readiness.model_manifest {
            return Ok(());
        }
        let job = campaign
            .job
            .ok_or_else(|| Error::new(Kind::RecoveryStatus))?;
        let status = self.status(job.job_id, campaign_id).await?;
        if status.state.as_str() != "queued"
            || status.terminal
            || status.processing.pending != 0
            || job.resolution_intent.is_some()
        {
            return Err(Error::new(Kind::RecoveryStatus));
        }
        let expected = ProcessingUpgradeExpectation {
            job_id: job.job_id,
            request: ProcessingUpgradeRequest {
                campaign_id,
                previous_run_id: job.run_id,
                previous_model_manifest_sha256: campaign.processing_model_manifest,
                model_manifest_sha256: self.runtime.readiness.model_manifest.clone(),
                capabilities: self.runtime.capabilities(),
            },
        };
        self.pipe.event("Upgrading the idle campaign to the required person-only detector; accepted work and recovery stay preserved.", false).await?;
        self.send_processing_upgrade(&expected).await?;
        self.pipe.event("Person-only processing upgrade confirmed. Continuing the same campaign; accepted photos remain preserved.", false).await
    }
    async fn recover(&self, campaign: Uuid) -> Result<()> {
        let Some(campaign_state) = self.journal.state()?.campaign else {
            return Ok(());
        };
        let Some(job) = campaign_state.job else {
            return Ok(());
        };
        let mut status = self.status(job.job_id, campaign).await?;
        if status.state.as_str() == "processing" {
            status = self.terminal(job.job_id, campaign, 2.0).await?;
        }
        if status.terminal {
            if status.state.as_str() == "succeeded"
                || (status.state.as_str() == "failed"
                    && job.resolution_intent.as_deref() == Some("park_profile"))
                || recovery::skipped(campaign_state.profile_username.as_deref(), &job, &status)
            {
                self.journal.clear_job(campaign, job.job_id)?;
                return Ok(());
            }
            return Err(Error::new(if status.state.as_str() == "cancelled" {
                Kind::CancelledRecovery
            } else {
                Kind::FailedRecovery
            }));
        }
        if job.resolution_intent.is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        if status.state.as_str() == "paused" {
            // What a claim would answer, so the app shows why nothing continues.
            return Err(Error::http(409, "claim_paused".to_owned()).at_operation("job.claim"));
        }
        if matches!(status.state.as_str(), "leased" | "running") {
            let expiry = chrono::DateTime::parse_from_rfc3339(&job.lease_expires_at)
                .map_err(crate::error::protocol)?
                .with_timezone(&Utc);
            let seconds = (expiry - wake::now()).num_milliseconds().max(0) as f64 / 1000.0;
            // The server supports leases up to fifteen minutes. This local
            // deadline only bounds waiting; the next claim still requires the
            // server's authoritative owner/fence check.
            self.wait(seconds.min(900.0)).await?;
        }
        Ok(())
    }
    fn held_job(&self) -> Result<Option<Uuid>> {
        let campaign = self.journal.state()?.campaign;
        Ok(campaign.and_then(|c| c.job).map(|job| job.job_id))
    }
    async fn auto_resume_status(
        &self,
        profile: Option<&str>,
        campaign_id: Uuid,
        job_id: Uuid,
    ) -> Result<recovery::CooldownReadiness> {
        let state = self.journal.state()?;
        let expected = (
            profile,
            RetryIdentity {
                campaign_id,
                job_id,
            },
        );
        if recovery::cooldown_target(&state, &self.runtime.readiness.model_manifest)
            != Some(expected)
        {
            return Err(Error::new(Kind::RecoveryStatus));
        }
        let job = state
            .campaign
            .and_then(|campaign| campaign.job)
            .ok_or_else(|| Error::new(Kind::RecoveryStatus))?;
        let status = self.status(job_id, campaign_id).await?;
        Ok(recovery::cooldown_status(profile, &job, &status))
    }
    async fn authorize_auto_resume(
        &self,
        profile: Option<&str>,
        campaign_id: Uuid,
        job_id: Uuid,
    ) -> Result<()> {
        if self
            .auto_resume_status(profile, campaign_id, job_id)
            .await?
            != recovery::CooldownReadiness::Ready
        {
            return Err(Error::new(Kind::RecoveryStatus));
        }
        self.cancel.check()
    }
    /// This signal is safe only before any claim or durable mutation was attempted.
    async fn authorize_first_auto_resume(
        &self,
        profile: Option<&str>,
        campaign_id: Uuid,
        job_id: Uuid,
    ) -> Result<()> {
        self.cancel.check()?;
        let status = self.auto_resume_status(profile, campaign_id, job_id).await;
        self.cancel.check()?;
        match status {
            Ok(recovery::CooldownReadiness::Ready) => Ok(()),
            Ok(recovery::CooldownReadiness::PendingProcessing) => {
                Err(Error::new(Kind::PreclaimWait))
            }
            Err(error) if recovery::transient_status_read(&error) => {
                Err(Error::new(Kind::PreclaimWait))
            }
            Ok(_) => Err(Error::new(Kind::RecoveryStatus)),
            Err(error) => Err(error),
        }
    }
    async fn campaign(
        &mut self,
        profile: Option<String>,
        id: Option<Uuid>,
        staging: &Path,
        mut expected_job: Option<Uuid>,
        allow_queued_profile: bool,
    ) -> Result<()> {
        let prior = self.journal.state()?.campaign;
        let select_queued = allow_queued_profile
            && profile.is_some()
            && expected_job.is_none()
            && prior.as_ref().is_none_or(|campaign| campaign.job.is_none());
        let (campaign, selector) = if let Some(c) = prior {
            if id.is_some_and(|id| id != c.campaign_id)
                || profile
                    .as_ref()
                    .is_some_and(|p| Some(p) != c.profile_username.as_ref())
            {
                return Err(Error::new(Kind::Protocol));
            }
            (c.campaign_id, c.profile_username)
        } else {
            (id.unwrap_or_else(Uuid::new_v4), profile)
        };
        let upgrading = self.journal.state()?.campaign.is_some_and(|current| {
            current.processing_model_manifest != self.runtime.readiness.model_manifest
        });
        if upgrading {
            self.reconcile(campaign).await?;
            self.recover(campaign).await?;
            self.upgrade_processing(campaign).await?;
        }
        self.journal.begin(
            campaign,
            selector.clone(),
            &self.runtime.readiness.model_manifest,
        )?;
        if !upgrading && expected_job.is_none() {
            let settled = match self.reconcile(campaign).await {
                Ok(()) => self.recover(campaign).await,
                Err(error) => Err(error),
            };
            match settled {
                Err(error) if self.slept_through(&error) => {
                    self.continue_after_sleep(campaign).await?;
                }
                settled => settled?,
            }
        }
        if self.journal.state()?.campaign.is_some_and(|c| c.exhausted) {
            self.journal.finish(campaign)?;
            self.add("campaigns", 1);
            return Ok(());
        }
        let heartbeat = self.runtime.heartbeat();
        let policy = Mutation {
            journal: &self.journal,
            run: campaign,
            operation: "agent.heartbeat",
            receipt: &heartbeat,
            attempts: 2,
            backoff: 0.25,
            max_backoff: 1.0,
            guard: None,
            response_binding: None,
        }
        .fenced(&self.cancel);
        let heartbeat: Result<AgentHeartbeatResponse> = self
            .api
            .mutation(
                &policy,
                &format!(
                    "/api/v1/agents/{}/heartbeat",
                    self.api
                        .agent_id
                        .ok_or_else(|| Error::new(Kind::Authentication))?
                ),
                &heartbeat,
                false,
                crate::api::typed,
            )
            .await;
        match heartbeat {
            Err(error) if self.slept_through(&error) => {
                self.continue_after_sleep(campaign).await?;
            }
            heartbeat => {
                heartbeat?;
            }
        }
        let downloader = media::Downloader::new()?.with_trace(self.pipe.clone());
        let mut busy = 0.0;
        // After a sleep the same job waits for a place for as long as it takes.
        let mut continuing = false;
        // While the server replaces itself, everybody waits for as long as it takes.
        let mut updating = false;
        let mut shown_readiness = None;
        loop {
            self.cancel.check()?;
            let held = self.held_job()?;
            // A run of all let the job of a profile go that is off.
            expected_job = expected_job.filter(|_| held.is_some());
            // Without a job there would be nothing to come back to. The next one is claimed
            // then, and handed back before its first page.
            if self.pipe.app_waits() && held.is_some() {
                self.pace.leave_for_update().await?;
                return Err(Error::new(Kind::AppUpdate));
            }
            let mut trace_context = json!({"campaign_id":campaign});
            if let Some(profile) = selector.as_deref() {
                trace_context["profile"] = json!(profile);
            }
            self.pipe.trace_context(trace_context);
            let mut capabilities = self.runtime.capabilities();
            capabilities["claim_readiness_contracts"] = json!([1]);
            if let Some(held) = held {
                // The server then gives no other job before this one is let go.
                capabilities["held_job"] = json!(held);
            }
            if select_queued {
                capabilities["queued_profile_selection_contracts"] = json!([1]);
            }
            let body = json!({"capabilities":capabilities,"browser_preference":BROWSER,"campaign_id":campaign,"profile_username":selector,"human_analysis_enabled":true});
            let policy = Mutation {
                journal: &self.journal,
                run: campaign,
                operation: "job.claim",
                receipt: &body,
                attempts: 2,
                backoff: 0.25,
                max_backoff: 1.0,
                guard: None,
                response_binding: None,
            }
            .fenced(&self.cancel);
            let claimed = self
                .api
                .mutation(&policy, "/api/v1/jobs/claim", &body, true, |v| {
                    if expected_job.is_some() && v.is_none() {
                        // An exact 204 settles the claim, without authority to
                        // clear the checkpoint or declare the campaign complete.
                        Ok(None)
                    } else {
                        self.checkpoint_claim(campaign, v, ClaimContext::Execution)
                    }
                })
                .await;
            let job = match claimed {
                Ok(Some(job)) => job,
                Ok(None) if expected_job.is_some() => return Err(Error::new(Kind::RecoveryStatus)),
                Ok(None) => {
                    self.journal.finish(campaign)?;
                    break;
                }
                Err(error) if self.asleep_or_away(&error, continuing || updating) => {
                    if shown_readiness.take().is_some() {
                        self.pipe.claim_wait(None).await?;
                    }
                    self.continue_after_sleep(campaign).await?;
                    continuing |= !updating;
                    if let Some(expected_job) = expected_job
                        && self.held_job()?.is_some()
                    {
                        self.still_authorized(selector.as_deref(), campaign, expected_job, true)
                            .await?;
                    }
                    continue;
                }
                Err(error)
                    if error.kind == Kind::Busy
                        && (busy < 300.0
                            || continuing
                            || error.claim_readiness() == Some(SERVER_UPDATING)) =>
                {
                    updating = error.claim_readiness() == Some(SERVER_UPDATING);
                    if updating {
                        busy = 0.0;
                    }
                    if let Some(reason) = error.claim_readiness()
                        && shown_readiness != Some(reason)
                    {
                        self.pipe.claim_wait(Some(reason)).await?;
                        shown_readiness = Some(reason);
                        self.pipe.event(error.message(), false).await?;
                    }
                    let left: f64 = 300.0 - busy;
                    let delay = if left > 0.0 { left.min(5.0) } else { 30.0 };
                    busy += delay;
                    if busy % 15.0 == 0.0 {
                        self.pipe.event(error.message(), false).await?;
                    }
                    if expected_job.is_none() {
                        match self.recover(campaign).await {
                            Err(error) if self.asleep_or_away(&error, continuing || updating) => {
                                if shown_readiness.take().is_some() {
                                    self.pipe.claim_wait(None).await?;
                                }
                                self.continue_after_sleep(campaign).await?;
                                continuing |= !updating;
                            }
                            recovered => recovered?,
                        }
                    }
                    self.wait(delay).await?;
                    if let Some(expected_job) = expected_job {
                        let asked = wake::mark();
                        self.still_authorized(
                            selector.as_deref(),
                            campaign,
                            expected_job,
                            continuing || updating,
                        )
                        .await?;
                        continuing |= wake::since(asked);
                    }
                    continue;
                }
                Err(error)
                    if held.is_some()
                        && selector.is_none()
                        && error.claim_readiness() == Some("claim_profile_unavailable") =>
                {
                    // The profile was switched off or removed. Go on with the next one.
                    match self.recover(campaign).await {
                        Err(error) if self.asleep_or_away(&error, continuing || updating) => {
                            self.continue_after_sleep(campaign).await?;
                        }
                        recovered => recovered?,
                    }
                    if self.held_job()?.is_some() {
                        return Err(error);
                    }
                    self.pipe
                        .news(News::ProfilePassed,None,"This profile was switched off or removed, so this run goes on with the next one. Accepted photos stay.", false)
                        .await?;
                    continue;
                }
                Err(error) => {
                    if let Some(reason) = error.claim_readiness()
                        && shown_readiness != Some(reason)
                    {
                        self.pipe.claim_wait(Some(reason)).await?;
                    }
                    return Err(error);
                }
            };
            if shown_readiness.take().is_some() {
                self.pipe.claim_wait(None).await?;
            }
            busy = 0.0;
            updating = false;
            // The preserved journal refuses a different job while the exact
            // prior job is still checkpointed.
            expected_job = None;
            self.awake.work();
            match self.job(&job, staging, &downloader).await {
                Err(error) if error.kind == Kind::ServerUpdate => {
                    self.pipe.event(error.message(), false).await?;
                    // The next claim waits until the server is there again.
                    updating = true;
                    continuing = true;
                    self.wait(MakeWay::PAUSE).await?;
                    continue;
                }
                Err(error) if error.kind == Kind::AppUpdate => {
                    self.pace.leave_for_update().await?;
                    return Err(error);
                }
                Err(error) if self.slept_through(&error) => {
                    self.continue_after_sleep(campaign).await?;
                    continuing = self
                        .journal
                        .state()?
                        .campaign
                        .is_some_and(|c| c.job.is_some());
                    continue;
                }
                result => result?,
            }
            continuing = false;
            self.journal.clear_job(campaign, job.job_id)?;
        }
        self.add("campaigns", 1);
        Ok(())
    }
    fn add(&mut self, key: &str, count: u64) {
        *self.summary.entry(key.to_owned()).or_default() += count;
    }
    async fn job(
        &mut self,
        job: &ClaimResponse,
        staging: &Path,
        downloader: &media::Downloader,
    ) -> Result<()> {
        let s = Settings::from_job(job, self.pace.clone())?;
        self.pipe.trace_context(json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"run_id":job.run_id,"profile":job.profile.username}));
        self.pipe.trace(
            "lifecycle",
            "begin",
            "info",
            json!({}),
            json!({"outcome":"running"}),
            None,
        );
        self.pipe
            .begin_progress(&job.profile.username, Some(&job.profile.folder))
            .await?;
        let mut lease = match Lease::start(
            self.api.clone(),
            job.clone(),
            self.journal.clone(),
            self.cancel.clone(),
            s.download_retries,
            s.backoff,
            s.max_backoff,
        )
        .await
        {
            Ok(lease) => lease,
            Err(error) => {
                if job.lease_expires_at.utc() > wake::now()
                    && !matches!(error.kind, Kind::LeaseLost | Kind::Authentication)
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                return Err(error);
            }
        };

        let mut browser = match Browser::begin(
            self.pipe.clone(),
            s.clone(),
            lease.browser_cancellation(),
        )
        .await
        {
            Ok(browser) => browser,
            Err(error) => {
                let resolve = lease.can_resolve().await;
                let stopped = lease.stop().await;
                if resolve
                    && stopped.is_ok()
                    && error.kind != Kind::LeaseLost
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                return Err(error);
            }
        };
        let outcome = async {
            self.browser_work(job, staging, &s, &lease, &mut browser, downloader)
                .await
        }
        .await;
        // While the job is still held: the server has to know a 429 before anybody asks
        // for the next page.
        let outcome = match outcome {
            Err(error) if error.kind == Kind::RateLimited => {
                let source = error.rate_limit_source();
                let hold = self.pace.rate_limited(source, &self.cancel).await;
                Err(error.with_hold(hold))
            }
            outcome => outcome,
        };
        self.pipe.trace("lifecycle",if outcome.is_ok(){"end"}else{"fail"},if outcome.is_ok(){"info"}else{"warning"},json!({}),json!({"phase":"carousel_ingest","outcome":if outcome.is_ok(){"accepted"}else{"incomplete"},"kind":outcome.as_ref().err().map_or("unknown",|error|crate::trace::kind(error.kind))}),None);
        let close = browser.close().await;
        let resolve = lease.can_resolve().await;
        let stopped = lease.stop().await;
        match outcome {
            Ok(posts) => {
                stopped?;
                let terminal = self.terminal(job.job_id, job.campaign_id, s.poll).await?;
                accept_terminal_state(terminal.state.as_str())?;
                if terminal.browser_sealed
                    && terminal.processing.pending == 0
                    && terminal.processing.failed == 0
                {
                    self.pipe.news(News::AllSaved,None,"Job saved: terminal server processing and archive publication confirmed.",false).await?;
                    self.pipe.trace("lifecycle","end","info",json!({}),json!({"phase":"settled","outcome":"succeeded","pending":0,"failed":0,"complete":true}),None);
                }
                self.pipe
                    .progress(Update::Finished { successful: true })
                    .await?;
                self.add("jobs", 1);
                self.add("posts", posts.len() as u64);
                for post in posts {
                    self.add("photos_uploaded", post.uploaded);
                    self.add("slides_reused", post.reused);
                    self.add("videos_declared", post.videos);
                    self.add("posts_deferred", u64::from(post.deferred || post.limited));
                    self.add("posts_outside_date_window", u64::from(post.outside));
                }
                Ok(())
            }
            Err(error) => {
                let error = if self.slept_through(&error) {
                    error
                } else {
                    self.or_network_away(error).await
                };
                // The app goes on by itself when the server is there again.
                let error = if error.kind == Kind::LeaseLost
                    && !self.slept_through(&error)
                    && lease.unanswered().await
                {
                    Error::new(Kind::Transport).at_operation("job.heartbeat")
                } else {
                    error
                };
                if matches!(error.kind, Kind::PostFailureCeiling | Kind::IncompleteWork) {
                    stopped?;
                    if !resolve {
                        return Err(Error::new(Kind::LeaseLost));
                    }
                    // Settlement remains necessary even if the close acknowledgement
                    // was ambiguous. Never replay that browser mutation.
                    self.resolve_failure_and_refresh(job, &s, &error).await?;
                    close?;
                    return Err(error);
                }
                if resolve
                    && stopped.is_ok()
                    && error.kind != Kind::LeaseLost
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                Err(error)
            }
        }
    }
    async fn browser_work(
        &self,
        job: &ClaimResponse,
        staging: &Path,
        s: &Settings,
        lease: &Lease,
        browser: &mut Browser,
        downloader: &media::Downloader,
    ) -> Result<Vec<PostOutcome>> {
        if self.pipe.app_waits() {
            return Err(Error::new(Kind::AppUpdate));
        }
        let policy: muselens_core::media::AnalysisPolicy =
            serde_json::from_value(job.configuration.document["processing"].clone())
                .map_err(crate::error::protocol)?;
        policy.validate_supported()?;
        let filter = policy
            .person_filter
            .as_ref()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let provider = if filter.device == "cpu" {
            "onnx_cpu"
        } else {
            &self.runtime.readiness.provider
        };
        self.pipe.processing(provider, Some(filter)).await?;
        self.pipe.event(if filter.uncertain_threshold.is_some() {
            "Required YOLO11n person analysis uses the pinned job policy; photos of a person and uncertain photos are retained."
        } else {
            "Required YOLO11n person analysis uses the pinned job policy; only person detections are retained."
        }, false).await?;
        let mut discovered = if job.resume_discovery.is_some() {
            discovery::checkpoint(&self.api, job, lease, &self.pipe).await?
        } else {
            discovery::discover(browser, &self.api, job, &self.journal, lease).await?
        };
        self.refresh_progress(job).await?;
        // Read from the first acquired photo's live document. Browser
        // replacement retains the same configured host/session UA.
        let user_agent = OnceCell::new();
        let work = Work {
            api: &self.api,
            job,
            journal: &self.journal,
            lease,
            pipe: &self.pipe,
            settings: s,
            downloader,
            staging,
            user_agent: &user_agent,
            checkpoint_profile: Cell::new(if job.resume_discovery.is_some() {
                CheckpointProfile::Pending
            } else {
                CheckpointProfile::Ready
            }),
        };
        let mut posts = BTreeMap::new();
        let mut checked_unresolved = BTreeSet::new();
        let mut consecutive = 0;
        self.process_discovered(
            browser,
            &work,
            &mut discovered,
            &mut posts,
            &mut checked_unresolved,
            &mut consecutive,
        )
        .await?;
        let checkpoint_mode = job
            .resume_discovery
            .as_ref()
            .map(|checkpoint| checkpoint.state);
        if checkpoint_mode == Some(ResumeDiscoveryMode::Refresh) {
            self.pipe.trace_context(json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"run_id":job.run_id,"profile":job.profile.username}));
            discovered = discovery::discover(browser, &self.api, job, &self.journal, lease).await?;
            work.checkpoint_profile.set(CheckpointProfile::Ready);
            self.refresh_progress(job).await?;
            self.process_discovered(
                browser,
                &work,
                &mut discovered,
                &mut posts,
                &mut checked_unresolved,
                &mut consecutive,
            )
            .await?;
        }
        let posts = posts.into_values().collect::<Vec<_>>();
        if posts.iter().any(|post| post.deferred) {
            return Err(Error::new(Kind::IncompleteWork));
        }
        discovery::close(
            &mut discovered,
            &self.api,
            job,
            &self.journal,
            s,
            lease,
            &self.pipe,
        )
        .await?;
        if checkpoint_mode == Some(ResumeDiscoveryMode::Finalize) {
            discovery::recheck_finalized_checkpoint(&discovered, &self.api, job, lease, &self.pipe)
                .await?;
        }
        self.pipe
            .progress(Update::Scope {
                total: discovered.scope_total,
                history: discovered.history_terminal,
                coverage_closed: discovered.coverage_closed,
                unresolved_count: discovered.unresolved_count,
                ownership_skipped: &discovered.ownership_skipped,
                acquisition_skipped: &discovered.acquisition_skipped,
            })
            .await?;
        self.complete_browser_work(job, s, lease, &discovered, &posts)
            .await?;
        Ok(posts)
    }
    async fn process_discovered(
        &self,
        browser: &mut Browser,
        work: &Work<'_>,
        discovered: &mut discovery::Discovery,
        posts: &mut BTreeMap<String, PostOutcome>,
        checked_unresolved: &mut BTreeSet<String>,
        consecutive: &mut u32,
    ) -> Result<()> {
        let remaining = discovered
            .shortcodes
            .iter()
            .filter(|shortcode| !posts.contains_key(*shortcode))
            .cloned()
            .collect::<Vec<_>>();
        let job = work.job;
        let s = work.settings;
        let lease = work.lease;
        let mut skipped = BTreeSet::new();
        let mut acquisition_skipped = BTreeSet::new();
        for (index, shortcode) in remaining.iter().enumerate() {
            // Between two posts nothing is half done.
            self.make_way.check(&self.api, &self.pipe).await?;
            lease
                .progress(json!({"phase":"posts","post":index+1,"total":remaining.len()}))
                .await?;
            let began = wake::mark();
            let result = match work.process(browser, shortcode).await {
                Ok(post) if post.ownership_skipped => awake_since(began).map(|()| post),
                result => result,
            };
            match result {
                Ok(post) if post.acquisition_skipped => {
                    acquisition_skipped.insert(shortcode.clone());
                    *consecutive = 0;
                }
                Ok(post) if post.ownership_skipped => {
                    self.record_ownership_skip(work, shortcode).await?;
                    skipped.insert(shortcode.clone());
                    *consecutive = 0;
                }
                Ok(post) => {
                    self.pipe
                        .progress(Update::Post {
                            shortcode,
                            deferred: post.deferred || post.limited,
                        })
                        .await?;
                    if !post.deferred {
                        *consecutive = 0;
                    }
                    let navigated = !post.without_navigation;
                    if navigated && !post.deferred && !post.limited {
                        self.pace.progressed().await;
                    }
                    posts.insert(shortcode.clone(), post);
                    if navigated {
                        browser.dwell(s.post_delay).await?;
                    }
                }
                Err(error) => {
                    // Profile initialization is a job-level readiness gate.
                    // Its failure grants no authority to start another post.
                    if work.checkpoint_profile.get() == CheckpointProfile::Failed {
                        return Err(error);
                    }
                    // The computer slept: the post is not to blame, and the job begins again.
                    if self.slept_through(&error) {
                        return Err(error);
                    }
                    let error = self.or_network_away(error).await;
                    let Some((stage, reason)) = workflow::recoverable(&error) else {
                        return Err(error);
                    };
                    let skip_pending = if matches!(work.job.post_skip_contract, Some(1 | 2))
                        && workflow::permanent_skip(&error).is_some()
                    {
                        if self
                            .record_acquisition_skip(work, shortcode, stage, reason)
                            .await?
                        {
                            acquisition_skipped.insert(shortcode.clone());
                            *consecutive = 0;
                            self.refresh_progress(job).await?;
                            browser.dwell(s.post_delay).await?;
                            continue;
                        }
                        true
                    } else {
                        false
                    };
                    self.pipe.trace("lifecycle","fail","warning",json!({"shortcode":shortcode}),json!({"phase":"deferred","outcome":"deferred","kind":crate::trace::kind(error.kind)}),None);
                    let mut body = lease_body(job);
                    body["stage"] = json!(stage);
                    body["reason"] = json!(reason);
                    let request = envelope(job.job_id, Some(shortcode), None, &body)?;
                    self.api
                        .mutation(
                            &mutation(&self.journal, job, s, "post.defer", &request).guarded(lease),
                            &format!("/api/v1/jobs/{}/posts/{shortcode}/defer", job.job_id),
                            &body,
                            false,
                            |value| {
                                let response: PostDeferResponse = crate::api::typed(value)?;
                                if response.shortcode != *shortcode
                                    || response.state != PostDeferResponseState::DeferredError
                                {
                                    return Err(Error::new(Kind::Protocol));
                                }
                                Ok(())
                            },
                        )
                        .await?;
                    self.pipe.news(News::PostLater,None,&format!("Post deferred safely after {stage}/{reason}; accepted work is preserved."),true).await?;
                    posts.insert(
                        shortcode.clone(),
                        PostOutcome {
                            deferred: true,
                            ..Default::default()
                        },
                    );
                    self.pipe
                        .progress(Update::Post {
                            shortcode,
                            deferred: true,
                        })
                        .await?;
                    *consecutive = if skip_pending
                        || (matches!(job.post_skip_contract, Some(1 | 2))
                            && error.is_settled_missing_profile_link())
                    {
                        0
                    } else {
                        *consecutive + 1
                    };
                    if *consecutive >= s.consecutive_failures {
                        return Err(Error::new(Kind::PostFailureCeiling));
                    }
                    if error.kind == Kind::EmptyDocument && index + 1 < remaining.len() {
                        browser.replace_and_load_profile().await?;
                    }
                }
            }
            self.refresh_progress(job).await?;
        }
        if job.post_skip_contract == Some(2) {
            for shortcode in &discovered.membership_skip_candidates {
                if !checked_unresolved.insert(shortcode.clone()) {
                    continue;
                }
                lease.check().await?;
                let began = wake::mark();
                match work.check_unresolved_membership(browser, shortcode).await {
                    Ok(Some(reason)) => {
                        awake_since(began)?;
                        if self
                            .record_acquisition_skip(work, shortcode, "membership", reason)
                            .await?
                        {
                            acquisition_skipped.insert(shortcode.clone());
                        }
                        browser.dwell(s.post_delay).await?;
                    }
                    Ok(None) => {
                        self.pipe.news(News::PostUnread,None,"A registered post could not be checked reliably. It remains unfinished; other registered posts will continue.",true).await?;
                        browser.dwell(s.post_delay).await?;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if job.ownership_skip_contract == Some(1) {
            for shortcode in &discovered.ownership_skip_candidates {
                if !checked_unresolved.insert(shortcode.clone()) {
                    continue;
                }
                lease.check().await?;
                let began = wake::mark();
                match work.check_unresolved_ownership(browser, shortcode).await {
                    Ok(true) => {
                        awake_since(began)?;
                        self.record_ownership_skip(work, shortcode).await?;
                        skipped.insert(shortcode.clone());
                    }
                    Ok(false) => {}
                    Err(error)
                        if workflow::recoverable(&error).is_some()
                            && !self.slept_through(&error) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        if !skipped.is_empty() || !acquisition_skipped.is_empty() {
            discovery::reread_after_skips(
                discovered,
                &skipped,
                &acquisition_skipped,
                &self.api,
                job,
                lease,
                &self.pipe,
            )
            .await?;
        }
        Ok(())
    }
    async fn record_acquisition_skip(
        &self,
        work: &Work<'_>,
        shortcode: &str,
        stage: &str,
        reason: &str,
    ) -> Result<bool> {
        if !matches!(work.job.post_skip_contract, Some(1 | 2))
            || (stage == "membership" && work.job.post_skip_contract != Some(2))
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = lease_body(work.job);
        body["stage"] = json!(stage);
        body["reason"] = json!(reason);
        body["attempts"] = json!(1);
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.skip",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::AcquisitionSkip(
            AcquisitionSkipExpectation {
                shortcode: shortcode.to_owned(),
            },
        ));
        let result = self
            .api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/skip", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await;
        match result {
            Ok(()) => {
                let skip = AcquisitionSkip {
                    shortcode: shortcode.to_owned(),
                    stage: stage.parse().map_err(|_| Error::new(Kind::Protocol))?,
                    reason: reason.parse().map_err(|_| Error::new(Kind::Protocol))?,
                };
                self.pipe
                    .progress(Update::AcquisitionSkipped {
                        skip: &skip,
                        unresolved: stage == "membership",
                    })
                    .await?;
                self.pipe.news(News::PostSkipped,None,&format!("Skipped post {shortcode}: {}. The server decides when it is tried again; saved photos stay preserved.", workflow::skip_message(reason)), false).await?;
                Ok(true)
            }
            Err(error)
                if error.status == Some(409)
                    && error.code.as_deref() == Some("acquisition_skip_pending") =>
            {
                self.pipe.event("A post still has accepted work awaiting server settlement. It remains retryable while the run continues with other posts.",true).await?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    async fn record_ownership_skip(&self, work: &Work<'_>, shortcode: &str) -> Result<()> {
        if work.job.ownership_skip_contract != Some(1) {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = lease_body(work.job);
        body["stage"] = json!("ownership");
        body["reason"] = json!("ownership_unverified");
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.defer",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
            shortcode: shortcode.to_owned(),
        }));
        self.api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/defer", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await?;
        self.pipe
            .news(
                News::PostOfOthers,
                None,
                "Skipped one post because ownership could not be verified.",
                false,
            )
            .await
    }
    async fn complete_browser_work(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        lease: &Lease,
        discovered: &discovery::Discovery,
        posts: &[PostOutcome],
    ) -> Result<()> {
        lease.check().await?;
        // Pinned limit exclusions are intentional; acquisition errors remain unfinished work.
        if !discovered.coverage_closed
            || discovered.unresolved_count != 0
            || posts.iter().any(|post| post.deferred)
        {
            return Err(Error::new(Kind::IncompleteWork));
        }
        let mut body = lease_body(job);
        body["summary"] = json!({"discovered":discovered.scope_total,"history_terminal":discovered.history_terminal,"processed":posts.len()});
        if job.ownership_skip_contract == Some(1) {
            body["summary"]["ownership_skipped"] = json!(discovered.ownership_skipped.len());
        }
        if matches!(job.post_skip_contract, Some(1 | 2)) {
            body["summary"]["acquisition_skipped"] = json!(discovered.acquisition_skipped.len());
        }
        let request = envelope(job.job_id, None, None, &body)?;
        let status: JobStatusResponse = self
            .api
            .mutation(
                &mutation(&self.journal, job, s, "job.browser_seal", &request).guarded(lease),
                &format!("/api/v1/jobs/{}/complete", job.job_id),
                &body,
                false,
                |value| accept_status(value, &["processing"]),
            )
            .await?;
        if status.status != "processing" {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    async fn resolve_failure_and_refresh(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        error: &Error,
    ) -> Result<()> {
        let settlement = self.resolve_failure(job, s, error).await;
        // Whole-post refreshes are bypassed by a fatal carousel error. This one
        // identity-bound read updates only presentation; it cannot replace the
        // settlement outcome or discard the last authenticated counts on failure.
        let _ = self.refresh_progress(job).await;
        settlement
    }
    async fn resolve_failure(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        error: &Error,
    ) -> Result<()> {
        let mut body = lease_body(job);
        let slept = self.slept_through(error);
        let (operation, route) = if slept
            || matches!(
                error.kind,
                Kind::Stopped
                    | Kind::Cancelled
                    | Kind::PostFailureCeiling
                    | Kind::IncompleteWork
                    | Kind::PaceWait
                    | Kind::RateLimited
                    | Kind::ServerUpdate
                    | Kind::AppUpdate
                    | Kind::NetworkAway
            )
            || error.is_grid_route_refusal()
        {
            body["reason"] = json!(match error.kind {
                _ if slept => "computer_slept",
                Kind::Stopped => "operator_requested",
                _ if error.is_person_check_unavailable() => "person_check_unavailable",
                Kind::PostFailureCeiling => "consecutive_recoverable_post_failures",
                Kind::IncompleteWork => "deferred_acquisition_errors",
                Kind::ServerUpdate => "server_update",
                Kind::AppUpdate => "app_update",
                Kind::NetworkAway => "network_away",
                // The work itself did not fail, so it uses up no attempt of the job.
                Kind::PaceWait | Kind::RateLimited => error
                    .hold()
                    .map_or("instagram_rate_limit", |hold| hold.release_reason()),
                _ if error.is_grid_route_refusal() => "profile_grid_route_refused",
                _ => "cancel_requested",
            });
            ("job.release", "release")
        } else {
            body["error_type"] = json!(format!("{:?}", error.kind));
            body["error_message"] = json!(error.diagnostic());
            body["retryable"] = json!(!matches!(
                error.kind,
                Kind::Protocol | Kind::Validation | Kind::Conflict
            ));
            ("job.fail", "fail")
        };
        let request = envelope(job.job_id, None, None, &body)?;
        let acknowledgement: JobStatusResponse = self
            .api
            .mutation(
                &mutation(&self.journal, job, s, operation, &request),
                &format!("/api/v1/jobs/{}/{route}", job.job_id),
                &body,
                false,
                |value| {
                    accept_status(
                        value,
                        if operation == "job.release" {
                            &["queued", "cancelled"]
                        } else if body["retryable"] == true {
                            &["queued", "failed", "cancelled"]
                        } else {
                            &["failed", "cancelled"]
                        },
                    )
                },
            )
            .await?;
        if acknowledgement.status == "cancelled" {
            return Err(Error::new(Kind::Cancelled));
        }
        Ok(())
    }
}
pub async fn run(
    path: &Path,
    pipe: Arc<NativePipe>,
    profile: Option<String>,
    name: Option<&str>,
    id: Option<Uuid>,
    expected_job: Option<Uuid>,
    cancel: Cancellation,
) -> Result<BTreeMap<String, u64>> {
    execute(
        path,
        pipe,
        Invocation::Resume {
            profile,
            id,
            expected_job,
        },
        name,
        cancel,
    )
    .await
}

pub async fn retry(
    path: &Path,
    pipe: Arc<NativePipe>,
    expected: RetryIdentity,
    name: Option<&str>,
    cancel: Cancellation,
) -> Result<BTreeMap<String, u64>> {
    execute(path, pipe, Invocation::Retry(expected), name, cancel).await
}

enum Invocation {
    Resume {
        profile: Option<String>,
        id: Option<Uuid>,
        expected_job: Option<Uuid>,
    },
    Retry(RetryIdentity),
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
    let staging = state.join("staging");
    let journal = Arc::new(Journal::open(state.join("protocol-outbox.json"))?);
    let api = ApiClient::enrolled(&bootstrap)?.with_trace(pipe.clone());
    let pace = Arc::new(Pace::open(&api, pipe.clone(), pace_file(&bootstrap)?)?);
    let mut runner = Runner {
        api,
        pace,
        awake: Awake::working(),
        restarted: None,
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
            "posts_outside_date_window",
        ]
        .into_iter()
        .map(|key| (key.to_owned(), 0))
        .collect(),
    };
    let allow_queued_profile = matches!(&invocation, Invocation::Resume { .. });
    let (profile, id, expected_job) = match invocation {
        Invocation::Resume {
            profile,
            id,
            expected_job,
        } => (profile, id, expected_job),
        Invocation::Retry(expected) => {
            runner.cancel.check()?;
            let saved = runner.journal.state()?;
            let profile = recovery::retry_target(&saved, expected)?.to_owned();
            let status = runner.status(expected.job_id, expected.campaign_id).await?;
            recovery::authorize_retry(&saved, &status, expected)?;
            runner.cancel.check()?;
            let campaign = runner
                .journal
                .prepare_retry(expected, &runner.runtime.readiness.model_manifest)?;
            runner.pipe.event("Failed recovery was archived privately. Starting a fresh campaign for the same profile using current policy; accepted server history is preserved.", false).await?;
            (Some(profile), Some(campaign), None)
        }
    };
    if let Some(expected_job) = expected_job {
        runner
            .authorize_first_auto_resume(
                profile.as_deref(),
                id.ok_or_else(|| Error::new(Kind::RecoveryStatus))?,
                expected_job,
            )
            .await?;
    }
    let has_job = runner
        .journal
        .state()?
        .campaign
        .is_some_and(|campaign| campaign.job.is_some());
    runner
        .pace
        .start(expected_job.is_some(), has_job, &runner.cancel)
        .await?;
    let bridge = expected_job.is_none()
        && profile.is_none()
        && runner
            .journal
            .state()?
            .campaign
            .as_ref()
            .is_some_and(|campaign| campaign.profile_username.is_some());
    media::reclaim(&staging)?;
    if let Err(error) = runner
        .campaign(profile, id, &staging, expected_job, allow_queued_profile)
        .await
    {
        let phase = if matches!(error.kind, Kind::Cancelled | Kind::Stopped) {
            Phase::Stopped
        } else {
            Phase::NeedsAttention
        };
        let _ = runner.pipe.progress(Update::Phase(phase)).await;
        return Err(error);
    }
    if bridge && let Err(error) = runner.campaign(None, None, &staging, None, false).await {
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
/// Nothing is given up for good because of a page that was open during a sleep.
fn awake_since(began: wake::Mark) -> Result<()> {
    if wake::since(began) {
        return Err(Error::new(Kind::PipeTimeout));
    }
    Ok(())
}
fn accept_terminal_state(state: &str) -> Result<()> {
    if state == "cancelled" {
        return Err(Error::new(Kind::Cancelled));
    }
    if state != "succeeded" {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(())
}

fn accept_status(value: Option<Value>, allowed: &[&str]) -> Result<JobStatusResponse> {
    let result: JobStatusResponse = crate::api::typed(value)?;
    if !allowed.contains(&result.status.as_str()) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(result)
}
fn validate_receipt(record: &crate::journal::Record, body: Value) -> Result<()> {
    use muselens_core::contracts::{
        agents::AgentHeartbeatResponse,
        discovery::{DiscoveryResponse, PostInspectionResponse, PostResumeResponse},
        jobs::{EventBatchResponse, JobHeartbeatResponse, JobStatusResponse},
        media::{UploadContentResponse, UploadInitResponse},
    };
    match record.operation.as_str() {
        "agent.heartbeat" => {
            AgentHeartbeatResponse::decode(body)?;
        }
        "job.heartbeat" => {
            JobHeartbeatResponse::decode(body)?;
        }
        "job.discoveries" => {
            DiscoveryResponse::decode(body)?;
        }
        "post.inspect" => {
            PostInspectionResponse::decode(body)?;
        }
        "post.resume" => {
            PostResumeResponse::decode(body)?;
        }
        "post.seal" => {
            record
                .response_binding
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .validate_response(&body)?;
        }
        "post.defer" => {
            if let Some(binding) = &record.response_binding {
                binding.validate_response(&body)?;
            } else if PostDeferResponse::decode(body)?.state
                != PostDeferResponseState::DeferredError
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        "post.skip" => {
            record
                .response_binding
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .validate_response(&body)?;
        }
        "upload.initialize" => {
            UploadInitResponse::decode(body)?;
        }
        "upload.content" => {
            UploadContentResponse::decode(body)?;
        }
        "job.browser_seal" | "job.fail" | "job.release" => {
            JobStatusResponse::decode(body)?;
        }
        "job.events" => {
            EventBatchResponse::decode(body)?;
        }
        "asset.preflight" | "asset.analysis" => {
            let r: muselens_core::media::AssetReceiptSnapshot =
                serde_json::from_value(body).map_err(crate::error::protocol)?;
            r.validate()?;
        }
        _ => return Err(Error::new(Kind::Protocol)),
    }
    Ok(())
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct PendingEnrollment {
    version: u8,
    idempotency_key: Uuid,
    agent_name: String,
    os_name: String,
    browser: String,
    app_version: String,
    protocol_version: u8,
    architecture: String,
    os_version: String,
    processing_model_manifest: String,
    /// The server compares the whole request, so a later app must repeat it.
    /// Files of earlier apps do not have this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capabilities: Option<serde_json::Map<String, Value>>,
}
impl PendingEnrollment {
    fn request(&self, runtime: &Runtime, code: Option<&str>, name: Option<&str>) -> Result<Value> {
        if self.version != 2
            || self.os_name != Current::NAME
            || (self.browser != BROWSER
                && !Current::BROWSERS_BEFORE.contains(&self.browser.as_str()))
            || self.protocol_version != 1
            || self.processing_model_manifest != runtime.readiness.model_manifest
            || name.is_some_and(|name| name != self.agent_name)
        {
            return Err(Error::new(Kind::Bootstrap));
        }
        let code = code
            .filter(|code| {
                (32..=256).contains(&code.len())
                    && code.bytes().all(|byte| (33..=126).contains(&byte))
            })
            .ok_or_else(|| Error::new(Kind::Bootstrap))?;
        let mut capabilities = match &self.capabilities {
            Some(sent) => json!(sent),
            None => {
                let mut sent = runtime.capabilities();
                if let Some(sent) = sent.as_object_mut() {
                    for added in Current::CAPABILITIES_ADDED {
                        sent.remove(*added);
                    }
                    // The last engines knew one policy.
                    sent.insert("analysis_policy_contracts".to_owned(), json!([2]));
                }
                sent
            }
        };
        // A pending request keeps its original browser and digest. The current
        // runtime is advertised by the authenticated heartbeat before any claim.
        capabilities["browser"] = json!(self.browser);
        capabilities["architecture"] = json!(self.architecture);
        capabilities["os_version"] = json!(self.os_version);
        Ok(
            json!({"enrollment_code":code,"name":self.agent_name,"os_name":self.os_name,"app_version":self.app_version,"protocol_version":1,"capabilities":capabilities}),
        )
    }
}
pub async fn enroll(
    path: &Path,
    pipe: Arc<NativePipe>,
    code: Option<&str>,
    name: Option<&str>,
) -> Result<BTreeMap<String, u64>> {
    let parent = path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?;
    bootstrap::private_directory(parent, true)?;
    let runtime = Runtime::detect(&pipe, name).await?;
    let _owner = StateLock::acquire(
        &parent.join("campaign-run.lock"),
        true,
        Duration::from_secs(1),
    )?;
    let pending_path = parent.join("enrollment-pending.json");
    if path.exists() && parent.join("agent.token").exists() {
        let b = bootstrap::load(path)?;
        let api = ApiClient::enrolled(&b)?;
        if Journal::existing(&parent.join("protocol-outbox.json"))?
            .campaign
            .is_some()
        {
            return Err(Error::new(Kind::Busy));
        }
        let key = Uuid::new_v4();
        let heartbeat = runtime.heartbeat();
        let reply = api
            .request(
                Method::POST,
                &format!("/api/v1/agents/{}/heartbeat", b.control_plane.agent_id),
                Some(&heartbeat),
                Some(key),
                false,
            )
            .await?;
        AgentHeartbeatResponse::decode(crate::api::required(reply)?)?;
        if pending_path.exists() {
            bootstrap::remove_private(&pending_path)?;
        }
        return Ok(BTreeMap::from([
            ("enrollments".to_owned(), 0),
            ("checks".to_owned(), 1),
        ]));
    }
    let code = ConnectionCode::parse(code.ok_or_else(|| Error::new(Kind::Bootstrap))?)?;
    let pending = match std::fs::symlink_metadata(&pending_path) {
        Ok(_) => serde_json::from_value::<PendingEnrollment>(strict_json::parse(
            &bootstrap::read_regular(&pending_path, 16384, true)?,
            16384,
        )?)
        .map_err(crate::error::protocol)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if path.exists() || parent.join("agent.token").exists() {
                return Err(Error::new(Kind::Bootstrap));
            }
            let pending = PendingEnrollment {
                version: 2,
                idempotency_key: Uuid::new_v4(),
                agent_name: runtime.name.clone(),
                os_name: Current::NAME.to_owned(),
                browser: BROWSER.to_owned(),
                app_version: muselens_core::PRODUCT_VERSION.to_owned(),
                protocol_version: 1,
                architecture: std::env::consts::ARCH.to_owned(),
                os_version: runtime.os_version.clone(),
                processing_model_manifest: runtime.readiness.model_manifest.clone(),
                capabilities: runtime.capabilities().as_object().cloned(),
            };
            bootstrap::atomic_private(
                &pending_path,
                muselens_core::canonical::to_string(&pending)?.as_bytes(),
                false,
            )?;
            pending
        }
        Err(_) => return Err(Error::new(Kind::Bootstrap)),
    };
    let body = pending.request(&runtime, Some(code.secret), name)?;
    let response = ApiClient::enrollment(&code.server)?
        .request(
            Method::POST,
            "/api/v1/agents/enroll",
            Some(&body),
            Some(pending.idempotency_key),
            false,
        )
        .await?;
    let enrolled = EnrollmentResponse::decode(crate::api::required(response)?)?;
    let token_path = parent.join("agent.token");
    let b = Bootstrap {
        bootstrap_version: 1,
        control_plane: ControlPlane {
            api_url: code.server,
            agent_id: enrolled.agent_id,
            token_file: token_path.clone(),
        },
    };
    if !path.exists() {
        // The key lies beside this file. Without a path both may move together.
        let mut kept = b.clone();
        kept.control_plane.token_file = "agent.token".into();
        let contents = toml::to_string(&kept).map_err(crate::error::protocol)?;
        bootstrap::atomic_private(path, contents.as_bytes(), false)?;
    } else {
        let prior = bootstrap::load(path)?;
        if prior.control_plane.agent_id != enrolled.agent_id
            || prior.control_plane.token_file != token_path
            || prior.control_plane.api_url != b.control_plane.api_url
        {
            return Err(Error::new(Kind::Bootstrap));
        }
    }
    if token_path.exists() {
        if bootstrap::token(&b)? != enrolled.agent_token {
            return Err(Error::new(Kind::Bootstrap));
        }
    } else {
        bootstrap::write_token(&token_path, &enrolled.agent_token)?;
    }
    bootstrap::token(&bootstrap::load(path)?)?;
    bootstrap::remove_private(&pending_path)?;
    Ok(BTreeMap::from([("enrollments".to_owned(), 1)]))
}
#[cfg(all(test, unix))]
#[path = "campaign_sleep_tests.rs"]
mod sleep_tests;
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_http::{Peer, Reply};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    pub(super) fn job(campaign: Uuid) -> ClaimResponse {
        let mut value = json!(crate::test_http::claim(campaign));
        value["browser"] = json!(BROWSER);
        value["configuration"]["document"]["browser"]["provider"] = json!(BROWSER);
        value["configuration"]["sha256"] =
            json!(muselens_core::canonical::sha256(&value["configuration"]["document"]).unwrap());
        ClaimResponse::decode(value).unwrap()
    }

    #[tokio::test]
    async fn finite_scope_open_coverage_cannot_seal_even_after_verified_work() {
        let root = private_fixture();
        let job = job(Uuid::new_v4());
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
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
            vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let runner = checkpointed_runner(peer.client.clone(), journal.clone());
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal,
            runner.cancel.clone(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let discovered = discovery::Discovery {
            shortcodes: vec!["Verified".into()],
            ownership_skip_candidates: Vec::new(),
            membership_skip_candidates: Vec::new(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: Vec::new(),
            reached_end: true,
            scope_total: 1,
            history_terminal: 0,
            coverage_closed: false,
            unresolved_count: 0,
            passes: vec![],
        };
        let result = runner
            .complete_browser_work(
                &job,
                &Settings::fixture(),
                &lease,
                &discovered,
                &[PostOutcome::default()],
            )
            .await;
        assert_eq!(result.unwrap_err().kind, Kind::IncompleteWork);
        lease.stop().await.unwrap();
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 1);
        assert!(requests[0].path.ends_with("/heartbeat"));
    }

    pub(super) fn private_fixture() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }

    fn checkpointed_runner(api: ApiClient, journal: Arc<Journal>) -> Runner {
        let (engine, _native) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        Runner {
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api,
            runtime: runtime(),
            journal,
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
        }
    }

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
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
        let mut original = job(Uuid::new_v4());
        original.configuration.revision_id = 5;
        original.configuration.document["browsing"]["speed"] = json!(2.0);
        original.configuration.sha256 =
            muselens_core::canonical::sha256(&original.configuration.document).unwrap();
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
            muselens_core::canonical::sha256(&adopted.configuration.document).unwrap();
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

    fn queued_status(job: &ClaimResponse) -> Value {
        json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"queued",
            "browser_sealed":false,"terminal":false,
            "processing":{"succeeded":2,"filtered":1,"pending":0,"failed":0,"total":3}})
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
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime: runtime(),
                journal: journal.clone(),
                pipe,
                cancel: Cancellation::default(),
                pace: crate::pace::tests::idle(),
                summary: BTreeMap::new(),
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
            }));
        }
    }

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
        journal
            .key(job.run_id, "job.fail", &json!({"retryable":true}))
            .unwrap();
        assert_eq!(
            runner
                .authorize_first_auto_resume(profile, job.campaign_id, job.job_id)
                .await
                .unwrap_err()
                .kind,
            Kind::RecoveryStatus
        );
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
                    muselens_core::media::HISTORICAL_MODEL_MANIFEST,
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
                    previous_model_manifest_sha256: muselens_core::media::HISTORICAL_MODEL_MANIFEST
                        .into(),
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
    async fn reclaim_checkpoint(runner: &Runner, job: &ClaimResponse) -> ClaimResponse {
        let body = json!({"capabilities":runner.runtime.capabilities(),"browser_preference":BROWSER,
            "campaign_id":job.campaign_id,"profile_username":job.profile.username,"human_analysis_enabled":true});
        runner
            .api
            .mutation(
                &Mutation {
                    journal: &runner.journal,
                    run: job.campaign_id,
                    operation: "job.claim",
                    receipt: &body,
                    attempts: 1,
                    backoff: 0.0,
                    max_backoff: 0.0,
                    guard: None,
                    response_binding: None,
                },
                "/api/v1/jobs/claim",
                &body,
                true,
                |value| runner.checkpoint_claim(job.campaign_id, value, ClaimContext::Execution),
            )
            .await
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn resume_checkpoint_drains_verified_work_before_any_required_fresh_discovery() {
        use crate::browser::scripts;
        const PROFILE: &str = "fixture_profile";
        const CODE: &str = "RetainedPost";
        const URL: &str = "https://www.instagram.com/p/RetainedPost/";
        let processing = json!({"succeeded":1,"filtered":0,"pending":0,"failed":0,"total":1});
        for mode in ["closed", "finalize", "refresh"] {
            let root = private_fixture();
            let mut claim = serde_json::to_value(job(Uuid::new_v4())).unwrap();
            claim["fence_generation"] = json!(2);
            claim["resume_discovery"] = json!({
                "mode":"bootstrap","state":mode,"reached_end":true,
                "passes":if mode == "finalize" {
                    json!([{"pass_number":1,"next_batch_sequence":3,"reload_id":null}])
                } else { json!([]) }
            });
            let job = ClaimResponse::decode(claim).unwrap();
            let journal = Arc::new(
                Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
            );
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
            let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,
                "state":"running","browser_sealed":false,"terminal":false,"processing":processing});
            let worklist = |closed| {
                json!({
                    "job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                    "scope_total":1,"history_terminal_count":0,"coverage_closed":closed,"unresolved_count":0,
                    "next_after_post_id":null,"posts":[{"post_id":1,"shortcode":CODE,
                        "canonical_url":URL,"discovery_position":1,"membership_state":"verified"}]
                })
            };
            let mut replies = vec![
                Reply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
                ),
                Reply::Json(200, worklist(mode == "closed")),
                Reply::Json(200, running.clone()),
                Reply::Json(
                    200,
                    json!({"shortcode":CODE,"post_id":1,"carousel_complete":true,
                    "date_action":"process","expected_assets":1,"terminal_for_job":true,
                    "slides":[{"slide_index":1,"stable_key":"instagram:RetainedPost:0001",
                        "kind":"photo","state":"retained"}]}),
                ),
                Reply::Json(200, running.clone()),
            ];
            if mode == "refresh" {
                replies.extend([
                    Reply::Json(
                        200,
                        json!({"accepted":[{"shortcode":CODE,"post_id":1,
                        "disposition":"known_terminal","frontier_member":false}],
                        "scan_state":"accepting"}),
                    ),
                    Reply::Json(200, json!({"accepted":[],"scan_state":"accepting"})),
                    Reply::Json(200, worklist(false)),
                    Reply::Json(200, running),
                ]);
            }
            if mode != "closed" {
                replies.push(Reply::Json(
                    200,
                    json!({"accepted":[],"scan_state":"closed"}),
                ));
            }
            if mode == "finalize" {
                replies.push(Reply::Json(200, worklist(true)));
            }
            replies.push(Reply::Json(200, json!({"status":"processing"})));
            let peer = Peer::start(replies, Uuid::new_v4()).await;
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
                NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
                    .unwrap();
            let http = peer.observed.clone();
            let native = tokio::spawn(async move {
                let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
                let mut frames = Vec::new();
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap() != 0 {
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    line.clear();
                    if frame["type"] != "request" {
                        frames.push(frame);
                        continue;
                    }
                    let op = frame["op"].as_str().unwrap();
                    let reply = match op {
                        "begin" => "ready".into(),
                        "close" => "closed".into(),
                        "navigate" => {
                            assert_eq!(mode, "refresh");
                            assert_eq!(
                                frame["args"]["url"],
                                "https://www.instagram.com/fixture_profile/"
                            );
                            assert!(http.lock().unwrap().iter().any(|request| {
                                request.path.ends_with("/posts/RetainedPost/resume")
                            }));
                            "started".into()
                        }
                        "evaluate" if mode == "refresh" => {
                            let script = frame["args"]["script"].as_str().unwrap();
                            if script == scripts::STATUS {
                                json!({"ready":"complete","origin":"https://www.instagram.com",
                                    "path":"/fixture_profile/","state":"ok","reason":"",
                                    "hasMain":true,"hasArticle":false,"visibility":"hidden",
                                    "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,
                                    "scriptCount":2,"styleSheetCount":1,"resourceCount":4,
                                    "htmlLength":1000000})
                                .to_string()
                            } else if script == scripts::grid(PROFILE).unwrap() {
                                json!({"kind":"grid","links":[URL],"observations":[{"url":URL,
                                    "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}],
                                    "unresolvedMembers":[],"coverageIncomplete":false,
                                    "postObservationCount":1,"profilePostCount":1,"height":800,"scrollY":0,
                                    "viewport":800,"maxScroll":0,"bottom":true}).to_string()
                            } else if script == scripts::scroll(PROFILE).unwrap() {
                                "bottom".into()
                            } else {
                                panic!("Terminal work must not evaluate media or the user agent");
                            }
                        }
                        _ => panic!("Unexpected checkpoint browser operation"),
                    };
                    let mut bytes = serde_json::to_vec(&json!({"v":1,"type":"response",
                        "id":frame["id"],"generation":frame["generation"],"ok":true,"result":reply}))
                        .unwrap();
                    bytes.push(b'\n');
                    reader.get_mut().write_all(&bytes).await.unwrap();
                    let closed = op == "close";
                    frames.push(frame);
                    if closed {
                        return frames;
                    }
                }
                panic!("Checkpoint browser did not close");
            });
            let mut settings = Settings::fixture();
            settings.media = 0.02;
            settings.poll = 0.001;
            settings.idle_checks = 1;
            settings.max_scrolls = 3;
            let mut browser =
                Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
                    .await
                    .unwrap();
            let runner = Runner {
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime: runtime(),
                journal,
                pipe,
                cancel: Cancellation::default(),
                pace: crate::pace::tests::idle(),
                summary: BTreeMap::new(),
            };
            runner.pipe.begin_progress(PROFILE, None).await.unwrap();
            let posts = runner
                .browser_work(
                    &job,
                    root.path(),
                    &settings,
                    &lease,
                    &mut browser,
                    &media::Downloader::new().unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(posts.len(), 1, "{mode}");
            assert_eq!(posts[0].reused, 1, "{mode}");
            assert!(posts[0].without_navigation, "{mode}");
            assert!(runner.journal.state().unwrap().records.is_empty());
            assert_eq!(
                runner
                    .journal
                    .state()
                    .unwrap()
                    .campaign
                    .unwrap()
                    .job
                    .unwrap()
                    .job_id,
                job.job_id
            );
            browser.close().await.unwrap();
            lease.stop().await.unwrap();
            let frames = native.await.unwrap();
            let scope = frames
                .iter()
                .rev()
                .find(|frame| frame["type"] == "progress")
                .unwrap();
            assert_eq!(scope["snapshot"]["posts_processed"], 1, "{mode}");
            assert_eq!(scope["snapshot"]["coverage_closed"], true, "{mode}");
            assert_eq!(scope["snapshot"]["saved"], 1, "{mode}");
            assert_eq!(
                frames
                    .iter()
                    .filter(|frame| frame["op"] == "navigate")
                    .count(),
                usize::from(mode == "refresh"),
                "{mode}"
            );
            let exchanges = peer.finish().await;
            assert!(exchanges.iter().all(|request| request.authenticated));
            assert!(exchanges[1].path.ends_with("/worklist"));
            assert_eq!(exchanges[1].body["fence_generation"], 2);
            assert_eq!(exchanges[1].body["run_id"], json!(job.run_id));
            assert_eq!(
                exchanges
                    .iter()
                    .filter(|request| request.path.ends_with("/resume"))
                    .count(),
                1
            );
            let discovery = exchanges
                .iter()
                .filter(|request| request.path.ends_with("/discoveries"))
                .collect::<Vec<_>>();
            match mode {
                "closed" => assert!(discovery.is_empty()),
                "finalize" => {
                    assert_eq!(discovery.len(), 1);
                    assert_eq!(discovery[0].body["scan"]["batch_sequence"], 3);
                    assert_eq!(discovery[0].body["scan"]["final_batch"], true);
                    assert_eq!(discovery[0].body["posts"], json!([]));
                    assert!(exchanges[exchanges.len() - 2].path.ends_with("/worklist"));
                }
                "refresh" => {
                    assert_eq!(discovery.len(), 3);
                    assert_eq!(discovery[0].body["scan"]["batch_sequence"], 1);
                    assert_eq!(discovery[0].body["scan"]["restart_checkpoint"], true);
                    assert!(
                        discovery[1..]
                            .iter()
                            .all(|r| r.body["scan"].get("restart_checkpoint").is_none())
                    );
                }
                _ => unreachable!(),
            }
            assert!(exchanges.last().unwrap().path.ends_with("/complete"));
        }
    }

    #[tokio::test]
    async fn membership_ignores_visit_missing_registered_members_and_close_all_433_without_acquisition()
     {
        use crate::browser::scripts;
        use muselens_core::contracts::discovery::{
            PostDeferRequestReason as R, PostDeferRequestStage as S,
        };
        const PROFILE: &str = "fixture_profile";
        let root = private_fixture();
        let mut job = job(Uuid::new_v4());
        job.post_skip_contract = Some(2);
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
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
        let codes = (0..28)
            .map(|i| format!("Registered{i}"))
            .collect::<Vec<_>>();
        let accepted = (0..403).map(|i| format!("Retained{i}")).collect::<Vec<_>>();
        let earlier = ["EarlierOne", "EarlierTwo"].map(|code| AcquisitionSkip {
            shortcode: code.into(),
            stage: S::Publication,
            reason: R::PublicationUnavailable,
        });
        let all = earlier
            .iter()
            .cloned()
            .chain(codes.iter().enumerate().map(|(i, code)| AcquisitionSkip {
                shortcode: code.clone(),
                stage: S::Membership,
                reason: if i % 2 == 0 {
                    R::MembershipUnverified
                } else {
                    R::MembershipUnavailable
                },
            }))
            .collect::<Vec<_>>();
        let mut replies = vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )];
        let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running","browser_sealed":false,"terminal":false,
            "processing":{"succeeded":3455,"filtered":0,"pending":0,"failed":0,"total":3455}});
        for (i, code) in accepted.iter().enumerate() {
            replies.push(Reply::Json(200,json!({"post_id":i+1,"shortcode":code,"carousel_complete":true,
                "date_action":"process","expected_assets":1,"terminal_for_job":true,
                "slides":[{"slide_index":1,"stable_key":format!("instagram:{code}:0001"),"kind":"photo","state":"retained"}]})));
            replies.push(Reply::Json(200, running.clone()));
        }
        for (i, code) in codes.iter().enumerate() {
            replies.push(Reply::Json(
                200,
                json!({"post_id":i+406,"shortcode":code,"state":"acquisition_skipped"}),
            ));
        }
        let mut rows = accepted.iter().enumerate().map(|(i,code)|json!({"post_id":i+1,"shortcode":code,
            "canonical_url":format!("https://www.instagram.com/p/{code}/"),"discovery_position":i+1,"membership_state":"verified"})).collect::<Vec<_>>();
        rows.extend(all.iter().enumerate().map(|(i,skip)|json!({"post_id":i+404,"shortcode":skip.shortcode,
            "canonical_url":format!("https://www.instagram.com/p/{}/",skip.shortcode),"discovery_position":i+404,
            "membership_state":if i<2 {"verified"}else{"unresolved"},"acquisition_skipped":true,
            "skip_stage":skip.stage,"skip_reason":skip.reason})));
        for (page, posts) in rows.chunks(200).enumerate() {
            replies.push(Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":433,"history_terminal_count":0,"coverage_closed":false,"unresolved_count":0,
                "next_after_post_id":if page<2 {Some((page+1)*200)}else{None},"acquisition_skipped_count":30,"posts":posts})));
        }
        replies.push(Reply::Json(
            200,
            json!({"accepted":[],"scan_state":"closed","duplicate":false}),
        ));
        replies.push(Reply::Json(200, json!({"status":"processing"})));
        let peer = Peer::start(replies, Uuid::new_v4()).await;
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
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let native = tokio::spawn(async move {
            let mut read = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut path = String::new();
            let mut frames = Vec::new();
            loop {
                let mut line = String::new();
                if read.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] != "request" {
                    frames.push(frame);
                    continue;
                }
                let op = frame["op"].as_str().unwrap().to_owned();
                let result = match op.as_str() {
                    "begin" => "ready".to_owned(),
                    "close" => "closed".to_owned(),
                    "navigate" => {
                        let url = frame["args"]["url"].as_str().unwrap();
                        if path.is_empty() {
                            assert_eq!(
                                url, "https://www.instagram.com/fixture_profile/",
                                "A cold checkpoint must load its selected profile before any read"
                            );
                        } else {
                            assert!(url.starts_with("https://www.instagram.com/p/Registered"));
                        }
                        path = url.trim_start_matches("https://www.instagram.com").into();
                        "started".into()
                    }
                    "evaluate" => {
                        assert!(
                            !path.is_empty(),
                            "No status or metadata evaluation is allowed on the cold blank view"
                        );
                        let script = frame["args"]["script"].as_str().unwrap();
                        if script == scripts::STATUS {
                            json!({"ready":"complete","origin":"https://www.instagram.com","path":path,"state":"ok","reason":"",
                                "hasMain":true,"hasArticle":false,"visibility":"hidden","bodyPresent":true,"bodyChildCount":3,
                                "bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1000}).to_string()
                        } else {
                            let code = path.trim_start_matches("/p/").trim_end_matches('/');
                            assert_eq!(script, scripts::membership_check(PROFILE, code).unwrap());
                            assert_eq!(
                                frame["args"]["ownership_document"]["entry"],
                                "membership_check"
                            );
                            if code
                                .trim_start_matches("Registered")
                                .parse::<usize>()
                                .unwrap()
                                % 2
                                == 0
                            {
                                "membership_unverified".into()
                            } else {
                                "membership_unavailable".into()
                            }
                        }
                    }
                    _ => panic!("Membership ignores must not request media or inference"),
                };
                let mut bytes=serde_json::to_vec(&json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":result})).unwrap();
                bytes.push(b'\n');
                read.get_mut().write_all(&bytes).await.unwrap();
                frames.push(frame);
                if op == "close" {
                    break;
                }
            }
            frames
        });
        let mut settings = Settings::fixture();
        settings.navigation_delay = 0.001;
        settings.post_delay = 0.001;
        let mut browser =
            Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
                .await
                .unwrap();
        let runner = Runner {
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime: runtime(),
            journal,
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
        };
        runner.pipe.begin_progress(PROFILE, None).await.unwrap();
        runner
            .pipe
            .progress(Update::Scope {
                total: 433,
                history: 0,
                coverage_closed: false,
                unresolved_count: 28,
                ownership_skipped: &[],
                acquisition_skipped: &earlier,
            })
            .await
            .unwrap();
        let mut discovered = discovery::Discovery {
            shortcodes: accepted.clone(),
            ownership_skip_candidates: Vec::new(),
            membership_skip_candidates: codes.clone(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: earlier.to_vec(),
            scope_total: 433,
            history_terminal: 0,
            coverage_closed: false,
            unresolved_count: 28,
            reached_end: true,
            passes: vec![discovery::PassClosure {
                mode: "bootstrap".into(),
                pass: 1,
                reload: None,
                sequence: 3,
                coverage_incomplete: false,
            }],
        };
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
            checkpoint_profile: Cell::new(CheckpointProfile::Pending),
        };
        let mut posts = BTreeMap::new();
        let mut checked = BTreeSet::new();
        let mut consecutive = 0;
        runner
            .process_discovered(
                &mut browser,
                &work,
                &mut discovered,
                &mut posts,
                &mut checked,
                &mut consecutive,
            )
            .await
            .unwrap();
        assert_eq!(discovered.scope_total, 433);
        assert_eq!(discovered.unresolved_count, 0);
        assert_eq!(discovered.acquisition_skipped.len(), 30);
        assert_eq!(posts.len(), 403);
        assert!(
            posts
                .values()
                .all(|post| post.without_navigation && post.reused == 1 && !post.deferred)
        );
        assert!(work.checkpoint_profile.get() == CheckpointProfile::Ready);
        assert!(discovered.membership_skip_candidates.is_empty());
        // The second traversal consumes only remembered markers, with no post visits.
        runner
            .process_discovered(
                &mut browser,
                &work,
                &mut discovered,
                &mut posts,
                &mut checked,
                &mut consecutive,
            )
            .await
            .unwrap();
        discovery::close(
            &mut discovered,
            &runner.api,
            &job,
            &runner.journal,
            &settings,
            &lease,
            &runner.pipe,
        )
        .await
        .unwrap();
        runner
            .pipe
            .progress(Update::Scope {
                total: 433,
                history: 0,
                coverage_closed: discovered.coverage_closed,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &discovered.acquisition_skipped,
            })
            .await
            .unwrap();
        let posts = posts.into_values().collect::<Vec<_>>();
        runner
            .complete_browser_work(&job, &settings, &lease, &discovered, &posts)
            .await
            .unwrap();
        runner
            .pipe
            .progress(Update::Finished { successful: true })
            .await
            .unwrap();
        browser.close().await.unwrap();
        lease.stop().await.unwrap();
        let frames = native.await.unwrap();
        assert_eq!(frames.iter().filter(|f| f["op"] == "navigate").count(), 29);
        let first_read = frames.iter().position(|f| f["op"] == "evaluate").unwrap();
        let first_navigation = frames.iter().position(|f| f["op"] == "navigate").unwrap();
        assert!(first_navigation < first_read);
        assert_eq!(
            frames[first_navigation]["args"]["url"],
            "https://www.instagram.com/fixture_profile/"
        );
        assert_eq!(
            frames
                .iter()
                .filter(|f| f["op"] == "navigate"
                    && f["args"]["url"] == "https://www.instagram.com/fixture_profile/")
                .count(),
            1
        );
        let first_skip = frames
            .iter()
            .position(|f| {
                f["type"] == "progress" && f["snapshot"]["acquisition_skipped_count"] == 3
            })
            .unwrap();
        let second_visit = frames
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f["op"] == "navigate"
                    && f["args"]["url"]
                        .as_str()
                        .is_some_and(|url| url.starts_with("https://www.instagram.com/p/"))
            })
            .nth(1)
            .unwrap()
            .0;
        assert!(
            first_skip < second_visit,
            "Skip presentation must precede the next candidate visit"
        );
        let final_progress = frames
            .iter()
            .rev()
            .find(|f| f["type"] == "progress")
            .unwrap();
        assert_eq!(final_progress["snapshot"]["phase"], "completed");
        assert_eq!(final_progress["snapshot"]["scope_total"], 433);
        assert_eq!(final_progress["snapshot"]["saved"], 3455);
        assert_eq!(final_progress["snapshot"]["posts_processed"], 403);
        let requests = peer.finish().await;
        assert!(requests.iter().all(|r| r.authenticated));
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.path.ends_with("/skip"))
                .count(),
            28
        );
        assert!(
            requests
                .iter()
                .filter(|r| r.path.ends_with("/skip"))
                .all(|r| r.body["stage"] == "membership" && r.body["attempts"] == 1)
        );
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.path.ends_with("/resume"))
                .count(),
            403
        );
        assert!(
            !requests
                .iter()
                .any(|r| r.path.ends_with("/inspect") || r.path.contains("/assets"))
        );
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.path.ends_with("/worklist"))
                .count(),
            3
        );
        assert_eq!(requests.last().unwrap().body["summary"]["discovered"], 433);
        assert_eq!(requests.last().unwrap().body["summary"]["processed"], 403);
        assert_eq!(
            requests.last().unwrap().body["summary"]["acquisition_skipped"],
            30
        );
        assert!(runner.journal.state().unwrap().records.is_empty());
    }

    #[tokio::test]
    async fn acquisition_skips_continue_past_six_media_failures_and_close_the_original_scope() {
        use crate::browser::scripts;
        const PROFILE: &str = "fixture_profile";
        let root = private_fixture();
        let mut job = job(Uuid::new_v4());
        job.post_skip_contract = Some(1);
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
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
        let codes = (1..=6)
            .map(|i| format!("Unavailable{i}"))
            .collect::<Vec<_>>();
        let running = json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running","browser_sealed":false,"terminal":false,"processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}});
        let mut replies = vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )];
        for (index, code) in codes.iter().enumerate() {
            replies.push(Reply::Json(200,json!({"shortcode":code,"post_id":index+1,"carousel_complete":false,"date_action":"process","expected_assets":null,"terminal_for_job":false,"slides":[]})));
            replies.push(Reply::Json(
                200,
                json!({"post_id":index+1,"shortcode":code,"state":"acquisition_skipped"}),
            ));
            replies.push(Reply::Json(200, running.clone()));
        }
        replies.push(Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,"scope_total":6,"history_terminal_count":0,"coverage_closed":true,"unresolved_count":0,"next_after_post_id":null,"acquisition_skipped_count":6,"posts":codes.iter().enumerate().map(|(i,code)|json!({"post_id":i+1,"shortcode":code,"canonical_url":format!("https://www.instagram.com/p/{code}/"),"discovery_position":i+1,"membership_state":"verified","acquisition_skipped":true,"skip_stage":"carousel","skip_reason":"carousel_incomplete"})).collect::<Vec<_>>()})));
        replies.push(Reply::Json(200, json!({"status":"processing"})));
        let peer = Peer::start(replies, Uuid::new_v4()).await;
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
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let native = tokio::spawn(async move {
            let mut read = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut path = String::new();
            let mut cold_status_refused = false;
            let mut replacement_acknowledged = false;
            let mut frames = Vec::new();
            loop {
                let mut line = String::new();
                if read.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] != "request" {
                    frames.push(frame);
                    continue;
                }
                let op = frame["op"].as_str().unwrap();
                let result: std::result::Result<String, &str> = match op {
                    "begin" => Ok("ready".into()),
                    "close" => Ok("closed".into()),
                    "replace" => {
                        assert!(
                            cold_status_refused && !replacement_acknowledged && path.is_empty()
                        );
                        assert_eq!(
                            frame["generation"].as_u64().unwrap(),
                            frame["args"]["previous_generation"].as_u64().unwrap() + 1
                        );
                        replacement_acknowledged = true;
                        Ok("replaced".into())
                    }
                    "navigate" => {
                        let url = frame["args"]["url"].as_str().unwrap();
                        assert!(url.starts_with("https://www.instagram.com/p/Unavailable"));
                        if path.is_empty() {
                            assert!(replacement_acknowledged);
                            assert_eq!(
                                url, "https://www.instagram.com/p/Unavailable1/",
                                "A verified checkpoint enters its exact first post without a profile warm-up"
                            );
                        }
                        path = url.trim_start_matches("https://www.instagram.com").into();
                        Ok("started".into())
                    }
                    "evaluate" if path.is_empty() => {
                        assert_eq!(frame["args"]["script"], scripts::STATUS);
                        assert!(!cold_status_refused && !replacement_acknowledged);
                        cold_status_refused = true;
                        Err("command_timeout")
                    }
                    "evaluate" => {
                        let script = frame["args"]["script"].as_str().unwrap();
                        if script == scripts::STATUS {
                            Ok(json!({"ready":"complete","origin":"https://www.instagram.com","path":path,"state":"ok","reason":"","hasMain":true,"hasArticle":true,"visibility":"hidden","bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,"styleSheetCount":1,"resourceCount":4,"htmlLength":1000}).to_string())
                        } else {
                            let code = path.trim_start_matches("/p/").trim_end_matches('/');
                            if script == scripts::worklist_media(PROFILE, code).unwrap() {
                                Ok(json!({"kind":"loading","reason":"native_media_unavailable","diagnostic":{"stage":"active_scope","reason":"media_not_ready"}}).to_string())
                            } else if script == scripts::prepare_media(PROFILE, code).unwrap() {
                                Ok("missing".into())
                            } else {
                                panic!(
                                    "Unexpected browser action while checking unavailable media"
                                );
                            }
                        }
                    }
                    "pace_facts" => Ok(json!({"v":1,"session":Uuid::from_u128(1),"login":null,"requests":1,"by_hand":0,"slow_down":null}).to_string()),
                    _ => panic!("Unexpected browser command"),
                };
                let mut bytes = serde_json::to_vec(&match result {
                    Ok(result) => json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":result}),
                    Err(code) => json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":false,"code":code}),
                }).unwrap();
                bytes.push(b'\n');
                read.get_mut().write_all(&bytes).await.unwrap();
                let closed = op == "close";
                frames.push(frame);
                if closed {
                    break;
                }
            }
            frames
        });
        let mut settings = Settings::fixture();
        settings.media = 0.005;
        settings.poll = 0.001;
        settings.post_delay = 0.001;
        let mut browser =
            Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
                .await
                .unwrap();
        let runner = Runner {
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime: runtime(),
            journal,
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
        };
        runner.pipe.begin_progress(PROFILE, None).await.unwrap();
        runner
            .pipe
            .progress(Update::Scope {
                total: 6,
                history: 0,
                coverage_closed: true,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &[],
            })
            .await
            .unwrap();
        let mut discovered = discovery::Discovery {
            shortcodes: codes.clone(),
            ownership_skip_candidates: Vec::new(),
            membership_skip_candidates: Vec::new(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: Vec::new(),
            scope_total: 6,
            history_terminal: 0,
            coverage_closed: true,
            unresolved_count: 0,
            reached_end: true,
            passes: Vec::new(),
        };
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
            checkpoint_profile: Cell::new(CheckpointProfile::Pending),
        };
        let mut posts = BTreeMap::new();
        let mut consecutive = 0;
        runner
            .process_discovered(
                &mut browser,
                &work,
                &mut discovered,
                &mut posts,
                &mut BTreeSet::new(),
                &mut consecutive,
            )
            .await
            .unwrap();
        assert!(posts.is_empty());
        assert_eq!(consecutive, 0);
        assert_eq!(discovered.acquisition_skipped.len(), 6);
        assert!(discovered.shortcodes.is_empty());
        assert!(work.checkpoint_profile.get() == CheckpointProfile::Pending);
        runner
            .complete_browser_work(&job, &settings, &lease, &discovered, &[])
            .await
            .unwrap();
        runner
            .pipe
            .progress(Update::Finished { successful: true })
            .await
            .unwrap();
        browser.close().await.unwrap();
        lease.stop().await.unwrap();
        let frames = native.await.unwrap();
        let final_progress = frames
            .iter()
            .rev()
            .find(|v| v["type"] == "progress")
            .unwrap();
        assert_eq!(final_progress["snapshot"]["phase"], "completed");
        assert_eq!(final_progress["snapshot"]["acquisition_skipped_count"], 6);
        assert_eq!(frames.iter().filter(|f| f["op"] == "replace").count(), 1);
        assert_eq!(frames.iter().filter(|f| f["op"] == "navigate").count(), 6);
        let first_navigation = frames.iter().find(|f| f["op"] == "navigate").unwrap();
        assert_eq!(
            first_navigation["args"]["url"],
            "https://www.instagram.com/p/Unavailable1/"
        );
        assert!(runner.journal.state().unwrap().records.is_empty());
        let observed = peer.finish().await;
        assert!(observed.iter().all(|r| r.authenticated));
        let skips = observed
            .iter()
            .filter(|r| r.path.ends_with("/skip"))
            .collect::<Vec<_>>();
        assert_eq!(skips.len(), 6);
        assert!(skips.iter().all(|r| r.body["stage"] == "carousel"
            && r.body["reason"] == "carousel_incomplete"
            && r.body["attempts"] == 1));
        assert!(
            observed
                .iter()
                .filter(|r| r.path.ends_with("/resume"))
                .all(|r| r.body["post_skips"] == true)
        );
        assert!(
            observed
                .iter()
                .all(|r| !r.path.ends_with("/defer") && !r.path.contains("/discoveries"))
        );
        assert!(observed.last().unwrap().path.ends_with("/complete"));
    }

    #[tokio::test]
    async fn empty_document_recovery_loads_profile_before_next_registered_post() {
        use crate::browser::scripts;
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
                "scope_total":2,"history_terminal_count":0,"coverage_closed":false,"unresolved_count":0,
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
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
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
                        if script == scripts::STATUS {
                            let empty = path == "/p/EmptyPost/";
                            Ok(json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
                                "state":"ok","reason":"","hasMain":!empty,"hasArticle":!empty && path == "/p/NextPost/",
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
                        } else if script == scripts::publication(PROFILE, NEXT).unwrap() {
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
        settings.automation = 0.1;
        settings.navigation = 0.05;
        settings.media = 0.02;
        settings.poll = 0.001;
        settings.idle_checks = 1;
        settings.max_scrolls = 3;
        let mut browser =
            Browser::begin(pipe.clone(), settings.clone(), lease.browser_cancellation())
                .await
                .unwrap();
        let runner = Runner {
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime: runtime(),
            journal,
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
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

    #[tokio::test]
    async fn chromium_reconciles_historical_webkit_claim_before_same_job_reclaim() {
        let root = private_fixture();
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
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

    #[test]
    fn chromium_pending_enrollment_replays_original_browser_request_without_rewriting_context() {
        let runtime = runtime();
        let earlier = *Current::BROWSERS_BEFORE.first().unwrap_or(&BROWSER);
        let mut pending = PendingEnrollment {
            version: 2,
            idempotency_key: Uuid::new_v4(),
            agent_name: "Historical client".into(),
            os_name: Current::NAME.into(),
            browser: earlier.into(),
            app_version: "1.6.28".into(),
            protocol_version: 1,
            architecture: "arm64-original".into(),
            os_version: "original-os".into(),
            processing_model_manifest: runtime.readiness.model_manifest.clone(),
            capabilities: None,
        };
        let original = muselens_core::canonical::to_string(&pending).unwrap();
        let code = "fixture-enrollment-code-01234567890123456789";
        let request = pending.request(&runtime, Some(code), None).unwrap();
        let mut expected = json!({"enrollment_code":code,"name":"Historical client","os_name":Current::NAME,
            "app_version":"1.6.28","protocol_version":1,"capabilities":{
                "browser":earlier,"architecture":"arm64-original","os_version":"original-os",
                "client_processing_contracts":[1],"analysis_policy_contracts":[2],"profile_scope_contracts":[1],
                "claim_conflict_reasons":true,"resume_discovery_contracts":[1],"ownership_skip_contracts":[1],
                "post_skip_contracts":[2,1],"content_hashes":["sha256","sha512","blake3"],
                "model_manifests":[runtime.readiness.model_manifest],"analysis_providers":["onnx_cpu"]}});
        // The Windows engine did not advertise these before the engines were joined.
        if cfg!(windows) {
            let sent = expected["capabilities"].as_object_mut().unwrap();
            sent.remove("claim_conflict_reasons");
            sent.remove("post_skip_contracts");
        }
        assert_eq!(request, expected);
        assert_eq!(
            muselens_core::canonical::to_string(&pending).unwrap(),
            original
        );
        assert!(!original.contains("capabilities"));
        // A file of this engine repeats what it sent, whatever a later one advertises.
        let sent = json!({"browser":earlier,"architecture":"arm64-original","os_version":"original-os","earlier":[1]});
        pending.capabilities = sent.as_object().cloned();
        let stored: PendingEnrollment =
            serde_json::from_str(&muselens_core::canonical::to_string(&pending).unwrap()).unwrap();
        assert_eq!(
            stored.request(&runtime, Some(code), None).unwrap()["capabilities"],
            sent
        );
        pending.capabilities = None;
        assert_eq!(runtime.heartbeat()["capabilities"]["browser"], BROWSER);
        pending.browser = BROWSER.into();
        assert_eq!(
            pending.request(&runtime, Some(code), None).unwrap()["capabilities"]["browser"],
            BROWSER
        );
        pending.browser = "edge".into();
        assert!(pending.request(&runtime, Some(code), None).is_err());
    }

    #[tokio::test]
    async fn chromium_claim_refuses_mismatched_projection_and_foreign_historical_browser() {
        let root = private_fixture();
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
        let runner = checkpointed_runner(
            ApiClient::enrollment("http://192.168.0.10:8081").unwrap(),
            journal,
        );
        let mut claim = job(Uuid::new_v4());
        claim.configuration.document["browser"]["provider"] = json!("webkit");
        claim.configuration.sha256 =
            muselens_core::canonical::sha256(&claim.configuration.document).unwrap();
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
            json!(muselens_core::canonical::sha256(&value["configuration"]["document"]).unwrap());
        let claim = ClaimResponse::decode(value).unwrap();
        assert!(
            runner
                .check_claim(&claim, claim.campaign_id, ClaimContext::HistoricalReceipt)
                .is_err()
        );
    }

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
                shortcodes: vec!["LimitFixture".into(), "PendingFixture".into()],
                ownership_skip_candidates: Vec::new(),
                membership_skip_candidates: Vec::new(),
                ownership_skipped: Vec::new(),
                acquisition_skipped: Vec::new(),
                reached_end: true,
                scope_total: 3,
                history_terminal: 1,
                coverage_closed: true,
                unresolved_count: 0,
                passes: vec![],
            };
            let posts = vec![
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
                .complete_browser_work(&job, &settings, &lease, &discovered, &posts)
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
    async fn deferred_acquisition_release_preserves_checkpoint_across_restart_and_same_job_reclaim()
    {
        release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::IncompleteWork)
            .await;
    }

    #[tokio::test]
    async fn grid_route_refusal_release_preserves_checkpoint_across_restart_and_same_job_reclaim() {
        release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::Validation).await;
    }

    #[tokio::test]
    async fn a_person_check_that_does_not_work_releases_the_job_and_keeps_the_checkpoint() {
        release_preserves_checkpoint_across_restart_and_same_job_reclaim(Kind::Analysis).await;
    }

    async fn release_preserves_checkpoint_across_restart_and_same_job_reclaim(kind: Kind) {
        let error = if kind == Kind::Validation {
            Error::grid_route_refusal(crate::error::GridRouteRefusal::Scroll)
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
        ambiguous_release_is_reconciled_after_restart_before_reclaim(Kind::PostFailureCeiling)
            .await;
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
                .any(|request| request.path.ends_with("/fail")
                    || request.path.ends_with("/complete"))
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
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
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
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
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
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime: runtime(),
            journal,
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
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
        let expected =
            crate::journal::ReceiptBinding::PostSeal(crate::journal::PostSealExpectation {
                post_id: 91,
                shortcode: "ObservedPost".to_owned(),
                expected_assets: 2,
            });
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
            let binding =
                crate::journal::ReceiptBinding::PostSeal(crate::journal::PostSealExpectation {
                    post_id: 91,
                    shortcode: "ObservedPost".into(),
                    expected_assets: 2,
                });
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
        let binding =
            crate::journal::ReceiptBinding::PostSeal(crate::journal::PostSealExpectation {
                post_id: 91,
                shortcode: "ObservedPost".into(),
                expected_assets: 1,
            });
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
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime: runtime(),
            journal,
            pipe: pipe.clone(),
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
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
        use muselens_core::{contracts::jobs::ProcessingCounts, media::AnalysisDecision};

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
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime: runtime(),
                journal: journal.clone(),
                pipe: pipe.clone(),
                cancel: Cancellation::default(),
                pace: crate::pace::tests::idle(),
                summary: BTreeMap::new(),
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

    pub(super) fn runtime() -> Runtime {
        let m: Value = serde_json::from_str(crate::host_files::PROCESSING_MANIFEST).unwrap();
        Runtime {
            name: "Fixture".into(),
            os_version: "fixture".into(),
            readiness: crate::runtime::Readiness {
                provider: "onnx_cpu".into(),
                model_manifest: m["model_manifest_sha256"].as_str().unwrap().into(),
                detector_version: m["analyzer_version"].as_str().unwrap().into(),
                decision_policy_version: m["decision_policy_version"].as_str().unwrap().into(),
                preprocessing_manifest_sha256: m["preprocessing_manifest_sha256"]
                    .as_str()
                    .unwrap()
                    .into(),
                models: m["model_artifacts"]["models"]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(|v| v["model_id"].as_str().unwrap().to_owned())
                    .collect(),
            },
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
            let snapshot: crate::progress::Snapshot =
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
            awake: Awake::default(),
            restarted: None,
            make_way: MakeWay::later(),
            api: peer.client.clone(),
            runtime,
            journal: journal.clone(),
            pipe,
            cancel: Cancellation::default(),
            pace: crate::pace::tests::idle(),
            summary: BTreeMap::new(),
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
    /// The first page answers with 429, and later the server asks for a long wait.
    #[tokio::test]
    async fn a_429_and_a_long_wait_give_the_job_back_without_another_action() {
        let fixture = crate::pace::tests::Fixture::new();
        for limited in [true, false] {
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
                        _ => json!({"ready":"complete","origin":"https://www.instagram.com",
                            "path":"/fixture_profile/","state":"rate_limited",
                            "reason":"rate_limit_response","hasMain":true,"hasArticle":false,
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
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime,
                journal: journal.clone(),
                pipe,
                cancel: Cancellation::default(),
                pace: fixture.hurried(),
                summary: BTreeMap::new(),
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
            assert_eq!(browser.await.unwrap(), usize::from(limited));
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
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime: runtime(),
                journal: journal.clone(),
                pipe: NativePipe::from_descriptors(engine.into(), output).unwrap(),
                cancel: Cancellation::default(),
                pace: crate::pace::tests::idle(),
                summary: BTreeMap::new(),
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
                    &muselens_core::canonical::to_string(&saved)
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
                awake: Awake::default(),
                restarted: None,
                make_way: MakeWay::later(),
                api: peer.client.clone(),
                runtime: runtime(),
                journal: journal.clone(),
                pipe,
                cancel: Cancellation::default(),
                pace: crate::pace::tests::idle(),
                summary: BTreeMap::new(),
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
            assert_eq!(
                std::io::Read::read(&mut &native, &mut byte)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            let requests = peer.finish().await;
            assert_eq!(requests.len(), 1);
            assert!(requests[0].path.ends_with("/status") && requests[0].idempotency.is_none());
        }
    }
}
