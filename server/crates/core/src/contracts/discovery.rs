//! Strict discovery contract records. JSON schema is authoritative for field bounds.
use super::{Timestamp, Validate};
use crate::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcceptedPostDisposition {
    #[serde(rename = "new")]
    New,
    #[serde(rename = "known_pending")]
    KnownPending,
    #[serde(rename = "known_terminal")]
    KnownTerminal,
}
impl AcceptedPostDisposition {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::New => "new",
            Self::KnownPending => "known_pending",
            Self::KnownTerminal => "known_terminal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscoveryResponseScanState {
    #[serde(rename = "accepting")]
    Accepting,
    #[serde(rename = "reload_required")]
    ReloadRequired,
    #[serde(rename = "closed")]
    Closed,
}
impl DiscoveryResponseScanState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Accepting => "accepting",
            Self::ReloadRequired => "reload_required",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscoveryScanMode {
    #[serde(rename = "bootstrap")]
    Bootstrap,
    #[serde(rename = "head")]
    Head,
    #[serde(rename = "full_rescan")]
    FullRescan,
}
impl DiscoveryScanMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bootstrap => "bootstrap",
            Self::Head => "head",
            Self::FullRescan => "full_rescan",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostDeferRequestReason {
    #[serde(rename = "analysis_failed")]
    AnalysisFailed,
    #[serde(rename = "navigation_failed")]
    NavigationFailed,
    #[serde(rename = "publication_unavailable")]
    PublicationUnavailable,
    #[serde(rename = "media_unavailable")]
    MediaUnavailable,
    #[serde(rename = "carousel_incomplete")]
    CarouselIncomplete,
    #[serde(rename = "download_failed")]
    DownloadFailed,
    #[serde(rename = "ownership_unverified")]
    OwnershipUnverified,
    #[serde(rename = "membership_unverified")]
    MembershipUnverified,
    #[serde(rename = "membership_unavailable")]
    MembershipUnavailable,
}
impl PostDeferRequestReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AnalysisFailed => "analysis_failed",
            Self::NavigationFailed => "navigation_failed",
            Self::PublicationUnavailable => "publication_unavailable",
            Self::MediaUnavailable => "media_unavailable",
            Self::CarouselIncomplete => "carousel_incomplete",
            Self::DownloadFailed => "download_failed",
            Self::OwnershipUnverified => "ownership_unverified",
            Self::MembershipUnverified => "membership_unverified",
            Self::MembershipUnavailable => "membership_unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostDeferRequestStage {
    #[serde(rename = "analysis")]
    Analysis,
    #[serde(rename = "navigation")]
    Navigation,
    #[serde(rename = "publication")]
    Publication,
    #[serde(rename = "media")]
    Media,
    #[serde(rename = "carousel")]
    Carousel,
    #[serde(rename = "download")]
    Download,
    #[serde(rename = "ownership")]
    Ownership,
    #[serde(rename = "membership")]
    Membership,
}
impl PostDeferRequestStage {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::Navigation => "navigation",
            Self::Publication => "publication",
            Self::Media => "media",
            Self::Carousel => "carousel",
            Self::Download => "download",
            Self::Ownership => "ownership",
            Self::Membership => "membership",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostDeferResponseState {
    #[serde(rename = "deferred_error")]
    DeferredError,
    #[serde(rename = "ownership_skipped")]
    OwnershipSkipped,
}
impl PostDeferResponseState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DeferredError => "deferred_error",
            Self::OwnershipSkipped => "ownership_skipped",
        }
    }
}
impl Default for PostDeferResponseState {
    fn default() -> Self {
        Self::DeferredError
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostDiscoveryPinState {
    #[serde(rename = "pinned")]
    Pinned,
    #[serde(rename = "unpinned")]
    Unpinned,
    #[serde(rename = "unknown")]
    Unknown,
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
impl PostDiscoveryPinState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostInspectionResponseDateAction {
    #[serde(rename = "process")]
    Process,
    #[serde(rename = "outside_window")]
    OutsideWindow,
    #[serde(rename = "deferred_limit")]
    DeferredLimit,
}
impl PostInspectionResponseDateAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::OutsideWindow => "outside_window",
            Self::DeferredLimit => "deferred_limit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostResumeResponseDateAction {
    #[serde(rename = "process")]
    Process,
    #[serde(rename = "outside_window")]
    OutsideWindow,
    #[serde(rename = "deferred_limit")]
    DeferredLimit,
    #[serde(rename = "deferred_error")]
    DeferredError,
}
impl PostResumeResponseDateAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::OutsideWindow => "outside_window",
            Self::DeferredLimit => "deferred_limit",
            Self::DeferredError => "deferred_error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResumeSlideKind {
    #[serde(rename = "photo")]
    Photo,
    #[serde(rename = "video")]
    Video,
}
impl ResumeSlideKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResumeSlideState {
    #[serde(rename = "staged")]
    Staged,
    #[serde(rename = "processing")]
    Processing,
    #[serde(rename = "publishing")]
    Publishing,
    #[serde(rename = "retained")]
    Retained,
    #[serde(rename = "filtered")]
    Filtered,
    #[serde(rename = "skipped_video")]
    SkippedVideo,
    #[serde(rename = "redeclare")]
    Redeclare,
}
impl ResumeSlideState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Processing => "processing",
            Self::Publishing => "publishing",
            Self::Retained => "retained",
            Self::Filtered => "filtered",
            Self::SkippedVideo => "skipped_video",
            Self::Redeclare => "redeclare",
        }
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
fn default_discoveryresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryResponse {
    pub accepted: Vec<AcceptedPost>,
    #[serde(default = "default_discoveryresponse_duplicate")]
    pub duplicate: bool,
    pub scan_state: DiscoveryResponseScanState,
}
impl Validate for DiscoveryResponse {
    const NAME: &'static str = "DiscoveryResponse";
}
fn default_discoveryscan_final_batch() -> bool {
    false
}
fn default_discoveryscan_pass_number() -> i64 {
    1
}
fn default_discoveryscan_reached_end() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryScan {
    pub batch_sequence: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_incomplete: Option<bool>,
    #[serde(default = "default_discoveryscan_final_batch")]
    pub final_batch: bool,
    pub mode: DiscoveryScanMode,
    #[serde(default = "default_discoveryscan_pass_number")]
    pub pass_number: i64,
    #[serde(default = "default_discoveryscan_reached_end")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostSkipResponseState {
    #[serde(rename = "acquisition_skipped")]
    AcquisitionSkipped,
}
impl Validate for PostSkipResponse {
    const NAME: &'static str = "PostSkipResponse";
}
fn default_postdeferresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDeferResponse {
    #[serde(default = "default_postdeferresponse_duplicate")]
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
fn default_postinspectionresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostInspectionResponse {
    pub date_action: PostInspectionResponseDateAction,
    #[serde(default = "default_postinspectionresponse_duplicate")]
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
fn default_postresumeresponse_duplicate() -> bool {
    false
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostResumeResponse {
    pub carousel_complete: bool,
    pub date_action: PostResumeResponseDateAction,
    #[serde(default = "default_postresumeresponse_duplicate")]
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
    pub kind: crate::media::AssetKind,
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

impl std::str::FromStr for AcceptedPostDisposition {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "new" => Ok(Self::New),
            "known_pending" => Ok(Self::KnownPending),
            "known_terminal" => Ok(Self::KnownTerminal),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for DiscoveryResponseScanState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "accepting" => Ok(Self::Accepting),
            "reload_required" => Ok(Self::ReloadRequired),
            "closed" => Ok(Self::Closed),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for DiscoveryScanMode {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "bootstrap" => Ok(Self::Bootstrap),
            "head" => Ok(Self::Head),
            "full_rescan" => Ok(Self::FullRescan),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostDeferRequestReason {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "analysis_failed" => Ok(Self::AnalysisFailed),
            "navigation_failed" => Ok(Self::NavigationFailed),
            "publication_unavailable" => Ok(Self::PublicationUnavailable),
            "media_unavailable" => Ok(Self::MediaUnavailable),
            "carousel_incomplete" => Ok(Self::CarouselIncomplete),
            "download_failed" => Ok(Self::DownloadFailed),
            "ownership_unverified" => Ok(Self::OwnershipUnverified),
            "membership_unverified" => Ok(Self::MembershipUnverified),
            "membership_unavailable" => Ok(Self::MembershipUnavailable),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostDeferRequestStage {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "analysis" => Ok(Self::Analysis),
            "navigation" => Ok(Self::Navigation),
            "publication" => Ok(Self::Publication),
            "media" => Ok(Self::Media),
            "carousel" => Ok(Self::Carousel),
            "download" => Ok(Self::Download),
            "ownership" => Ok(Self::Ownership),
            "membership" => Ok(Self::Membership),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostDeferResponseState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "deferred_error" => Ok(Self::DeferredError),
            "ownership_skipped" => Ok(Self::OwnershipSkipped),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostDiscoveryPinState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "pinned" => Ok(Self::Pinned),
            "unpinned" => Ok(Self::Unpinned),
            "unknown" => Ok(Self::Unknown),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostInspectionResponseDateAction {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "process" => Ok(Self::Process),
            "outside_window" => Ok(Self::OutsideWindow),
            "deferred_limit" => Ok(Self::DeferredLimit),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for PostResumeResponseDateAction {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "process" => Ok(Self::Process),
            "outside_window" => Ok(Self::OutsideWindow),
            "deferred_limit" => Ok(Self::DeferredLimit),
            "deferred_error" => Ok(Self::DeferredError),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ResumeSlideKind {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "photo" => Ok(Self::Photo),
            "video" => Ok(Self::Video),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}

impl std::str::FromStr for ResumeSlideState {
    type Err = crate::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "staged" => Ok(Self::Staged),
            "processing" => Ok(Self::Processing),
            "publishing" => Ok(Self::Publishing),
            "retained" => Ok(Self::Retained),
            "filtered" => Ok(Self::Filtered),
            "skipped_video" => Ok(Self::SkippedVideo),
            "redeclare" => Ok(Self::Redeclare),
            _ => Err(crate::Error::invalid("Invalid contract enum value.")),
        }
    }
}
