//! Which work the server gives, and what of it the journal still holds after an end in the middle.
use super::*;
use crate::records::journal::LastRun;

/// Just enough of a claim to let it go again, whatever else it says.
fn run_of(claim: &Value) -> Option<LastRun> {
    let run: Uuid = claim["run_id"].as_str()?.parse().ok()?;
    let token = claim["lease_token"].as_str()?;
    let fence = claim["fence_generation"].as_i64()?;
    Some(LastRun {
        job_id: claim["job_id"].as_str()?.parse().ok()?,
        lease: json!({"run_id":run,"lease_token":token,"fence_generation":fence}),
    })
}

impl Runner {
    pub(super) fn check_claim(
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
                != muselens_core::base::canonical::sha256(&job.configuration.document)?
        {
            return Err(Error::new(Kind::Protocol));
        }
        let policy: muselens_core::photos::media::AnalysisPolicy =
            serde_json::from_value(job.configuration.document["processing"].clone())
                .map_err(crate::base::error::protocol)?;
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
    pub(super) fn checkpoint_claim(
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
                let given = run_of(&value);
                let read = ClaimResponse::decode(value).map_err(Error::from);
                let job = match read.and_then(|job| {
                    self.check_claim(&job, campaign, context)?;
                    Ok(job)
                }) {
                    Ok(job) => job,
                    Err(error) => {
                        // The server gave a place that nobody will use. The next claim hands it
                        // back first, or it would hear that somebody else is at work.
                        if let Some(run) = given
                            && (context == ClaimContext::Execution
                                || self.journal.last_run()?.is_none())
                        {
                            self.journal.keep_last_run(&run)?;
                        }
                        return Err(error);
                    }
                };
                self.journal.checkpoint(
                    campaign,
                    job.job_id,
                    job.run_id,
                    job.lease_expires_at.utc(),
                )?;
                self.journal.keep_last_run(&LastRun {
                    job_id: job.job_id,
                    lease: lease_body(&job),
                })?;
                Ok(Some(job))
            }
        }
    }
    pub(super) async fn reconcile(&self, campaign: Uuid) -> Result<()> {
        for record in self.journal.state()?.records {
            self.cancel.check()?;
            // What was accepted then cannot be used now, and never will be. With the name of the
            // request it counts as a disagreement, and a new run takes the place of this one.
            let useless = |error: Error| error.at_operation(&record.operation);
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
                    self.journal
                        .commit_processing_upgrade(
                            expected,
                            receipt
                                .response_body
                                .ok_or_else(|| Error::new(Kind::Protocol))?,
                        )
                        .map_err(useless)?;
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
                        )
                        .map_err(useless)?;
                    } else {
                        match validate_receipt(&record, body).map_err(useless) {
                            // The post is asked about again, and so is whether we are online. An
                            // earlier run, maybe of another job, needs no answer any more. Of an
                            // end that the server took, the state of the job is asked below.
                            Err(error)
                                if error.is_refused_post()
                                    || error.is_unread()
                                        && matches!(
                                            record.operation.as_str(),
                                            "post.seal" | "job.browser_seal"
                                        )
                                    || record.operation == "agent.heartbeat"
                                    || !self.is_held_run(record.run_identity)? => {}
                            read => read?,
                        }
                    }
                }
            }
            if !matches!(record.operation.as_str(), "agent.heartbeat" | "job.claim") {
                // The job of the request may be done meanwhile. There is nothing to ask then.
                if let Some(job) = self.held_job()? {
                    self.status(job, campaign).await?;
                }
            }
            self.journal.complete(record.request_id)?;
        }
        Ok(())
    }
    /// An app of before kept what it had asked about a job that it let go.
    fn is_held_run(&self, run: Uuid) -> Result<bool> {
        let held = self.journal.state()?.campaign.and_then(|now| now.job);
        Ok(held.is_some_and(|job| job.run_id == run))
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
    /// What the window says that it waited for, if it did.
    pub(super) async fn recover(&self, campaign: Uuid) -> Result<Option<&'static str>> {
        let Some(campaign_state) = self.journal.state()?.campaign else {
            return Ok(None);
        };
        let Some(job) = campaign_state.job else {
            return Ok(None);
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
                if status.state.as_str() == "failed" && job.resolution_intent.is_none() {
                    self.pipe
                        .event("The work on this profile ended before it was done. The run goes on with the next one.", true)
                        .await?;
                }
                self.journal.clear_job(campaign, job.job_id)?;
                return Ok(None);
            }
            return Err(Error::new(if status.state.as_str() == "cancelled" {
                Kind::CancelledRecovery
            } else {
                Kind::FailedRecovery
            }));
        }
        if job.resolution_intent.is_some() {
            // An app of before began to give this job up. A new run takes its place.
            return Err(Error::new(Kind::RecoveryStatus));
        }
        if status.state.as_str() == "paused" {
            // What a claim would answer, so the app shows why nothing continues.
            return Err(Error::http(409, "claim_paused".to_owned()).at_operation("job.claim"));
        }
        if matches!(status.state.as_str(), "leased" | "running") && !self.end_last_run().await? {
            let expiry = chrono::DateTime::parse_from_rfc3339(&job.lease_expires_at)
                .map_err(crate::base::error::protocol)?
                .with_timezone(&Utc);
            let seconds = (expiry - wake::now()).num_milliseconds().max(0) as f64 / 1000.0;
            // The server supports leases up to fifteen minutes. This local
            // deadline only bounds waiting; the next claim still requires the
            // server's authoritative owner/fence check.
            self.cancel.check()?;
            if seconds > 0.0 {
                self.pipe.claim_wait(Some(OWN_RUN_ENDING)).await?;
                self.wait(seconds.min(900.0)).await?;
                return Ok(Some(OWN_RUN_ENDING));
            }
        }
        Ok(None)
    }
}
