//! Fixed safe diagnostics. Transport and browser data are deliberately never formatted.
use crate::cooldown::Hold;
use muselens_core::contracts::updates::SERVER_UPDATING;
use muselens_core::situations::{Situation, claim_wait, pace_wait};
use std::{fmt, io};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A file of the app is missing, unsafe or not what it wrote.
    Bootstrap,
    /// This computer has no room left for a file of the app.
    DiskFull,
    /// The text to connect with is not a whole code of the server screen.
    ConnectionCode,
    Protocol,
    Transport,
    Authentication,
    Conflict,
    Busy,
    Service,
    LeaseLost,
    Cancelled,
    Stopped,
    Pipe,
    PipeTimeout,
    Navigation,
    EmptyDocument,
    Grid,
    Publication,
    Media,
    PostFailureCeiling,
    IncompleteWork,
    Download,
    Analysis,
    Validation,
    Login,
    Restriction,
    RateLimited,
    FailedRecovery,
    CancelledRecovery,
    RetryRefused,
    RecoveryStatus,
    PreclaimWait,
    SavedRunRefused,
    SavedRunLimit,
    /// The shared pace of the login asks for a longer wait than a job is kept for.
    PaceWait,
    /// The server waits for a pause to replace itself. The run goes on after it.
    ServerUpdate,
    /// This app is about to be replaced by its next version, which goes on with the run.
    AppUpdate,
    /// Instagram gives no answer at all. The work is not to blame, and goes on later.
    NetworkAway,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RateLimitSource {
    BrowserResponse,
    PageNotice,
    Photo { retry_after_at_ms: Option<u64> },
    Server,
}

