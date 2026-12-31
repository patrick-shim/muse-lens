//! What the log says about an error, in fixed words.
use super::*;
use muselens_core::contracts::updates::{APP_TOO_OLD, SERVER_UPDATING};

pub(super) fn known_server_code(code: &str) -> bool {
    matches!(
        code,
        "invalid_request"
            | "invalid_agent_credential"
            | "not_found"
            | "conflict"
            | "acquisition_skip_pending"
            | "service_unavailable"
            | "database_unavailable"
            | "photos_unavailable"
            | "internal_error"
            | "browser_busy"
            | "campaign_waiting"
            | "profile_already_queued"
            | "claim_archive_unavailable"
            | "claim_archive_disabled"
            | "claim_profile_unavailable"
            | "claim_processing"
            | "claim_not_due"
            | "claim_paused"
            | SERVER_UPDATING
            | APP_TOO_OLD
            | "cancelled_job"
            | "expired_lease"
            | "stale_fence"
            | "lease_not_owned"
            | "invalid_lease"
            | "lease_lost"
            | "stale_lease"
            | "wrong_lease_owner"
            | "rate_limited"
            | "missing_idempotency_key"
            | "upload_recovery_pending"
            | "post_skipped"
            | "processing_upgrade_required"
            | "database_invariant"
            | "request_timeout"
            | "request_body_too_large"
            | "invalid_asset_identity"
            | "unexpected_idempotency_key"
            | "idempotency_mismatch"
            | "invalid_host"
            | "invalid_content_length"
    )
}

