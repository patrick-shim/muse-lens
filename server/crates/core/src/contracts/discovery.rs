//! Strict discovery contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate, words};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

words! {
    pub enum AcceptedPostDisposition {
        New = "new",
        KnownPending = "known_pending",
        KnownTerminal = "known_terminal",
    }
    pub enum DiscoveryResponseScanState {
        Accepting = "accepting",
        ReloadRequired = "reload_required",
        Closed = "closed",
    }
    pub enum DiscoveryScanMode {
        Bootstrap = "bootstrap",
        Head = "head",
        FullRescan = "full_rescan",
    }
    pub enum PostDeferRequestReason {
        AnalysisFailed = "analysis_failed",
        NavigationFailed = "navigation_failed",
        PublicationUnavailable = "publication_unavailable",
        MediaUnavailable = "media_unavailable",
        CarouselIncomplete = "carousel_incomplete",
        DownloadFailed = "download_failed",
        OwnershipUnverified = "ownership_unverified",
        MembershipUnverified = "membership_unverified",
        MembershipUnavailable = "membership_unavailable",
    }
    pub enum PostDeferRequestStage {
        Analysis = "analysis",
        Navigation = "navigation",
        Publication = "publication",
        Media = "media",
        Carousel = "carousel",
        Download = "download",
        Ownership = "ownership",
        Membership = "membership",
    }
    pub enum PostDeferResponseState {
        DeferredError = "deferred_error",
        OwnershipSkipped = "ownership_skipped",
    }
}
impl Default for PostDeferResponseState {
    fn default() -> Self {
        Self::DeferredError
    }
}

words! {
    pub enum PostDiscoveryPinState {
        Pinned = "pinned",
        Unpinned = "unpinned",
        Unknown = "unknown",
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MembershipState {
    Verified,
    Unresolved,
}
impl MembershipState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Unresolved => "unresolved",
        }
    }
}

