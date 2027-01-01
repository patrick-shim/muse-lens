//! A whole run: one job after the other is claimed and worked on, until there is none.
use super::*;
use muselens_core::base::refusals::Answer;

/// The claims of one run, and what the last ones came to.
struct Turns {
    campaign: Uuid,
    /// The only profile of this run.
    selector: Option<String>,
    select_queued: bool,
    expected_job: Option<Uuid>,
    /// Seconds the server said that there is no place.
    busy: f64,
    /// After a sleep the same job waits for a place for as long as it takes.
    continuing: bool,
    /// While the server replaces itself, everybody waits for as long as it takes.
    updating: bool,
    /// Why the window says that this run waits.
    shown: Option<&'static str>,
}
impl Turns {
    fn waits_long(&self) -> bool {
        self.continuing || self.updating
    }
}

/// Seconds that a run waits for its turn before the owner hears of it. All of these end by
/// themselves. An archive that is away is told sooner, because somebody may have to switch it on.
fn longest_wait(readiness: Option<&str>) -> f64 {
    match readiness {
        None | Some("claim_archive_unavailable") => 300.0,
        Some(_) => 3600.0,
    }
}

/// Seconds until the next claim. An update takes minutes, because the server first lets the
/// other computers end their posts, so it is not asked as often as for a place.
fn until_the_next_claim(updating: bool, busy: f64) -> f64 {
    match 300.0 - busy {
        _ if updating => 15.0,
        left if left > 0.0 => left.min(5.0),
        _ => 30.0,
    }
}
#[cfg(test)]
#[test]
fn a_server_that_is_updated_is_asked_less_often_than_for_a_place() {
    assert_eq!(until_the_next_claim(true, 0.0), 15.0);
    assert_eq!(until_the_next_claim(false, 0.0), 5.0);
    assert_eq!(until_the_next_claim(false, 298.0), 2.0);
    assert_eq!(until_the_next_claim(false, 300.0), 30.0);
}

impl Runner {
    pub(super) async fn campaign(
        &mut self,
        profile: Option<String>,
        id: Option<Uuid>,
        staging: &Path,
        expected_job: Option<Uuid>,
        allow_queued_profile: bool,
    ) -> Result<()> {
        let prior = self.journal.state()?.campaign;
        let mut only_earlier = prior.is_some();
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
        let named = campaign;
        let campaign = self.leave_earlier_model(campaign).await?;
        // The job that was asked for went with the run that it is of.
        let expected_job = expected_job.filter(|_| campaign == named);
        let shown = self
            .settle(campaign, selector.clone(), expected_job)
            .await?;
        if self.journal.state()?.campaign.is_some_and(|c| c.exhausted) {
            self.journal.finish(campaign)?;
            self.add("campaigns", 1);
            return Ok(());
        }
        self.greet(campaign).await?;
        let downloader = media::Downloader::new()?.with_trace(self.pipe.clone());
        let mut turns = Turns {
            campaign,
            selector,
            select_queued,
            expected_job,
            busy: 0.0,
            continuing: false,
            updating: false,
            shown,
        };
        loop {
            self.cancel.check()?;
            let held = self.held_job()?;
            // A run of all let the job of a profile go that is off.
            turns.expected_job = turns.expected_job.filter(|_| held.is_some());
            // Without a job there would be nothing to come back to. The next one is claimed
            // then, and handed back before its first page.
            if self.pipe.app_waits() && held.is_some() {
                self.pace.leave_for_update().await?;
                return Err(Error::new(Kind::AppUpdate));
            }
            let job = match self.claim(&turns, held).await {
                Ok(Some(job)) => job,
                Ok(None) if turns.expected_job.is_some() => {
                    return Err(Error::new(Kind::RecoveryStatus));
                }
                Ok(None) => {
                    self.journal.finish(campaign)?;
                    self.nothing_left = only_earlier;
                    break;
                }
                Err(error) => {
                    only_earlier = false;
                    self.no_job_yet(&mut turns, held, error).await?;
                    continue;
                }
            };
            only_earlier = false;
            self.show_no_wait(&mut turns).await?;
            turns.busy = 0.0;
            turns.updating = false;
            // The preserved journal refuses a different job while the exact
            // prior job is still checkpointed.
            turns.expected_job = None;
            if let minutes @ Some(_) = wake::off() {
                let message = "The clock of this computer is wrong. The one of the server counts.";
                self.pipe
                    .news(News::ClockOff, minutes, message, true)
                    .await?;
            }
            self.awake.work();
            self.already_asked = self.journal.still_asks_whose(&job.profile.username);
            let ended = self.job(&job, staging, &downloader).await;
            self.after_the_job(&mut turns, &job, ended).await?;
        }
        self.add("campaigns", 1);
        Ok(())
    }

