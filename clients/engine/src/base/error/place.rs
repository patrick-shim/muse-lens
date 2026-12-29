//! What it was about: the step on this computer, the way to the server or the rows of the page.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RateLimitSource {
    BrowserResponse,
    PageNotice,
    /// The page asked to try again later and named no reason. Something of Instagram's own may
    /// have failed. A second one soon after counts as a [`Self::PageNotice`].
    UnclearNotice,
    Photo {
        retry_after_at_ms: Option<u64>,
    },
    Server,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CarouselHistoryReason {
    SafetyLimit,
    OrdinalKey,
    NoneKnown,
}
impl CarouselHistoryReason {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::SafetyLimit => "safety_limit",
            Self::OrdinalKey => "ordinal_key",
            Self::NoneKnown => "none_known",
        }
    }
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::SafetyLimit => "Carousel safety limit reached before a final slide.",
            Self::OrdinalKey => "Carousel slide key conflicts with the canonical ordinal key.",
            Self::NoneKnown => {
                "Not one photo of the post is known by its name, and the post has other slides than its records."
            }
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct CarouselHistoryContext {
    pub(super) reason: CarouselHistoryReason,
    pub(super) slide: u32,
    pub(super) source_count: u32,
    pub(super) source_max: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GridRouteRefusal {
    Observation,
    Scroll,
    Reset,
}
impl GridRouteRefusal {
    pub(super) fn label(self) -> &'static str {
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
    pub(super) fn label(self) -> &'static str {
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