impl Error {
    pub fn diagnostic(&self) -> String {
        let mut told = self.what_failed();
        if let Some(place) = self.misfit() {
            told += &format!(" It does not fit at {place}.");
        }
        if let Some(request) = &self.request {
            told += &format!(" (request {request})");
        }
        told
    }
    fn what_failed(&self) -> String {
        if let Some(hold) = self.hold {
            return hold.message().to_owned();
        }
        if self.missing_route && self.operation.is_some_and(|name| name.starts_with("pace.")) {
            return "The server is older than this app and cannot share the pace on Instagram. Update the server first. Nothing was opened, and your progress is preserved.".to_owned();
        }
        let operation = self.operation.unwrap_or("API request");
        if let (Some(status), Some(code)) = (self.status, self.code.as_deref())
            && known_server_code(code)
        {
            let outcome = if (400..500).contains(&status) && status != 429 {
                "Server rejected"
            } else {
                "Server could not confirm"
            };
            return format!(
                "{outcome} {operation} (HTTP {status}, {code}). {}",
                self.message()
            );
        }
        if self.operation.is_none() && self.stage.is_none() {
            if let Some(phase) = self.grid_route_refusal {
                return format!(
                    "Local operation profile_grid failed. Instagram’s page could not be verified as the selected profile while {}. The run paused before using that page. Resume retries the unfinished work.",
                    phase.label()
                );
            }
            if self.local_operation == Some(LocalOperation::CarouselHistory)
                && let Some(context) = &self.carousel_history
            {
                return format!(
                    "Local operation carousel_history failed. {} (reason={}; slide={}; source_count={}; source_max={}). Checkpoint retained.",
                    context.reason.message(),
                    context.reason.label(),
                    context.slide,
                    context.source_count,
                    context.source_max,
                );
            }
            return match self.local_operation {
                Some(LocalOperation::CollaboratorVerification) if self.kind == Kind::Validation => {
                    "The app could not verify the selected profile in this post’s Instagram Collaborators dialog. The run stopped before processing this post. Your checkpoint and saved photos are preserved.".to_owned()
                }
                Some(operation) => format!(
                    "Local operation {} failed. {}",
                    operation.label(),
                    self.message()
                ),
                None => self.message().to_owned(),
            };
        }
        let stage = match self.stage {
            Some(ApiStage::Preparation) => "preparing the API request",
            Some(ApiStage::Transport) => "communicating with the server",
            Some(ApiStage::Response) => "validating the API response",
            Some(ApiStage::Acknowledgement) => "validating the server acknowledgement",
            Some(ApiStage::Recovery) => "persisting API recovery state",
            None => "performing the API operation",
        };
        format!("{operation} failed while {stage}. {}", self.message())
    }
    pub fn message(&self) -> &'static str {
        if self.operation == Some("job.claim") && self.status == Some(409) {
            match self.code.as_deref() {
                Some("claim_archive_unavailable") => {
                    return "The archive for this job is unavailable or has not passed its health check. Waiting briefly for recovery; check the server archive before trying Resume again. Your checkpoint and photos are preserved.";
                }
                Some("claim_archive_disabled") => {
                    return "The archive pinned to this job is disabled. Ask the administrator to restore that archive, then Resume. This run will not switch destinations; its checkpoint and photos are preserved.";
                }
                Some("claim_profile_unavailable") => {
                    return "This job's profile is disabled, archived or unavailable. Check its server profile settings before trying Resume. Your checkpoint and photos are preserved.";
                }
                Some("claim_processing") => {
                    return "The server is still processing this campaign's saved work. Waiting briefly for it to settle; your checkpoint and photos are preserved.";
                }
                Some("claim_not_due") => {
                    return "This job's scheduled retry time has not arrived. Waiting briefly; check Jobs for its next eligible time. Your checkpoint and photos are preserved.";
                }
                Some("claim_paused") => {
                    return "This job is paused on the server. Review it in Jobs and resolve the pause before trying Resume. Your checkpoint and photos are preserved.";
                }
                Some("profile_already_queued") => {
                    return "This profile already belongs to an unfinished run. Save this checkpoint for later, then restore the run that owns the profile from Saved runs. Jobs shows which campaign owns the profile.";
                }
                Some(SERVER_UPDATING) => {
                    return "The server is about to install a new version. This run waits and continues by itself afterwards.";
                }
                Some("campaign_waiting") => {
                    return "This campaign still has unfinished work, but the server has no job ready to claim. Check Jobs before trying Resume.";
                }
                Some("browser_busy") => {
                    return "The server could not give this run a browser job yet. Check Jobs for an active run or an existing job for this profile. Your checkpoint is preserved.";
                }
                _ => {}
            }
        }
        if self.is_unread() {
            return "The app could not read an answer of the server. An update of both helps. Saved photos and the checkpoint are preserved.";
        }
        match self.kind {
            Kind::PostFailureCeiling if self.is_person_check_unavailable() => {
                "The person check does not work on this computer right now, so this run paused before opening more posts. Your saved photos and checkpoint are preserved. Restart the app, then Resume."
            }
            Kind::PostFailureCeiling | Kind::IncompleteWork if self.is_page_changed() => {
                "Not one post could be read, so this run paused. The pages of Instagram may have changed, and the app needs an update. Your saved photos and checkpoint are preserved."
            }
            Kind::PostFailureCeiling if self.is_ceiling_of_refusals() => {
                "The server refused several posts one after the other, so this run paused. Your saved photos and checkpoint are preserved. The unfinished posts are tried again."
            }
            Kind::PostFailureCeiling => {
                "Several posts could not be read reliably, so this run paused. Your saved photos and checkpoint are preserved. Resume retries the unfinished posts."
            }
            Kind::IncompleteWork => {
                "Some posts could not be acquired. The same campaign and accepted work are preserved; Resume retries the unfinished scope."
            }
            Kind::ConnectionCode => {
                "The connection code is not complete. Copy all of it, with the address before the # sign."
            }
            Kind::ConnectionDeclined => "The owner declined this computer on the server.",
            Kind::ConnectionExpired => "Nobody accepted this computer on the server in time.",
            Kind::ConnectionsFull => {
                "Too many computers ask the server at once. Decline those that nobody knows."
            }
            Kind::Bootstrap => {
                "The app's own files on this computer are missing, unsafe, incomplete, or invalid."
            }
            Kind::DiskFull => {
                "This computer has no room left. Free some space, then Resume; saved photos and progress are preserved."
            }
            Kind::Authentication => {
                "The Docker API rejected this client enrollment. Check or renew its enrollment."
            }
            Kind::LeaseLost => "The campaign lease is no longer owned by this client.",
            Kind::Cancelled => "The server cancelled the campaign; recovery state was preserved.",
            Kind::Stopped => "Stopped by the operator. Recovery state was retained where needed.",
            Kind::Analysis => {
                "Person detection could not produce a reliable result. The post remains unfinished for retry; no uncertain photo was retained."
            }
            Kind::PipeTimeout => {
                "The browser did not acknowledge a command in time. It was not blindly replayed."
            }
            Kind::Pipe => {
                "The private native browser connection stopped or returned an invalid response."
            }
            Kind::OtherLogin => {
                "Another Instagram account is signed in than the one that this run began with. The owner decides which one goes on."
            }
            Kind::Login => "Log into Instagram in the native browser, then run the campaign again.",
            Kind::RateLimited => {
                "Instagram reported a rate limit. The campaign stopped for operator review."
            }
            Kind::PageLanguage => {
                "Instagram is shown in a language that the app cannot read. Set it to English or Korean, then resume."
            }
            Kind::Restriction => {
                "Instagram requires operator review in the visible native browser."
            }
            Kind::ProfilePrivate => {
                "This profile is private. Only accounts that it accepted as followers see its posts."
            }
            Kind::ProfileReplaced => {
                "Not one post that was collected before is on this profile any more. Nothing was downloaded, because the name may belong to somebody else now. Resume collects it as the same profile."
            }
            Kind::ProfileGone => {
                "Instagram has no profile with this name. It was renamed or removed."
            }
            Kind::Grid => match self.code.as_deref() {
                Some("missing_grid_root") => {
                    "The profile grid did not become ready (missing grid root). Recovery state was preserved."
                }
                Some("missing_visible_main") => {
                    "The profile grid did not become ready (hidden or unavailable main content). Recovery state was preserved."
                }
                Some("missing_profile_owner") => {
                    "The profile grid did not become ready (profile ownership unavailable). Recovery state was preserved."
                }
                Some("missing_scrolling_element") => {
                    "The profile grid did not become ready (scrolling element unavailable). Recovery state was preserved."
                }
                Some("invalid_scroll_geometry") => {
                    "The profile grid did not become ready (invalid scroll geometry). Recovery state was preserved."
                }
                Some("dom_inspection_error") => {
                    "The profile grid did not become ready (DOM inspection unavailable). Recovery state was preserved."
                }
                _ => "The profile grid did not become ready. Recovery state was preserved.",
            },
            Kind::FailedRecovery => {
                "The saved server job has failed and cannot resume. Refresh recovery to check whether a safe same-profile Retry is available."
            }
            Kind::CancelledRecovery => {
                "The saved server job was cancelled and cannot resume. Its recovery and accepted work remain preserved."
            }
            Kind::RetryRefused => {
                "Retry was refused because the displayed recovery changed or is not safely settled. Refresh the profile list; recovery was preserved."
            }
            Kind::RecoveryStatus => {
                "The saved job status did not match its required identity or contract. Recovery was preserved."
            }
            Kind::ServerUpdate => {
                "The server installs a new version. The run continues by itself afterwards."
            }
            Kind::AppUpdate => {
                "A new version of the app is installed now. The run continues by itself afterwards."
            }
            Kind::ServerTooOld => {
                "The server is older than this app needs. Update the server first. Nothing was opened, and your progress is preserved."
            }
            Kind::NetworkAway => {
                "Instagram gave no answer at all. The run continues by itself once there is a way to it."
            }
            Kind::StorageAway => {
                "The server could not look into the photo archive in time. The run continues by itself once it can."
            }
            Kind::PreclaimWait => {
                "The same job is not ready for automatic resume yet. No claim was sent."
            }
            Kind::SavedRunRefused => {
                "The checkpoint changed, has unresolved requests or a live lease, or another run needs saving first. Refresh Saved runs; all recovery remains preserved."
            }
            Kind::SavedRunLimit => {
                "Saved runs is full or contains unsafe entries. Existing checkpoints were preserved."
            }
            Kind::Protocol | Kind::Conflict | Kind::Validation => {
                "The API or local recovery state did not satisfy the required client protocol."
            }
            _ => {
                "The client stopped safely after an operational failure. Recovery state was retained."
            }
        }
    }
}