    /// A run that an earlier detector began cannot go on as it is. A new one takes its place, so
    /// that nobody has to do anything about it: the server ends the old one, keeps all that was
    /// accepted, and gives out only the posts that are not finished.
    async fn leave_earlier_model(&self, campaign: Uuid) -> Result<Uuid> {
        let manifest = &self.runtime.readiness.model_manifest;
        let earlier = self.journal.state()?.campaign.is_some_and(|current| {
            current.campaign_id == campaign && current.processing_model_manifest != *manifest
        });
        if !earlier {
            return Ok(campaign);
        }
        self.begin_anew("An earlier detector began this run.")
            .await?;
        let next = self.journal.state()?.campaign;
        Ok(next.map_or(campaign, |next| next.campaign_id))
    }

    /// Ends what an earlier run left open, before anything new is asked for.
    pub(super) async fn settle(
        &mut self,
        campaign: Uuid,
        selector: Option<String>,
        expected_job: Option<Uuid>,
    ) -> Result<Option<&'static str>> {
        self.journal
            .begin(campaign, selector, &self.runtime.readiness.model_manifest)?;
        if expected_job.is_none() {
            let settled = match self.reconcile(campaign).await {
                Ok(()) => self.recover(campaign).await,
                Err(error) => Err(error),
            };
            match settled {
                Err(error) if self.slept_through(&error) => {
                    self.continue_after_sleep(campaign).await?;
                }
                settled => return settled,
            }
        } else if !self.journal.state()?.records.is_empty() {
            // The end of the last run cut a request off.
            self.reconcile(campaign).await?;
        }
        Ok(None)
    }

    /// Tells the server that this computer is here and what it can do.
    async fn greet(&mut self, campaign: Uuid) -> Result<()> {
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
                crate::server::api::typed,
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
        Ok(())
    }

    /// None as long as it is not sure which there are: a run that is left out would be ended.
    fn kept_campaigns(&self, campaign: Uuid) -> Option<Vec<Uuid>> {
        let mut kept = saved_runs::kept_campaigns(self.journal.folder()?).ok()?;
        kept.push(campaign);
        Some(kept)
    }

    async fn claim(&self, turns: &Turns, held: Option<Uuid>) -> Result<Option<ClaimResponse>> {
        let mut trace_context = json!({"campaign_id":turns.campaign});
        if let Some(profile) = turns.selector.as_deref() {
            trace_context["profile"] = json!(profile);
        }
        self.pipe.trace_context(trace_context);
        self.end_run_of_another(held).await?;
        let mut capabilities = self.runtime.capabilities();
        capabilities[contract::FIELD] = json!(Contract::CLIENT);
        capabilities["claim_readiness_contracts"] = json!([1]);
        if let Some(held) = held {
            // The server then gives no other job before this one is let go.
            capabilities["held_job"] = json!(held);
        }
        if turns.selector.is_none()
            && let Some(kept) = self.kept_campaigns(turns.campaign)
        {
            // Unfinished work of this computer that is not among them has lost its files here.
            // The server then hands its posts to this run instead of leaving the profile out.
            capabilities["kept_campaigns"] = json!(kept);
        }
        if turns.select_queued {
            capabilities["queued_profile_selection_contracts"] = json!([1]);
        }
        if self.visit {
            // The server then gives a job that takes the share of one visit and leaves the rest.
            capabilities["visit_contracts"] = json!([1]);
            capabilities["left_list_contracts"] = json!([1]);
        }
        let body = json!({"capabilities":capabilities,"browser_preference":BROWSER,"campaign_id":turns.campaign,"profile_username":turns.selector,"human_analysis_enabled":true});
        let policy = Mutation {
            journal: &self.journal,
            run: turns.campaign,
            operation: "job.claim",
            receipt: &body,
            attempts: 2,
            backoff: 0.25,
            max_backoff: 1.0,
            guard: None,
            response_binding: None,
        }
        .fenced(&self.cancel);
        // A lost answer to the question is met below like that to the claim itself.
        match self.make_way.agree(&self.api).await {
            Err(error) => Err(error),
            Ok(()) => {
                self.api
                    .mutation(&policy, "/api/v1/jobs/claim", &body, true, |v| {
                        if turns.expected_job.is_some() && v.is_none() {
                            // An exact 204 settles the claim, without authority to
                            // clear the checkpoint or declare the campaign complete.
                            Ok(None)
                        } else {
                            self.checkpoint_claim(turns.campaign, v, ClaimContext::Execution)
                        }
                    })
                    .await
            }
        }
    }

    async fn show_no_wait(&self, turns: &mut Turns) -> Result<()> {
        if turns.shown.take().is_some() {
            self.pipe.claim_wait(None).await?;
        }
        Ok(())
    }

    async fn wait_out_a_sleep(&mut self, turns: &mut Turns) -> Result<()> {
        self.show_no_wait(turns).await?;
        self.continue_after_sleep(turns.campaign).await?;
        turns.continuing |= !turns.updating;
        Ok(())
    }

    /// The server gave no job. It is an error only when waiting does not help.
    async fn no_job_yet(
        &mut self,
        turns: &mut Turns,
        held: Option<Uuid>,
        error: Error,
    ) -> Result<()> {
        if self.asleep_or_away(&error, turns.waits_long()) {
            self.wait_out_a_sleep(turns).await?;
            if let Some(expected_job) = turns.expected_job
                && self.held_job()?.is_some()
            {
                self.still_authorized(
                    turns.selector.as_deref(),
                    turns.campaign,
                    expected_job,
                    true,
                )
                .await?;
            }
            return Ok(());
        }
        let readiness = error.claim_readiness();
        // Something else changed at the same moment, or the server says that it is only too early.
        let early = matches!(error.answer(), Some(Answer::AskAgain | Answer::LookAgain));
        if (error.kind == Kind::Busy || early)
            && (turns.busy < longest_wait(readiness)
                || turns.continuing
                || readiness == Some(SERVER_UPDATING))
        {
            return self.wait_for_a_place(turns, held, &error).await;
        }
        if held.is_some()
            && turns.selector.is_none()
            && readiness == Some("claim_profile_unavailable")
        {
            return self.leave_the_profile(turns, error).await;
        }
        if let Some(reason) = readiness
            && turns.shown != Some(reason)
        {
            self.pipe.claim_wait(Some(reason)).await?;
        }
        Err(error)
    }

    async fn wait_for_a_place(
        &mut self,
        turns: &mut Turns,
        held: Option<Uuid>,
        error: &Error,
    ) -> Result<()> {
        turns.updating = error.claim_readiness() == Some(SERVER_UPDATING);
        if turns.updating {
            turns.busy = 0.0;
        }
        // It may also be of a profile that was left since.
        if error.claim_readiness() == Some("browser_busy") && self.end_last_run().await? {
            return Ok(());
        }
        let reason = match error.claim_readiness() {
            // What was held up is the last run of this app, until the server lets go of it.
            Some("browser_busy") if held.is_some() && turns.busy < OWN_RUN_ENDS => {
                Some(OWN_RUN_ENDING)
            }
            reason => reason,
        };
        if let Some(reason) = reason
            && turns.shown != Some(reason)
        {
            self.pipe.claim_wait(Some(reason)).await?;
            turns.shown = Some(reason);
            self.pipe.event(error.message(), false).await?;
        }
        let delay = until_the_next_claim(turns.updating, turns.busy);
        turns.busy += delay;
        if !turns.updating && turns.busy % 15.0 == 0.0 {
            self.pipe.event(error.message(), false).await?;
        }
        if turns.expected_job.is_none() {
            match self.recover(turns.campaign).await {
                Err(error) if self.asleep_or_away(&error, turns.waits_long()) => {
                    self.wait_out_a_sleep(turns).await?;
                }
                recovered => turns.shown = recovered?.or(turns.shown),
            }
        }
        self.wait(delay).await?;
        if let Some(expected_job) = turns.expected_job {
            let asked = wake::mark();
            self.still_authorized(
                turns.selector.as_deref(),
                turns.campaign,
                expected_job,
                turns.waits_long(),
            )
            .await?;
            turns.continuing |= wake::since(asked);
        }
        Ok(())
    }

    async fn leave_the_profile(&mut self, turns: &Turns, error: Error) -> Result<()> {
        // The profile was switched off or removed. Go on with the next one.
        match self.recover(turns.campaign).await {
            Err(error) if self.asleep_or_away(&error, turns.waits_long()) => {
                self.continue_after_sleep(turns.campaign).await?;
            }
            recovered => {
                recovered?;
            }
        }
        if self.held_job()?.is_some() {
            return Err(error);
        }
        self.pipe
            .news(News::ProfilePassed,None,"This profile was switched off or removed, so this run goes on with the next one. Accepted photos stay.", false)
            .await?;
        Ok(())
    }

    /// An error of the job ends the run, unless the same job can go on or the next one begin.
    async fn after_the_job(
        &mut self,
        turns: &mut Turns,
        job: &ClaimResponse,
        ended: Result<()>,
    ) -> Result<()> {
        turns.continuing = match ended {
            Ok(()) => {
                self.passed_in_a_row = 0;
                self.journal.clear_job(turns.campaign, job.job_id)?;
                false
            }
            Err(error) if error.kind == Kind::ServerUpdate => {
                self.pipe.event(error.message(), false).await?;
                // The next claim waits until the server is there again.
                turns.updating = true;
                self.wait(MakeWay::PAUSE).await?;
                true
            }
            Err(error) if error.kind == Kind::AppUpdate => {
                self.pace.leave_for_update().await?;
                return Err(error);
            }
            Err(error) if self.slept_through(&error) => {
                self.continue_after_sleep(turns.campaign).await?;
                self.held_job()?.is_some()
            }
            Err(error)
                if self.looks_again(job.job_id, &error)
                    && (error.kind != Kind::LeaseLost || self.is_still_ours(job).await?) =>
            {
                self.looked_again = Some(job.job_id);
                self.pipe
                    .event("The server and this app do not agree about this profile, so its posts are looked at once more.", true)
                    .await?;
                self.wait(MakeWay::PAUSE).await?;
                true
            }
            // Another run took this profile over, and the others still wait for this one.
            Err(error)
                if error.kind == Kind::LeaseLost
                    && turns.selector.is_none()
                    && !self.is_still_ours(job).await? =>
            {
                self.journal.clear_job(turns.campaign, job.job_id)?;
                self.pipe
                    .news(News::RestPassed, None, error.message(), true)
                    .await?;
                false
            }
            Err(error) if self.passes_over(&error) => {
                self.pass_over(job, &error).await?;
                if turns.selector.is_some() {
                    // The end of this run. A later one begins anew.
                    self.journal.exhausted(turns.campaign)?;
                    self.journal.finish(turns.campaign)?;
                    return Err(error);
                }
                false
            }
            Err(error) => return Err(error),
        };
        Ok(())
    }
}
