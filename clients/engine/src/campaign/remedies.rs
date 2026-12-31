//! What is done by itself about an end that no owner could do anything about.
//!
//! Everything here is a `match` without a rest, so a new kind of error does not compile before
//! somebody decided about it. What the app does afterwards is in `desktop/src/main/collecting/outage.ts`.
use super::*;
use muselens_core::base::refusals::Answer;

/// What can be done about a run that ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Remedy {
    /// The kept work leads nowhere, but nothing is wrong with the profile: a new run takes its
    /// place. What was accepted stays, and only unfinished posts are opened.
    BeginAnew,
    /// The owner is told, or the app waits and tries again.
    Tell,
}

impl Error {
    /// `by_owner`: the owner just asked for this work, so an end of before does not hold any more.
    pub(super) fn remedy(&self, by_owner: bool) -> Remedy {
        match self.answer() {
            Some(Answer::BeginAnew) => return Remedy::BeginAnew,
            // It was looked at once more already, or it is this very profile.
            Some(Answer::LookAgain | Answer::PassProfile | Answer::LeaveOut) => {
                return Remedy::Tell;
            }
            Some(Answer::UpdateApp | Answer::NeedsOwner | Answer::Stop) => return Remedy::Tell,
            Some(Answer::AskAgain) | None => {}
        }
        if self.is_unread() && !self.is_of_kept_work() {
            // The kept run has nothing to do with it, so a new one would meet the same.
            return Remedy::Tell;
        }
        match self.kind {
            Kind::Protocol | Kind::Conflict | Kind::Validation if self.is_disagreement() => {
                Remedy::BeginAnew
            }
            // The job ended or is unknown to the server, or changed since the app looked.
            Kind::FailedRecovery | Kind::RecoveryStatus | Kind::RetryRefused => Remedy::BeginAnew,
            Kind::CancelledRecovery if by_owner => Remedy::BeginAnew,
            // Somebody ended it on purpose while it waited.
            Kind::CancelledRecovery | Kind::Cancelled | Kind::Stopped => Remedy::Tell,
            // Of a page, or before anything was asked. A new run would meet the same.
            Kind::Protocol | Kind::Conflict | Kind::Validation => Remedy::Tell,
            // The owner has to do something.
            Kind::Bootstrap
            | Kind::DiskFull
            | Kind::ConnectionCode
            | Kind::ConnectionDeclined
            | Kind::ConnectionExpired
            | Kind::ConnectionsFull
            | Kind::Authentication
            | Kind::Login
            | Kind::OtherLogin
            | Kind::PageLanguage
            | Kind::Restriction
            | Kind::ServerTooOld
            | Kind::ProfilePrivate
            | Kind::ProfileGone
            | Kind::ProfileReplaced => Remedy::Tell,
            // These have rules of their own.
            Kind::RateLimited
            | Kind::PaceWait
            | Kind::PreclaimWait
            | Kind::ServerUpdate
            | Kind::AppUpdate
            | Kind::LeaseLost => Remedy::Tell,
            // Something is away, broke down or could not be read, and the same work goes on later.
            Kind::Transport
            | Kind::Service
            | Kind::Busy
            | Kind::NetworkAway
            | Kind::StorageAway
            | Kind::Pipe
            | Kind::PipeTimeout
            | Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Grid
            | Kind::Publication
            | Kind::Media
            | Kind::Download
            | Kind::Analysis
            | Kind::PostFailureCeiling
            | Kind::IncompleteWork
            | Kind::SavedRunRefused
            | Kind::SavedRunLimit => Remedy::Tell,
        }
    }
}

impl Runner {
    /// A run, and in place of one that cannot go on a new one. Only once: when that does not get
    /// through either, the reason is another one.
    pub(super) async fn campaign_or_anew(
        &mut self,
        profile: Option<String>,
        id: Option<Uuid>,
        staging: &Path,
        expected_job: Option<Uuid>,
        (allow_queued_profile, by_owner): (bool, bool),
    ) -> Result<()> {
        let before = self.journal.state()?.campaign;
        self.nothing_left = false;
        let done = self
            .campaign(profile, id, staging, expected_job, allow_queued_profile)
            .await;
        match done {
            Err(error) if error.remedy(by_owner) == Remedy::BeginAnew => {
                match self.begin_anew(error.message()).await? {
                    Some(profile) => self.campaign(profile, None, staging, None, true).await,
                    None => Err(error),
                }
            }
            // Somebody ended its jobs on the server, or each of its profiles was collected alone
            // since. The owner asks for new photos all the same, and nobody has looked for them.
            Ok(()) if by_owner && self.nothing_left => {
                let profile = before.and_then(|campaign| campaign.profile_username);
                self.pipe
                    .event(
                        "Nothing was left of the earlier run, so a new one begins.",
                        false,
                    )
                    .await?;
                self.campaign(profile, None, staging, None, true).await
            }
            done => done,
        }
    }

    /// Puts the record of a run aside that cannot go on. The server ends its job when the new run
    /// claims the profile, and hands over the posts that are not finished.
    pub(super) async fn begin_anew(&self, why: &str) -> Result<Option<Option<String>>> {
        let Some(earlier) = self.journal.state()?.campaign else {
            return Ok(None);
        };
        self.journal
            .begin_anew(earlier.campaign_id, &self.runtime.readiness.model_manifest)?;
        self.pipe
            .event(
                &format!("{why} A new run takes its place: accepted photos stay, and finished posts are not opened again."),
                false,
            )
            .await?;
        Ok(Some(earlier.profile_username))
    }

    /// Whether the job still is this computer's, although a request of it came too late.
    pub(super) async fn is_still_ours(&self, job: &ClaimResponse) -> Result<bool> {
        match self.status(job.job_id, job.campaign_id).await {
            Ok(status) => Ok(!status.terminal),
            Err(error) if error.is_not_found() => Ok(false),
            Err(error) => Err(error),
        }
    }
}
