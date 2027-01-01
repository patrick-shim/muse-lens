//! Fixed safe diagnostics. Transport and browser data are deliberately never formatted.
mod answers;
mod place;
mod situation;
mod words;
use crate::base::cooldown::Hold;
use muselens_core::Misfit;
use muselens_core::base::refusals::{Answer, Refusal};
use muselens_core::collection::pace::WaitReason;
use muselens_core::contracts::updates::SERVER_UPDATING;
use place::CarouselHistoryContext;
pub(crate) use place::GridRouteRefusal;
pub use place::{ApiStage, CarouselHistoryReason, LocalOperation, RateLimitSource};
use std::{fmt, io};
use uuid::Uuid;
use words::known_server_code;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A file of the app is missing, unsafe or not what it wrote.
    Bootstrap,
    /// This computer has no room left for a file of the app.
    DiskFull,
    /// The text to connect with is not a whole code of the server screen.
    ConnectionCode,
    /// The owner declined this computer on the server.
    ConnectionDeclined,
    /// Nobody answered in time.
    ConnectionExpired,
    /// As many computers as may ask at once ask already.
    ConnectionsFull,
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
    /// The owner signed in with another account since the run began.
    OtherLogin,
    /// Instagram is shown in a language of which the app does not know the words.
    PageLanguage,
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
    /// The server does not speak what this app needs. It has to be updated first.
    ServerTooOld,
    /// Instagram gives no answer at all. The work is not to blame, and goes on later.
    NetworkAway,
    /// The server cannot look into the archive. The work is not to blame, and goes on later.
    StorageAway,
    /// Only its followers see the posts of the profile.
    ProfilePrivate,
    /// Nobody has this name on Instagram.
    ProfileGone,
    /// Not one post of before is there any more, so the name may be somebody else's now.
    ProfileReplaced,
}
impl Kind {
    /// The pace let nothing be opened. No page failed.
    pub(crate) fn is_before_the_page(self) -> bool {
        matches!(self, Self::PaceWait | Self::OtherLogin)
    }
}
#[derive(Clone, Debug)]
pub struct Error {
    pub kind: Kind,
    pub status: Option<u16>,
    pub code: Option<String>,
    operation: Option<&'static str>,
    stage: Option<ApiStage>,
    local_operation: Option<LocalOperation>,
    carousel_history: Option<Box<CarouselHistoryContext>>,
    rate_limit_source: Option<RateLimitSource>,
    analysis_input_failure: bool,
    missing_profile_link: Option<bool>,
    grid_route_refusal: Option<GridRouteRefusal>,
    list_unread: bool,
    hold: Option<Hold>,
    /// The limit is that of the lists. Posts have one of their own.
    list_limit: bool,
    missing_route: bool,
    /// What the server said beside its code. `answers.rs`
    reason: Option<Refusal>,
    answer: Option<Answer>,
    /// The number under which the server wrote this request down.
    request: Option<Box<Uuid>>,
    /// Which part of a message broke its contract. `answers.rs`
    misfit: Option<Box<Misfit>>,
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
            list_unread: false,
            hold: None,
            list_limit: false,
            missing_route: false,
            reason: None,
            answer: None,
            request: None,
            misfit: None,
        }
    }
    pub(crate) fn of_request(mut self, request: Uuid) -> Self {
        self.request = Some(Box::new(request));
        self
    }
    pub(crate) fn held(hold: Hold) -> Self {
        Self::new(Kind::PaceWait).with_hold(Some(hold))
    }
    pub(crate) fn with_hold(mut self, hold: Option<Hold>) -> Self {
        self.hold = hold;
        self
    }
    pub(crate) fn of_lists(mut self) -> Self {
        self.list_limit = self
            .hold
            .is_some_and(|hold| hold.reason == WaitReason::Limit);
        self
    }
    /// No more of a list may be read for now, which says nothing about posts.
    pub(crate) fn is_list_limit(&self) -> bool {
        self.list_limit
    }
    /// How long the shared pace asks this login to wait.
    pub fn hold(&self) -> Option<Hold> {
        self.hold
    }
    pub fn http(status: u16, code: String) -> Self {
        // Only known protocol classifications may survive the response boundary.
        // Unknown text remains ambiguous and must not clear a durable receipt.
        if !known_server_code(&code) {
            // A server that is in trouble is asked again, whatever it calls that.
            let kind = match status {
                500..=599 => Kind::Service,
                _ => Kind::Protocol,
            };
            let mut error = Self::new(kind).at_stage(ApiStage::Response);
            // Still no answer about the request, only for the message.
            error.missing_route = code == "route_not_found";
            return error;
        }
        Self::classified(status, code)
    }
    fn classified(status: u16, code: String) -> Self {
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
            missing_route: code == "route_not_found",
            code: Some(code),
            stage: Some(ApiStage::Response),
            ..Self::new(kind)
        }
    }
    /// The server is from before this question.
    pub(crate) fn is_missing_route(&self) -> bool {
        self.missing_route
    }
    /// The server looked, and has no such thing for this computer.
    pub(crate) fn is_not_found(&self) -> bool {
        self.status == Some(404) && self.code.as_deref() == Some("not_found")
    }
    pub fn at_operation(mut self, operation: &str) -> Self {
        self.operation = match operation {
            "agent.heartbeat" => Some("agent.heartbeat"),
            "pace.ask" => Some("pace.ask"),
            "pace.slow_down" => Some("pace.slow_down"),
            "pace.go_on" => Some("pace.go_on"),
            "job.claim" => Some("job.claim"),
            "job.worklist" => Some("job.worklist"),
            "job.status" => Some("job.status"),
            "job.processing_upgrade" => Some("job.processing_upgrade"),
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
    /// Instagram asked to try again later and did not say why.
    pub(crate) fn unclear_notice() -> Self {
        Self::new(Kind::RateLimited).with_rate_limit_source(RateLimitSource::UnclearNotice)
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
    ) -> Self {
        // Contract ordinals/counts are at most 10,000. Retain only bounded facts,
        // never stable keys, sources, response bodies or arbitrary reason text.
        self.local_operation
            .get_or_insert(LocalOperation::CarouselHistory);
        self.carousel_history.get_or_insert_with(|| {
            Box::new(CarouselHistoryContext {
                reason,
                slide: slide.min(10_000) as u32,
                source_count: source_count.min(10_000) as u32,
                source_max: source_max.clamp(0, 10_000) as u32,
            })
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
    /// The posts failed one after the other, and nothing says that the others would too.
    pub(crate) fn is_of_these_posts(&self) -> bool {
        self.kind == Kind::PostFailureCeiling
            && !self.is_page_changed()
            && !self.is_person_check_unavailable()
    }
    /// Not one post could be read. That is no fault of the posts: the page has another shape than
    /// this app knows.
    pub(crate) fn with_page_changed(mut self) -> Self {
        self.code = Some("page_changed".to_owned());
        self
    }
    pub(crate) fn is_page_changed(&self) -> bool {
        matches!(self.kind, Kind::PostFailureCeiling | Kind::IncompleteWork)
            && self.code.as_deref() == Some("page_changed")
    }
    /// The page broke down while this post was read, so the post is not to blame.
    pub(crate) fn with_page_lost(mut self) -> Self {
        self.code = Some("page_lost".to_owned());
        self
    }
    pub(crate) fn is_page_lost(&self) -> bool {
        matches!(self.kind, Kind::Publication | Kind::Media | Kind::Download)
            && self.code.as_deref() == Some("page_lost")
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
    /// The list of a profile could not be read, and not one of its posts.
    pub(crate) fn of_the_list(mut self) -> Self {
        self.list_unread = self.kind == Kind::Grid && !self.is_grid_route_refusal();
        self
    }
    pub(crate) fn is_list_unread(&self) -> bool {
        self.list_unread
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
                .as_ref()
                .is_some_and(|context| context.reason == CarouselHistoryReason::NoneKnown)
    }
    /// The page that opened shows a post of somebody else, or not surely the one that was asked for.
    /// Nothing of it was taken.
    pub(crate) fn is_other_post(&self) -> bool {
        self.kind == Kind::Validation
            && self.status.is_none()
            && self.operation.is_none()
            && self.local_operation == Some(LocalOperation::MediaObservation)
    }
    /// Somebody else published the post, and the page says so with certainty. The profile may still
    /// be `named` beside them.
    pub(crate) fn other_author(named: bool) -> Self {
        let mut error =
            Self::new(Kind::Validation).at_local_operation(LocalOperation::MediaObservation);
        error.code = Some(if named { "co_author" } else { "other_author" }.to_owned());
        error
    }
    pub(crate) fn is_other_author(&self) -> bool {
        self.is_other_post() && matches!(self.code.as_deref(), Some("other_author" | "co_author"))
    }
    pub(crate) fn names_the_profile(&self) -> bool {
        self.is_other_post() && self.code.as_deref() == Some("co_author")
    }
    pub fn retryable(&self) -> bool {
        matches!(self.kind, Kind::Transport | Kind::Busy | Kind::Service)
    }
    pub fn definite(&self) -> bool {
        // A validated contract rejection proves that this attempt was refused.
        // Rate limits and server/proxy failures can follow a committed mutation.
        self.status
            .is_some_and(|status| (400..500).contains(&status) && status != 429)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostic())
    }
}
impl std::error::Error for Error {}
impl From<muselens_core::Error> for Error {
    fn from(error: muselens_core::Error) -> Self {
        Self {
            misfit: error.misfit().cloned().map(Box::new),
            ..Self::new(Kind::Protocol)
        }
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
mod tests;