words! {
    pub enum PostInspectionResponseDateAction {
        Process = "process",
        OutsideWindow = "outside_window",
        DeferredLimit = "deferred_limit",
    }
    pub enum PostResumeResponseDateAction {
        Process = "process",
        OutsideWindow = "outside_window",
        DeferredLimit = "deferred_limit",
        DeferredError = "deferred_error",
    }
    pub enum ResumeSlideKind {
        Photo = "photo",
        Video = "video",
    }
    pub enum ResumeSlideState {
        Staged = "staged",
        Processing = "processing",
        Publishing = "publishing",
        Retained = "retained",
        Filtered = "filtered",
        SkippedVideo = "skipped_video",
        Redeclare = "redeclare",
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedPost {
    pub disposition: AcceptedPostDisposition,
    pub frontier_member: bool,
    pub post_id: i64,
    pub shortcode: String,
}
impl Validate for AcceptedPost {
    const NAME: &'static str = "AcceptedPost";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub posts: Vec<PostDiscovery>,
    pub run_id: Uuid,
    pub scan: DiscoveryScan,
}
impl Validate for DiscoveryRequest {
    const NAME: &'static str = "DiscoveryRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryResponse {
    pub accepted: Vec<AcceptedPost>,
    #[serde(default)]
    pub duplicate: bool,
    pub scan_state: DiscoveryResponseScanState,
}
impl Validate for DiscoveryResponse {
    const NAME: &'static str = "DiscoveryResponse";
}
fn default_discoveryscan_pass_number() -> i64 {
    1
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryScan {
    pub batch_sequence: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_incomplete: Option<bool>,
    #[serde(default)]
    pub final_batch: bool,
    pub mode: DiscoveryScanMode,
    #[serde(default = "default_discoveryscan_pass_number")]
    pub pass_number: i64,
    #[serde(default)]
    pub reached_end: bool,
    #[serde(default)]
    pub reload_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_checkpoint: Option<bool>,
}
impl Validate for DiscoveryScan {
    const NAME: &'static str = "DiscoveryScan";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDeferRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub reason: PostDeferRequestReason,
    pub run_id: Uuid,
    pub stage: PostDeferRequestStage,
}
impl Validate for PostDeferRequest {
    const NAME: &'static str = "PostDeferRequest";
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostSkipRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
    pub stage: PostDeferRequestStage,
    pub reason: PostDeferRequestReason,
    pub attempts: i64,
}
impl Validate for PostSkipRequest {
    const NAME: &'static str = "PostSkipRequest";
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostSkipResponse {
    #[serde(default)]
    pub duplicate: bool,
    pub post_id: i64,
    pub shortcode: String,
    pub state: PostSkipResponseState,
}
words! {
    pub enum PostSkipResponseState {
        AcquisitionSkipped = "acquisition_skipped",
    }
}
impl Validate for PostSkipResponse {
    const NAME: &'static str = "PostSkipResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDeferResponse {
    #[serde(default)]
    pub duplicate: bool,
    pub post_id: i64,
    pub shortcode: String,
    pub state: PostDeferResponseState,
}
impl Validate for PostDeferResponse {
    const NAME: &'static str = "PostDeferResponse";
}
fn default_postdiscovery_pin_state() -> PostDiscoveryPinState {
    PostDiscoveryPinState::Unknown
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDiscovery {
    pub canonical_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_state: Option<MembershipState>,
    #[serde(default = "default_postdiscovery_pin_state")]
    pub pin_state: PostDiscoveryPinState,
    pub position: i64,
    pub shortcode: String,
}
impl Validate for PostDiscovery {
    const NAME: &'static str = "PostDiscovery";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostInspectionRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub observed_at: Timestamp,
    pub published_at_utc: Timestamp,
    pub run_id: Uuid,
}
impl Validate for PostInspectionRequest {
    const NAME: &'static str = "PostInspectionRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostInspectionResponse {
    pub date_action: PostInspectionResponseDateAction,
    #[serde(default)]
    pub duplicate: bool,
    pub post_id: i64,
    pub shortcode: String,
    pub terminal_for_job: bool,
}
impl Validate for PostInspectionResponse {
    const NAME: &'static str = "PostInspectionResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostResumeRequest {
    /// Tell of every slide by what it is known, not only its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identities: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_skips: Option<bool>,
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
}
impl Validate for PostResumeRequest {
    const NAME: &'static str = "PostResumeRequest";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostResumeResponse {
    pub carousel_complete: bool,
    pub date_action: PostResumeResponseDateAction,
    #[serde(default)]
    pub duplicate: bool,
    #[serde(default)]
    pub expected_assets: Option<i64>,
    pub post_id: i64,
    pub shortcode: String,
    pub slides: Vec<ResumeSlide>,
    pub terminal_for_job: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_skip_eligible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acquisition_skipped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_stage: Option<PostDeferRequestStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<PostDeferRequestReason>,
}
impl Validate for PostResumeResponse {
    const NAME: &'static str = "PostResumeResponse";
}

/// One slide that the page has. Its number is that of its record, which it keeps when the
/// owner removes a slide before it. No analysis or byte claim is implied.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedSlide {
    pub kind: crate::photos::media::AssetKind,
    pub slide_index: i64,
    pub stable_key: String,
}
impl Validate for ObservedSlide {
    const NAME: &'static str = "ObservedSlide";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostSealRequest {
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
    /// The slides that the page has now. Their numbers are those of the records.
    pub slides: Vec<ObservedSlide>,
    /// The records of slides that the page does not have any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent: Option<Vec<i64>>,
}
impl PostSealRequest {
    /// How many records the post has, with those whose slides it lost.
    pub fn records(&self) -> usize {
        self.slides.len() + self.absent.as_ref().map_or(0, Vec::len)
    }
}
impl Validate for PostSealRequest {
    const NAME: &'static str = "PostSealRequest";
}

/// Browser closure only; publication and job terminality retain their own gates.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostSealResponse {
    #[serde(default)]
    pub duplicate: bool,
    pub expected_assets: i64,
    pub post_id: i64,
    pub shortcode: String,
}
impl Validate for PostSealResponse {
    const NAME: &'static str = "PostSealResponse";
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeSlide {
    pub kind: ResumeSlideKind,
    pub slide_index: i64,
    pub stable_key: String,
    pub state: ResumeSlideState,
    /// Where Instagram had the photo when it was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// So wide the photo was taken. Only while a wider one may take its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
}
impl Validate for ResumeSlide {
    const NAME: &'static str = "ResumeSlide";
}
