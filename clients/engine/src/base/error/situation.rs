//! What the owner is told about an error.
use super::*;
use muselens_core::base::situations::{Situation, claim_wait, pace_wait};
use muselens_core::contracts::updates::{APP_TOO_OLD, SERVER_UPDATING};

impl Error {
    /// What the owner is told. The text of `diagnostic` is only for the log.
    pub fn situation(&self) -> Situation {
        if let Some(hold) = self.hold {
            return pace_wait(hold.reason.into());
        }
        if self.missing_route && self.operation.is_some_and(|name| name.starts_with("pace.")) {
            return Situation::ServerTooOld;
        }
        if self.code.as_deref() == Some(APP_TOO_OLD) {
            return Situation::UpdateRequired;
        }
        if self.answer == Some(Answer::UpdateApp) {
            return Situation::UpdateRequired;
        }
        // Whatever the answer was about, nobody knows what it said.
        if self.is_unread() {
            return Situation::ServerUnread;
        }
        // A wait that needs nobody was too long. The others say what to do.
        if let Some(waits) = self.claim_readiness().and_then(claim_wait) {
            if waits == Situation::StorageAway {
                return Situation::StorageLost;
            }
            return match waits.words().you_can {
                None if waits != Situation::OtherComputer => Situation::ServerBusy,
                _ => waits,
            };
        }
        if self.operation == Some("job.claim")
            && self.code.as_deref() == Some("profile_already_queued")
        {
            return Situation::UnfinishedBefore;
        }
        // A reason of tomorrow is not known here, but that only the owner helps is.
        if self.answer == Some(Answer::NeedsOwner) {
            let known = self.reason.and_then(Refusal::situation);
            return known.unwrap_or(Situation::ServerSettings);
        }
        if self.is_grid_route_refusal() {
            return Situation::ListUnread;
        }
        if self.rate_limit_source == Some(RateLimitSource::Server) {
            return Situation::ServerBusy;
        }
        match self.kind {
            Kind::Bootstrap => Situation::FilesUnreadable,
            Kind::DiskFull => Situation::DiskFull,
            Kind::ConnectionCode => Situation::ConnectionCode,
            Kind::ConnectionDeclined => Situation::ConnectionDeclined,
            Kind::ConnectionExpired => Situation::ConnectionExpired,
            Kind::ConnectionsFull => Situation::ConnectionsFull,
            Kind::Authentication => Situation::ConnectionRefused,
            // The photos come from Instagram and not from the server.
            Kind::Transport | Kind::Service if self.is_photo_download() => Situation::PostsUnread,
            Kind::Transport | Kind::Service => Situation::ServerLost,
            Kind::Busy | Kind::PreclaimWait => Situation::ServerBusy,
            Kind::LeaseLost => Situation::TakenOver,
            Kind::Cancelled | Kind::CancelledRecovery => Situation::Cancelled,
            Kind::Stopped => Situation::Paused,
            Kind::Analysis => Situation::DetectorBroken,
            Kind::PostFailureCeiling if self.is_person_check_unavailable() => {
                Situation::DetectorBroken
            }
            Kind::PostFailureCeiling | Kind::IncompleteWork if self.is_page_changed() => {
                Situation::PageChanged
            }
            Kind::PostFailureCeiling if self.is_ceiling_of_refusals() => Situation::ServerDisagrees,
            Kind::PostFailureCeiling
            | Kind::IncompleteWork
            | Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Publication
            | Kind::Media
            | Kind::Download => Situation::PostsUnread,
            Kind::Grid => Situation::ListUnread,
            Kind::ProfilePrivate => Situation::ProfilePrivate,
            Kind::ProfileGone => Situation::ProfileGone,
            Kind::ProfileReplaced => Situation::ProfileReplaced,
            Kind::Login => Situation::SignIn,
            Kind::OtherLogin => Situation::OtherLogin,
            Kind::PageLanguage => Situation::PageLanguage,
            Kind::Restriction => Situation::CheckScreen,
            Kind::RateLimited => Situation::RateLimitStopped,
            Kind::ServerUpdate | Kind::AppUpdate => Situation::Updating,
            Kind::ServerTooOld => Situation::ServerTooOld,
            Kind::NetworkAway => Situation::NetworkAway,
            Kind::StorageAway => Situation::StorageLost,
            Kind::SavedRunLimit => Situation::SavedFull,
            Kind::Protocol | Kind::Conflict | Kind::Validation if self.is_disagreement() => {
                Situation::ServerDisagrees
            }
            Kind::Protocol
            | Kind::Conflict
            | Kind::Pipe
            | Kind::PipeTimeout
            | Kind::Validation
            | Kind::FailedRecovery
            | Kind::RetryRefused
            | Kind::RecoveryStatus
            | Kind::SavedRunRefused
            | Kind::PaceWait => Situation::Problem,
        }
    }
    /// Closed readiness classifications are presentation facts, never claim authority.
    pub(crate) fn claim_readiness(&self) -> Option<&'static str> {
        if self.operation != Some("job.claim") || self.status != Some(409) {
            return None;
        }
        match self.code.as_deref()? {
            "browser_busy" => Some("browser_busy"),
            "campaign_waiting" => Some("campaign_waiting"),
            "claim_archive_unavailable" => Some("claim_archive_unavailable"),
            "claim_archive_disabled" => Some("claim_archive_disabled"),
            "claim_profile_unavailable" => Some("claim_profile_unavailable"),
            "claim_processing" => Some("claim_processing"),
            "claim_not_due" => Some("claim_not_due"),
            "claim_paused" => Some("claim_paused"),
            SERVER_UPDATING => Some(SERVER_UPDATING),
            _ => None,
        }
    }
}
