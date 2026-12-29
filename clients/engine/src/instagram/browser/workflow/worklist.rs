//! A post of the list of a job: what is already known of it, and whose it is.
use super::*;

pub(super) fn publication_after_cutoff(job: &ClaimResponse, published: &str) -> Result<bool> {
    let cutoff = job
        .scope
        .as_ref()
        .filter(|scope| scope.version == 1)
        .ok_or_else(|| Error::new(Kind::Protocol))?
        .published_at_or_before
        .utc();
    Ok(chrono::DateTime::parse_from_rfc3339(published)
        .map_err(|_| Error::new(Kind::Publication))?
        .with_timezone(&chrono::Utc)
        > cutoff)
}
/// Issued only for this member after the authenticated, fenced resume response
/// has passed its exact shortcode binding. It grants entry, never media ownership.
pub(in crate::instagram::browser) struct WorklistPost<'a> {
    shortcode: &'a str,
    profile: &'a str,
    ownership_skip_eligible: bool,
}
impl<'a> WorklistPost<'a> {
    pub(super) fn after_resume(
        job: &'a ClaimResponse,
        settings: &Settings,
        shortcode: &'a str,
        resume: &PostResumeResponse,
    ) -> Result<Self> {
        if resume.shortcode != shortcode
            || resume.terminal_for_job
            || job.profile.username != settings.profile
        {
            return Err(Error::new(Kind::Validation));
        }
        Ok(Self {
            shortcode,
            profile: &job.profile.username,
            ownership_skip_eligible: resume.ownership_skip_eligible == Some(true),
        })
    }
    pub(in crate::instagram::browser) fn shortcode(&self) -> &str {
        self.shortcode
    }
    pub(in crate::instagram::browser) fn profile(&self) -> &str {
        self.profile
    }
    pub(in crate::instagram::browser) fn ownership_skip_eligible(&self) -> bool {
        self.ownership_skip_eligible
    }
    #[cfg(all(test, unix))]
    pub(in crate::instagram::browser) fn fixture(shortcode: &'a str, profile: &'a str) -> Self {
        Self {
            shortcode,
            profile,
            ownership_skip_eligible: false,
        }
    }
    #[cfg(all(test, unix))]
    pub(in crate::instagram::browser) fn ownership_skip_fixture(
        shortcode: &'a str,
        profile: &'a str,
    ) -> Self {
        Self {
            ownership_skip_eligible: true,
            ..Self::fixture(shortcode, profile)
        }
    }
}

impl Work<'_> {
    pub(super) async fn resume(&self, shortcode: &str) -> Result<PostResumeResponse> {
        self.lease.check().await?;
        let mut body = lease_body(self.job);
        if matches!(self.job.post_skip_contract, Some(1 | 2)) {
            body["post_skips"] = json!(true);
        }
        body["identities"] = json!(true);
        let receipt = envelope(self.job.job_id, Some(shortcode), None, &body)?;
        let result: PostResumeResponse = self
            .api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "post.resume",
                    &receipt,
                )
                .guarded(self.lease),
                &format!("/api/v1/jobs/{}/posts/{shortcode}/resume", self.job.job_id),
                &body,
                false,
                |value| bound_post(value, shortcode),
            )
            .await?;
        if result.shortcode != shortcode
            || result.acquisition_skipped == Some(false)
            || (!matches!(self.job.post_skip_contract, Some(1 | 2))
                && (result.acquisition_skipped.is_some()
                    || result.skip_stage.is_some()
                    || result.skip_reason.is_some()))
            || (result.acquisition_skipped.is_none()
                && (result.skip_stage.is_some() || result.skip_reason.is_some()))
        {
            return Err(Error::new(Kind::Protocol));
        }
        if result.acquisition_skipped == Some(true) {
            if !result.terminal_for_job {
                return Err(Error::new(Kind::Protocol));
            }
            crate::app::progress::AcquisitionSkip {
                shortcode: result.shortcode.clone(),
                stage: result
                    .skip_stage
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
                reason: result
                    .skip_reason
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
            }
            .validate()?;
            if result.skip_stage
                == Some(muselens_core::contracts::discovery::PostDeferRequestStage::Membership)
                && self.job.post_skip_contract != Some(2)
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        Ok(result)
    }
    pub async fn check_unresolved_ownership(
        &self,
        browser: &mut Browser,
        shortcode: &str,
    ) -> Result<bool> {
        self.lease.check().await?;
        self.pipe.trace_post(shortcode, None);
        browser.check_unresolved_ownership(shortcode).await
    }
    pub async fn check_unresolved_membership(
        &self,
        browser: &mut Browser,
        shortcode: &str,
    ) -> Result<Option<&'static str>> {
        if self.job.post_skip_contract != Some(2) {
            return Err(Error::new(Kind::Protocol));
        }
        self.lease.check().await?;
        self.pipe.trace_post(shortcode, None);
        self.ensure_checkpoint_profile(browser).await?;
        browser.check_unresolved_membership(shortcode).await
    }
    async fn ensure_checkpoint_profile(&self, browser: &mut Browser) -> Result<()> {
        if self.job.profile.username != self.settings.profile {
            return Err(Error::new(Kind::Validation));
        }
        match self.checkpoint_profile.get() {
            CheckpointProfile::Pending => {
                // Establish a document only when fenced work needs the browser.
                // Any refusal ends this initialization without another attempt.
                self.checkpoint_profile.set(CheckpointProfile::Failed);
                browser
                    .navigate(&address::profile(&self.job.profile.username))
                    .await?;
                self.checkpoint_profile.set(CheckpointProfile::Ready);
            }
            CheckpointProfile::Failed => return Err(Error::new(Kind::Navigation)),
            CheckpointProfile::Ready => {}
        }
        Ok(())
    }
}