#[derive(Clone, Debug)]
pub struct Error {
    pub kind: Kind,
    pub status: Option<u16>,
    pub code: Option<String>,
    operation: Option<&'static str>,
    stage: Option<ApiStage>,
    local_operation: Option<LocalOperation>,
    carousel_history: Option<CarouselHistoryContext>,
    rate_limit_source: Option<RateLimitSource>,
    analysis_input_failure: bool,
    missing_profile_link: Option<bool>,
    grid_route_refusal: Option<GridRouteRefusal>,
    hold: Option<Hold>,
    missing_route: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CarouselHistoryReason {
    SafetyLimit,
    CompletedCount,
    EarlyFinal,
    KindIdentity,
    OrdinalKey,
}
impl CarouselHistoryReason {
    fn label(self) -> &'static str {
        match self {
            Self::SafetyLimit => "safety_limit",
            Self::CompletedCount => "completed_count",
            Self::EarlyFinal => "early_final",
            Self::KindIdentity => "kind_identity",
            Self::OrdinalKey => "ordinal_key",
        }
    }
    fn message(self) -> &'static str {
        match self {
            Self::SafetyLimit => "Carousel safety limit reached before a final slide.",
            Self::CompletedCount => {
                "Carousel finality conflicts with the server's completed slide count."
            }
            Self::EarlyFinal => {
                "Carousel reports finality before later canonical source-history ordinals."
            }
            Self::KindIdentity => "Carousel slide kind conflicts with canonical source history.",
            Self::OrdinalKey => "Carousel slide key conflicts with the canonical ordinal key.",
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct CarouselHistoryContext {
    reason: CarouselHistoryReason,
    slide: u32,
    source_count: u32,
    source_max: u32,
    expected_count: Option<u32>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GridRouteRefusal {
    Observation,
    Scroll,
    Reset,
}
impl GridRouteRefusal {
    fn label(self) -> &'static str {
        match self {
            Self::Observation => "reading the grid",
            Self::Scroll => "scrolling the grid",
            Self::Reset => "returning to the top of the grid",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalOperation {
    ProfileGrid,
    PostNavigation,
    Publication,
    CollaboratorVerification,
    MediaObservation,
    CarouselHistory,
    CarouselSeal,
    PhotoDownload,
    OriginalValidation,
    ImageAnalysis,
    ReceiptVerification,
    RuntimeReadiness,
    RecoveryScan,
}
impl LocalOperation {
    fn label(self) -> &'static str {
        match self {
            Self::ProfileGrid => "profile_grid",
            Self::PostNavigation => "post_navigation",
            Self::Publication => "publication",
            Self::CollaboratorVerification => "collaborator_verification",
            Self::MediaObservation => "media_observation",
            Self::CarouselHistory => "carousel_history",
            Self::CarouselSeal => "carousel_seal",
            Self::PhotoDownload => "photo_download",
            Self::OriginalValidation => "original_validation",
            Self::ImageAnalysis => "image_analysis",
            Self::ReceiptVerification => "receipt_verification",
            Self::RuntimeReadiness => "runtime_readiness",
            Self::RecoveryScan => "recovery_scan",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApiStage {
    Preparation,
    Transport,
    Response,
    Acknowledgement,
    Recovery,
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            status: None,
            code: None,
            operation: None,
            stage: None,
            local_operation: None,
            carousel_history: None,
            rate_limit_source: None,
            analysis_input_failure: false,
            missing_profile_link: None,
            grid_route_refusal: None,
            hold: None,
            missing_route: false,
        }
    }
    pub(crate) fn held(hold: Hold) -> Self {
        Self::new(Kind::PaceWait).with_hold(Some(hold))
    }
    pub(crate) fn with_hold(mut self, hold: Option<Hold>) -> Self {
        self.hold = hold;
        self
    }
    /// How long the shared pace asks this login to wait.
    pub fn hold(&self) -> Option<Hold> {
        self.hold
    }
    pub fn http(status: u16, code: String) -> Self {
        // Only known protocol classifications may survive the response boundary.
        // Unknown text remains ambiguous and must not clear a durable receipt.
        if !known_server_code(&code) {
            let mut error = Self::new(Kind::Protocol).at_stage(ApiStage::Response);
            // An older server. Still no answer about the request, only for the message.
            error.missing_route = code == "route_not_found";
            return error;
        }
        let kind = if code == "cancelled_job" {
            Kind::Cancelled
        } else if [
            "expired_lease",
            "stale_fence",
            "lease_not_owned",
            "invalid_lease",
            "lease_lost",
            "stale_lease",
            "wrong_lease_owner",
        ]
        .contains(&code.as_str())
        {
            Kind::LeaseLost
        } else {
            match status {
                401 | 403 => Kind::Authentication,
                410 => Kind::LeaseLost,
                400 | 422 => Kind::Validation,
                409 if matches!(
                    code.as_str(),
                    "browser_busy"
                        | SERVER_UPDATING
                        | "campaign_waiting"
                        | "claim_archive_unavailable"
                        | "claim_processing"
                        | "claim_not_due"
                ) =>
                {
                    Kind::Busy
                }
                409 | 412 => Kind::Conflict,
                429 | 500..=599 => Kind::Service,
                _ => Kind::Protocol,
            }
        };
        Self {
            status: Some(status),
            code: Some(code),
            stage: Some(ApiStage::Response),
            ..Self::new(kind)
        }
    }
    pub fn at_operation(mut self, operation: &str) -> Self {
        self.operation = match operation {
            "agent.heartbeat" => Some("agent.heartbeat"),
            "pace.ask" => Some("pace.ask"),
            "pace.slow_down" => Some("pace.slow_down"),
            "pace.go_on" => Some("pace.go_on"),
            "job.claim" => Some("job.claim"),
            "job.heartbeat" => Some("job.heartbeat"),
            "job.discoveries" => Some("job.discoveries"),
            "job.browser_seal" => Some("job.browser_seal"),
            "job.fail" => Some("job.fail"),
            "job.release" => Some("job.release"),
            "job.events" => Some("job.events"),
            "post.inspect" => Some("post.inspect"),
            "post.resume" => Some("post.resume"),
            "post.seal" => Some("post.seal"),
            "post.defer" => Some("post.defer"),
            "post.skip" => Some("post.skip"),
            "asset.preflight" => Some("asset.preflight"),
            "asset.analysis" => Some("asset.analysis"),
            "upload.initialize" => Some("upload.initialize"),
            "upload.content" => Some("upload.content"),
            _ => None,
        };
        self
    }
    pub fn at_stage(mut self, stage: ApiStage) -> Self {
        self.stage = Some(stage);
        self
    }
    pub(crate) fn with_rate_limit_source(mut self, source: RateLimitSource) -> Self {
        self.rate_limit_source = Some(source);
        self
    }
    pub fn rate_limit_source(&self) -> Option<RateLimitSource> {
        self.rate_limit_source
    }
    pub(crate) fn at_http_response(self, status: u16) -> Self {
        let error = self.at_stage(ApiStage::Response);
        if status == 429 {
            error.with_rate_limit_source(RateLimitSource::Server)
        } else {
            error
        }
    }
    pub(crate) fn is_photo_download(&self) -> bool {
        self.local_operation == Some(LocalOperation::PhotoDownload)
    }
    pub fn at_local_operation(mut self, operation: LocalOperation) -> Self {
        // An outer workflow must not hide the first boundary that refused work.
        self.local_operation.get_or_insert(operation);
        self
    }
    pub fn at_carousel_history(
        mut self,
        reason: CarouselHistoryReason,
        slide: usize,
        source_count: usize,
        source_max: i64,
        expected_count: Option<i64>,
    ) -> Self {
        // Contract ordinals/counts are at most 10,000. Retain only bounded facts,
        // never stable keys, sources, response bodies or arbitrary reason text.
        self.local_operation
            .get_or_insert(LocalOperation::CarouselHistory);
        self.carousel_history.get_or_insert(CarouselHistoryContext {
            reason,
            slide: slide.min(10_000) as u32,
            source_count: source_count.min(10_000) as u32,
            source_max: source_max.clamp(0, 10_000) as u32,
            expected_count: expected_count.map(|count| count.clamp(0, 10_000) as u32),
        });
        self
    }
    pub(crate) fn with_analysis_input_failure(mut self) -> Self {
        self.analysis_input_failure = self.kind == Kind::Analysis;
        self
    }
    pub(crate) fn is_analysis_input_failure(&self) -> bool {
        self.kind == Kind::Analysis && self.analysis_input_failure
    }
    /// The detector judges no picture at all. Unlike one bad photo this pauses the run.
    pub(crate) fn person_check_unavailable() -> Self {
        let mut error =
            Self::new(Kind::PostFailureCeiling).at_local_operation(LocalOperation::ImageAnalysis);
        error.code = Some("person_check_unavailable".to_owned());
        error
    }
    pub(crate) fn is_person_check_unavailable(&self) -> bool {
        self.kind == Kind::PostFailureCeiling
            && self.code.as_deref() == Some("person_check_unavailable")
    }
    pub(crate) fn post_route_refused() -> Self {
        let mut error = Self::new(Kind::Navigation);
        error.code = Some("post_route_refused".to_owned());
        error
    }
    pub(crate) fn is_post_route_refused(&self) -> bool {
        self.kind == Kind::Navigation
            && self.status.is_none()
            && self.code.as_deref() == Some("post_route_refused")
    }
    pub(crate) fn grid_route_refusal(phase: GridRouteRefusal) -> Self {
        let mut error = Self::new(Kind::Validation).at_local_operation(LocalOperation::ProfileGrid);
        error.grid_route_refusal = Some(phase);
        error
    }
    pub(crate) fn is_grid_route_refusal(&self) -> bool {
        self.grid_route_refusal.is_some()
    }
    pub(crate) fn settled_missing_profile_link(allow_skip: bool) -> Self {
        let mut error = Self::new(Kind::Navigation);
        error.missing_profile_link = Some(allow_skip);
        error
    }
    pub(crate) fn is_settled_missing_profile_link(&self) -> bool {
        self.kind == Kind::Navigation && self.missing_profile_link.is_some()
    }
    pub(crate) fn is_confirmed_missing_profile_link(&self) -> bool {
        self.kind == Kind::Navigation && self.missing_profile_link == Some(true)
    }
    pub(crate) fn is_deferrable_carousel_history_conflict(&self) -> bool {
        self.kind == Kind::Validation
            && self.status.is_none()
            && self.operation.is_none()
            && self.stage.is_none()
            && self.local_operation == Some(LocalOperation::CarouselHistory)
            && self
                .carousel_history
                .is_some_and(|context| match context.reason {
                    CarouselHistoryReason::CompletedCount => {
                        context.expected_count.is_some_and(|count| count > 0)
                    }
                    CarouselHistoryReason::KindIdentity => true,
                    _ => false,
                })
    }
    pub fn diagnostic(&self) -> String {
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
                && let Some(context) = self.carousel_history
            {
                let expected = context
                    .expected_count
                    .map_or_else(|| "unknown".to_owned(), |count| count.to_string());
                return format!(
                    "Local operation carousel_history failed. {} (reason={}; slide={}; source_count={}; source_max={}; expected_count={expected}). Checkpoint retained.",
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
    /// What the owner is told. The text of `diagnostic` is only for the log.
    pub fn situation(&self) -> Situation {
        if let Some(hold) = self.hold {
            return pace_wait(hold.reason.into());
        }
        if self.missing_route && self.operation.is_some_and(|name| name.starts_with("pace.")) {
            return Situation::ServerTooOld;
        }
        // A wait that needs nobody was too long. The others say what to do.
        if let Some(waits) = self.claim_readiness().and_then(claim_wait) {
            return match waits.words().you_can {
                Some(_) => waits,
                None => Situation::ServerBusy,
            };
        }
        if self.operation == Some("job.claim")
            && self.code.as_deref() == Some("profile_already_queued")
        {
            return Situation::UnfinishedBefore;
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
            Kind::PostFailureCeiling
            | Kind::IncompleteWork
            | Kind::Navigation
            | Kind::EmptyDocument
            | Kind::Publication
            | Kind::Media
            | Kind::Download => Situation::PostsUnread,
            Kind::Grid => Situation::ListUnread,
            Kind::Login => Situation::SignIn,
            Kind::Restriction => Situation::CheckScreen,
            Kind::RateLimited => Situation::RateLimitStopped,
            Kind::ServerUpdate | Kind::AppUpdate => Situation::Updating,
            Kind::NetworkAway => Situation::NetworkAway,
            Kind::Protocol
            | Kind::Conflict
            | Kind::Pipe
            | Kind::PipeTimeout
            | Kind::Validation
            | Kind::FailedRecovery
            | Kind::RetryRefused
            | Kind::RecoveryStatus
            | Kind::SavedRunRefused
            | Kind::SavedRunLimit
            | Kind::PaceWait => Situation::Problem,
        }
    }
    pub fn retryable(&self) -> bool {
        matches!(self.kind, Kind::Transport | Kind::Busy | Kind::Service)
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
    pub fn definite(&self) -> bool {
        // A validated contract rejection proves that this attempt was refused.
        // Rate limits and server/proxy failures can follow a committed mutation.
        self.status
            .is_some_and(|status| (400..500).contains(&status) && status != 429)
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
        match self.kind {
            Kind::PostFailureCeiling if self.is_person_check_unavailable() => {
                "The person check does not work on this computer right now, so this run paused before opening more posts. Your saved photos and checkpoint are preserved. Restart the app, then Resume."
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
            Kind::Login => "Log into Instagram in the native browser, then run the campaign again.",
            Kind::RateLimited => {
                "Instagram reported a rate limit. The campaign stopped for operator review."
            }
            Kind::Restriction => {
                "Instagram requires operator review in the visible native browser."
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
            Kind::NetworkAway => {
                "Instagram gave no answer at all. The run continues by itself once there is a way to it."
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
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostic())
    }
}
fn known_server_code(code: &str) -> bool {
    matches!(
        code,
        "invalid_request"
            | "invalid_agent_credential"
            | "not_found"
            | "conflict"
            | "acquisition_skip_pending"
            | "service_unavailable"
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
            | "request_body_too_large"
            | "invalid_asset_identity"
            | "unexpected_idempotency_key"
            | "idempotency_mismatch"
            | "invalid_host"
            | "invalid_content_length"
    )
}
impl std::error::Error for Error {}
impl From<muselens_core::Error> for Error {
    fn from(_: muselens_core::Error) -> Self {
        Self::new(Kind::Protocol)
    }
}
pub fn protocol<T>(_: T) -> Error {
    Error::new(Kind::Protocol)
}
pub fn filesystem(error: impl Into<io::Error>) -> Error {
    Error::new(match error.into().kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Kind::DiskFull,
        _ => Kind::Bootstrap,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_server_without_the_shared_pace_has_to_be_updated() {
        let error = Error::http(404, "route_not_found".into());
        assert_eq!(error.kind, Kind::Protocol);
        let error = error.at_operation("pace.ask");
        assert!(error.diagnostic().contains("Update the server first"));
    }
    #[test]
    fn a_full_disk_is_told_as_what_it_is() {
        let full = filesystem(io::Error::from(io::ErrorKind::StorageFull));
        assert_eq!(full.kind, Kind::DiskFull);
        assert_eq!(full.situation(), Situation::DiskFull);
        let other = filesystem(io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(other.kind, Kind::Bootstrap);
        assert_eq!(other.situation(), Situation::FilesUnreadable);
        let crowded = Error::http(429, String::new()).at_http_response(429);
        assert_eq!(crowded.situation(), Situation::ServerBusy);
    }
    #[test]
    fn why_a_run_stands_still_has_a_name() {
        let claim = |code: &str| Error::http(409, code.into()).at_operation("job.claim");
        for (error, situation) in [
            (Error::new(Kind::Login), Situation::SignIn),
            (Error::new(Kind::Restriction), Situation::CheckScreen),
            (Error::new(Kind::Stopped), Situation::Paused),
            (Error::person_check_unavailable(), Situation::DetectorBroken),
            (
                Error::http(404, "route_not_found".into()).at_operation("pace.ask"),
                Situation::ServerTooOld,
            ),
            (Error::new(Kind::Transport), Situation::ServerLost),
            (claim("claim_processing"), Situation::ServerBusy),
            (
                Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload),
                Situation::PostsUnread,
            ),
            (claim("profile_already_queued"), Situation::UnfinishedBefore),
            (claim("claim_archive_disabled"), Situation::StorageOff),
            (claim("claim_archive_unavailable"), Situation::StorageAway),
            (
                Error::grid_route_refusal(GridRouteRefusal::Scroll),
                Situation::ListUnread,
            ),
            (Error::new(Kind::Protocol), Situation::Problem),
        ] {
            assert_eq!(error.situation(), situation, "{}", error.diagnostic());
        }
    }
    #[test]
    fn claim_readiness_codes_are_closed_definite_and_distinguish_waits() {
        for (code, temporary) in [
            ("claim_archive_unavailable", true),
            ("claim_archive_disabled", false),
            ("claim_profile_unavailable", false),
            ("claim_processing", true),
            ("claim_not_due", true),
            ("claim_paused", false),
        ] {
            let error = Error::http(409, code.into()).at_operation("job.claim");
            assert_eq!(error.kind == Kind::Busy, temporary, "{code}");
            assert_eq!(error.retryable(), temporary, "{code}");
            assert!(error.definite());
            assert_eq!(error.claim_readiness(), Some(code));
            assert!(error.message().contains("preserved"));
            assert!(!error.message().contains("required client protocol"));
            assert_eq!(Error::http(409, code.into()).claim_readiness(), None);
            let ambiguous = Error::http(503, code.into()).at_operation("job.claim");
            assert!(!ambiguous.definite());
            assert_eq!(ambiguous.claim_readiness(), None);
        }
        let unknown = Error::http(409, "claim_arbitrary_detail".into()).at_operation("job.claim");
        assert_eq!(unknown.kind, Kind::Protocol);
        assert!(!unknown.definite());
        assert_eq!(unknown.claim_readiness(), None);
    }

    #[test]
    fn claim_conflict_guidance_preserves_the_definite_rejection_boundary() {
        let queued =
            Error::http(409, "profile_already_queued".to_owned()).at_operation("job.claim");
        assert!(queued.definite());
        assert!(!queued.retryable());
        assert!(
            queued
                .diagnostic()
                .contains("restore the run that owns the profile")
        );

        let waiting = Error::http(409, "campaign_waiting".to_owned()).at_operation("job.claim");
        assert!(waiting.definite());
        assert!(waiting.retryable());
        assert!(waiting.diagnostic().contains("no job ready to claim"));

        let busy = Error::http(409, "browser_busy".to_owned()).at_operation("job.claim");
        assert!(busy.retryable());
        assert!(busy.diagnostic().contains("Check Jobs"));
    }

    #[test]
    fn carousel_history_diagnostics_are_closed_bounded_and_preserve_error_semantics() {
        for (reason, label, message) in [
            (
                CarouselHistoryReason::SafetyLimit,
                "safety_limit",
                "safety limit",
            ),
            (
                CarouselHistoryReason::CompletedCount,
                "completed_count",
                "completed slide count",
            ),
            (
                CarouselHistoryReason::EarlyFinal,
                "early_final",
                "later canonical source-history ordinals",
            ),
            (
                CarouselHistoryReason::KindIdentity,
                "kind_identity",
                "slide kind",
            ),
            (
                CarouselHistoryReason::OrdinalKey,
                "ordinal_key",
                "canonical ordinal key",
            ),
        ] {
            let original = Error::new(Kind::Validation);
            let error = original
                .clone()
                .at_carousel_history(reason, 1, 2, 2, None)
                .at_carousel_history(CarouselHistoryReason::SafetyLimit, 10, 10, 10, Some(10))
                .at_local_operation(LocalOperation::PostNavigation);
            let diagnostic = error.diagnostic();
            assert!(diagnostic.starts_with("Local operation carousel_history failed."));
            assert!(diagnostic.contains(message));
            assert!(diagnostic.contains(&format!(
                "reason={label}; slide=1; source_count=2; source_max=2; expected_count=unknown"
            )));
            assert!(diagnostic.ends_with("Checkpoint retained."));
            assert!(!diagnostic.contains("accepted"));
            assert!(diagnostic.len() < 512);
            assert_eq!(error.kind, original.kind);
            assert_eq!(error.status, original.status);
            assert_eq!(error.code, original.code);
            assert_eq!(error.retryable(), original.retryable());
            assert_eq!(error.definite(), original.definite());
            assert_eq!(
                error.is_deferrable_carousel_history_conflict(),
                reason == CarouselHistoryReason::KindIdentity
            );
            for api in [
                Error::new(Kind::Validation).at_operation("post.resume"),
                Error::new(Kind::Validation).at_stage(ApiStage::Acknowledgement),
                Error::http(422, "invalid_request".into()).at_operation("post.seal"),
                Error::http(503, "service_unavailable".into()).at_operation("post.resume"),
                Error::new(Kind::Protocol)
                    .at_operation("post.resume")
                    .at_stage(ApiStage::Acknowledgement),
            ] {
                let contextual = api.clone().at_carousel_history(reason, 1, 2, 2, None);
                assert_eq!(contextual.diagnostic(), api.diagnostic());
                assert_eq!(contextual.kind, api.kind);
                assert_eq!(contextual.status, api.status);
                assert_eq!(contextual.code, api.code);
                assert_eq!(contextual.retryable(), api.retryable());
                assert_eq!(contextual.definite(), api.definite());
                assert!(!contextual.is_deferrable_carousel_history_conflict());
            }
        }
        let maximal = Error::new(Kind::Validation).at_carousel_history(
            CarouselHistoryReason::EarlyFinal,
            usize::MAX,
            usize::MAX,
            i64::MAX,
            Some(i64::MAX),
        );
        assert!(
            maximal.diagnostic().contains(
                "slide=10000; source_count=10000; source_max=10000; expected_count=10000"
            )
        );
        for output in [
            maximal.diagnostic(),
            maximal.to_string(),
            format!("{maximal:?}"),
        ] {
            assert!(output.len() < 512);
            assert!(!output.contains("https://"));
            assert!(!output.contains("instagram:"));
        }
    }

    #[test]
    fn explicit_server_cancellation_remains_distinct_from_a_lost_lease() {
        assert_eq!(
            Error::http(410, "cancelled_job".into()).kind,
            Kind::Cancelled
        );
        assert_eq!(
            Error::http(410, "expired_lease".into()).kind,
            Kind::LeaseLost
        );
    }

    #[test]
    fn api_diagnostic_retains_closed_operation_status_code_and_stage() {
        let conflict = Error::http(409, "conflict".into()).at_operation("asset.preflight");
        assert_eq!(conflict.kind, Kind::Conflict);
        assert_eq!(conflict.status, Some(409));
        assert_eq!(conflict.code.as_deref(), Some("conflict"));
        assert!(conflict.definite());
        assert!(!conflict.retryable());
        assert!(
            conflict
                .diagnostic()
                .starts_with("Server rejected asset.preflight (HTTP 409, conflict).")
        );
        let acknowledgement = Error::new(Kind::Protocol)
            .at_operation("asset.preflight")
            .at_stage(ApiStage::Acknowledgement);
        assert!(
            acknowledgement
                .diagnostic()
                .starts_with("asset.preflight failed while validating the server acknowledgement.")
        );
        assert!(!acknowledgement.definite());
        assert_eq!(acknowledgement.status, None);
        let unavailable =
            Error::http(503, "service_unavailable".into()).at_operation("asset.preflight");
        assert!(unavailable.retryable());
        assert!(!unavailable.definite());
        assert!(
            unavailable
                .diagnostic()
                .starts_with("Server could not confirm asset.preflight (HTTP 503,")
        );
    }

    #[test]
    fn api_diagnostic_never_surfaces_unknown_codes_or_operation_text() {
        for code in [
            "private_token_fixture_value",
            "https://private.invalid/?token=fixture",
            "conflict\nPRIVATE_BODY",
        ] {
            let error = Error::http(409, code.into())
                .at_operation("asset.preflight PRIVATE_BODY https://private.invalid/");
            assert_eq!(error.kind, Kind::Protocol);
            assert_eq!(error.status, None);
            assert_eq!(error.code, None);
            assert!(!error.definite());
            for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
                assert!(!diagnostic.contains("private"));
                assert!(!diagnostic.contains("PRIVATE_BODY"));
                assert!(!diagnostic.contains("https://"));
            }
        }
    }

    #[test]
    fn collaborator_verification_keeps_validation_and_explains_the_stop() {
        let error = Error::new(Kind::Validation)
            .at_local_operation(LocalOperation::CollaboratorVerification)
            .at_local_operation(LocalOperation::Publication);
        assert_eq!(error.kind, Kind::Validation);
        assert!(
            error
                .diagnostic()
                .contains("Instagram Collaborators dialog")
        );
        assert!(
            error
                .diagnostic()
                .contains("checkpoint and saved photos are preserved")
        );
    }

    #[test]
    fn local_operation_context_is_innermost_fixed_and_bounded() {
        let operations = [
            (LocalOperation::ProfileGrid, "profile_grid"),
            (LocalOperation::PostNavigation, "post_navigation"),
            (LocalOperation::Publication, "publication"),
            (LocalOperation::MediaObservation, "media_observation"),
            (LocalOperation::CarouselHistory, "carousel_history"),
            (LocalOperation::CarouselSeal, "carousel_seal"),
            (LocalOperation::PhotoDownload, "photo_download"),
            (LocalOperation::OriginalValidation, "original_validation"),
            (LocalOperation::ImageAnalysis, "image_analysis"),
            (LocalOperation::ReceiptVerification, "receipt_verification"),
            (LocalOperation::RuntimeReadiness, "runtime_readiness"),
            (LocalOperation::RecoveryScan, "recovery_scan"),
        ];
        for kind in [
            Kind::Bootstrap,
            Kind::Protocol,
            Kind::Validation,
            Kind::Conflict,
            Kind::Grid,
            Kind::Media,
            Kind::Transport,
            Kind::Busy,
            Kind::Service,
            Kind::Cancelled,
            Kind::LeaseLost,
            Kind::PostFailureCeiling,
            Kind::IncompleteWork,
        ] {
            for (operation, label) in operations {
                let original = Error::new(kind);
                let contextual = original
                    .clone()
                    .at_local_operation(operation)
                    .at_local_operation(LocalOperation::PostNavigation);
                assert_eq!(contextual.kind, original.kind);
                assert_eq!(contextual.status, original.status);
                assert_eq!(contextual.code, original.code);
                assert_eq!(contextual.retryable(), original.retryable());
                assert_eq!(contextual.definite(), original.definite());
                assert_eq!(
                    contextual.diagnostic(),
                    format!("Local operation {label} failed. {}", original.message())
                );
                assert!(contextual.diagnostic().len() < 512);
            }
        }
    }

    #[test]
    fn api_context_takes_precedence_over_local_operation_in_either_order() {
        for original in [
            Error::http(422, "invalid_request".into()).at_operation("asset.analysis"),
            Error::http(503, "service_unavailable".into()).at_operation("asset.analysis"),
            Error::http(409, "PRIVATE_RESPONSE_BODY".into()),
            Error::new(Kind::Protocol)
                .at_operation("asset.analysis")
                .at_stage(ApiStage::Acknowledgement),
            Error::new(Kind::Transport)
                .at_operation("upload.content")
                .at_stage(ApiStage::Transport),
        ] {
            for operation in [
                LocalOperation::ImageAnalysis,
                LocalOperation::ReceiptVerification,
                LocalOperation::RuntimeReadiness,
                LocalOperation::RecoveryScan,
            ] {
                let contextual = original.clone().at_local_operation(operation);
                assert_eq!(contextual.diagnostic(), original.diagnostic());
                assert_eq!(contextual.kind, original.kind);
                assert_eq!(contextual.status, original.status);
                assert_eq!(contextual.code, original.code);
                assert_eq!(contextual.retryable(), original.retryable());
                assert_eq!(contextual.definite(), original.definite());
                assert!(contextual.diagnostic().len() < 512);
                assert!(!contextual.diagnostic().contains(operation.label()));
                assert!(!format!("{contextual:?}").contains("PRIVATE_RESPONSE_BODY"));
            }
        }
        let local_first = Error::new(Kind::Protocol)
            .at_local_operation(LocalOperation::CarouselSeal)
            .at_operation("post.seal")
            .at_stage(ApiStage::Acknowledgement);
        assert_eq!(
            local_first.diagnostic(),
            Error::new(Kind::Protocol)
                .at_operation("post.seal")
                .at_stage(ApiStage::Acknowledgement)
                .diagnostic()
        );
    }

    #[test]
    fn local_context_does_not_retain_underlying_validation_payloads() {
        let error = Error::from(muselens_core::Error::invalid(
            "https://private.invalid/?token=PRIVATE_TOKEN /PRIVATE_PATH SHA256_PRIVATE_BODY",
        ))
        .at_local_operation(LocalOperation::OriginalValidation);
        for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!output.contains("https://"));
            assert!(!output.contains("PRIVATE"));
            assert!(!output.contains("token="));
            assert!(output.len() < 512);
        }
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation original_validation failed.")
        );
    }
}
