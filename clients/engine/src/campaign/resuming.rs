//! Work that goes on by itself after a rest, a sleep or without the network.
use super::*;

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
/// Nothing is given up for good because of a page that was open during a sleep.
pub(super) fn awake_since(began: wake::Mark) -> Result<()> {
    if wake::since(began) {
        return Err(Error::new(Kind::PipeTimeout));
    }
    Ok(())
}

impl Runner {
    /// Whether a job stopped only because the computer slept. It then continues by itself.
    /// A page that fails again after the restart is a failure like any other.
    pub(super) fn slept_through(&self, error: &Error) -> bool {
        sleep_can_cause(error.kind)
            && wake::recent()
            && (matches!(error.kind, Kind::LeaseLost | Kind::Transport)
                || self.restarted != Some(wake::mark()))
    }
    /// A page or a photo that failed because there is no way to Instagram. No post is to blame
    /// for it, so none is put off, and the job uses up no attempt. After a page broke down, or
    /// when a photo or a part of the page got no answer, a page may show less of a post than
    /// there is: that one is left for later.
    pub(super) async fn or_network_away(&self, error: Error) -> Error {
        let asks = match error.kind {
            Kind::Transport => error.is_photo_download(),
            _ if error.is_grid_route_refusal() => false,
            Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Grid
            | Kind::Publication
            | Kind::Media
            | Kind::Download
            | Kind::PipeTimeout
            | Kind::PostFailureCeiling => true,
            _ => false,
        };
        if !asks {
            return error;
        }
        match crate::pace::Host::facts(&*self.pipe).await {
            Ok(facts) if facts.unreachable => Error::new(Kind::NetworkAway),
            Ok(facts)
                if facts.page_lost
                    && matches!(error.kind, Kind::Publication | Kind::Media | Kind::Download) =>
            {
                error.with_page_lost()
            }
            _ => error,
        }
    }
    /// Once a job continues after a sleep, a lost answer never ends it either.
    pub(super) fn asleep_or_away(&self, error: &Error, continuing: bool) -> bool {
        self.slept_through(error)
            || (continuing && matches!(error.kind, Kind::Transport | Kind::Service))
    }
    /// Wait for the server, settle what it did not answer and learn whether the job is
    /// still there for this computer. The caller then claims it again.
    pub(super) async fn continue_after_sleep(&mut self, campaign: Uuid) -> Result<()> {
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
                    return Err(Error::new(Kind::LeaseLost));
                }
                settled => {
                    if settled?.is_some() {
                        self.pipe.claim_wait(None).await?;
                    }
                    return Ok(());
                }
            }
        }
    }
    /// Whether the job may still resume. Only an answer decides that after a sleep.
    pub(super) async fn still_authorized(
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
    pub(super) fn held_job(&self) -> Result<Option<Uuid>> {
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
    pub(super) async fn authorize_auto_resume(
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
    pub(super) async fn authorize_first_auto_resume(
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
}
