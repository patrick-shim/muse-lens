//! Browser observations and narrow exact-route mutation algorithms.
pub mod discovery;
pub mod scripts;
pub mod settings;
pub mod workflow;
use crate::wake::Instant;
use crate::{
    error::{Error, GridRouteRefusal, Kind, LocalOperation, RateLimitSource, Result},
    lease::Cancellation,
    pacing::{Action, FREE_SCROLLS, LIST_POLL, Permit},
    pipe::NativePipe,
    strict_json,
};
use muselens_core::contracts::discovery::MembershipState;
use muselens_core::situations::News;
use serde_json::{Value, json};
use settings::Settings;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Clone)]
pub struct Grid {
    pub observations: Vec<Observation>,
    pub unresolved_members: Vec<Observation>,
    pub coverage_incomplete: bool,
    pub profile_post_count: Option<u64>,
    pub height: f64,
    pub scroll: f64,
    pub viewport: f64,
    pub max_scroll: f64,
    pub bottom: bool,
    membership_candidates: Vec<(String, Value)>,
    membership_candidates_capped: bool,
}
#[derive(Clone)]
pub struct Observation {
    pub shortcode: String,
    pub pin_state: String,
    pub position: i64,
    pub membership_state: MembershipState,
}
#[derive(Clone)]
pub struct Media {
    pub kind: String,
    pub signature: String,
    pub next: bool,
    pub url: Option<String>,
}
struct GridPositionHint {
    generation: u64,
    profile: String,
    scroll: f64,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum GridMotion {
    Discovery,
    Search,
    RestorePosition,
    RecheckPosition,
}
struct ObservedProfileCount {
    profile: String,
    total: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PostEntry {
    ProfileLink,
    WorklistCanonical,
    OwnershipSkipped,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OwnershipCheck {
    Owned,
    OwnerUnverified,
    OwnerMissing,
    PossibleCollaborator,
    Unavailable,
}

#[derive(Debug, Eq, PartialEq)]
enum MembershipCheck {
    Ignored(&'static str),
    Refused(&'static str),
}
impl MembershipCheck {
    fn reply(value: &str) -> Result<Self> {
        Ok(match value {
            "membership_unverified" => Self::Ignored("membership_unverified"),
            "membership_unavailable" => Self::Ignored("membership_unavailable"),
            "membership_refusal_authentication" => Self::Refused("authentication"),
            "membership_refusal_missing" | "owner_missing" => Self::Refused("missing"),
            "membership_refusal_missing_main" => Self::Refused("membership_main_missing"),
            "membership_refusal_missing_metadata" => Self::Refused("membership_metadata_missing"),
            "membership_refusal_missing_exact_marker" => Self::Refused("membership_marker_missing"),
            "membership_refusal_generic_error_surface" => Self::Refused("membership_error_surface"),
            "membership_refusal_ambiguous" => Self::Refused("ambiguous"),
            "membership_refusal_busy" => Self::Refused("busy"),
            "membership_refusal_not_visible" => Self::Refused("not_visible"),
            "membership_refusal_scope_mismatch" | "ownership_document_unavailable" => {
                Self::Refused("scope_mismatch")
            }
            "membership_refusal_context_changed" => Self::Refused("context_changed"),
            "unavailable" => Self::Refused("unavailable"),
            "wrong_page" => Self::Refused("wrong_page"),
            "login" => return Err(Error::new(Kind::Login)),
            "challenge" | "restricted" => return Err(Error::new(Kind::Restriction)),
            _ => return Err(Error::new(Kind::Protocol)),
        })
    }
}

#[derive(Default)]
struct FirstMembershipRefusal(Option<&'static str>);
impl FirstMembershipRefusal {
    fn observe(&mut self, reason: &'static str) -> Option<&'static str> {
        if self.0.is_some() {
            return None;
        }
        self.0 = Some(reason);
        Some(reason)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ShortProfileCheck {
    Entered,
    NoProof,
    Inconclusive,
}

struct PostProvenance {
    shortcode: String,
    profile: String,
    generation: u64,
    entry: PostEntry,
    profile_click_acknowledged: bool,
    association_capture_pending: bool,
    association: Option<PostAssociation>,
}
/// Same-visit evidence only: this never enters a journal or a server request.
#[derive(serde::Serialize)]
struct PostAssociation {
    v: u8,
    profile: String,
    shortcode: String,
    original_author: String,
    published_at_utc: String,
}
impl PostAssociation {
    fn validate(&self, profile: &str, shortcode: &str) -> Result<()> {
        let canonical = |name: &str| {
            muselens_core::profiles::normalize_username(name).is_ok_and(|value| value == name)
        };
        let instant = chrono::DateTime::parse_from_rfc3339(&self.published_at_utc)
            .map_err(|_| Error::new(Kind::Protocol))?;
        if self.v != 1
            || !canonical(&self.profile)
            || !canonical(&self.original_author)
            || self.original_author == self.profile
            || self.shortcode.is_empty()
            || self.shortcode.len() > 64
            || !self
                .shortcode
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            || self.published_at_utc.len() != 24
            || instant
                .with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                != self.published_at_utc
        {
            return Err(Error::new(Kind::Protocol));
        }
        if self.profile != profile || self.shortcode != shortcode {
            return Err(Error::new(Kind::Validation));
        }
        Ok(())
    }

    fn verify_publication(&self, publication: &str) -> Result<()> {
        let parse = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value).map_err(|_| Error::new(Kind::Protocol))
        };
        if parse(&self.published_at_utc)? != parse(publication)? {
            return Err(Error::new(Kind::Validation));
        }
        Ok(())
    }
}

fn parse_post_association(
    raw: &str,
    profile: &str,
    shortcode: &str,
    publication: &str,
) -> Result<Option<PostAssociation>> {
    let association = parse_association_tuple(raw, profile, shortcode)?;
    if let Some(association) = &association {
        association.verify_publication(publication)?;
    }
    Ok(association)
}

fn parse_association_tuple(
    raw: &str,
    profile: &str,
    shortcode: &str,
) -> Result<Option<PostAssociation>> {
    let value = strict_json::parse(raw.as_bytes(), 1024)?;
    parse_association_value(&value, profile, shortcode)
}

fn parse_association_value(
    value: &Value,
    profile: &str,
    shortcode: &str,
) -> Result<Option<PostAssociation>> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    match value["kind"].as_str() {
        Some("missing" | "wrong_page") if object.len() == 1 => {
            if value["kind"] == "wrong_page" {
                Err(Error::new(Kind::Validation))
            } else {
                Ok(None)
            }
        }
        Some("association") if object.len() == 2 => {
            let fields = value["association"]
                .as_object()
                .filter(|fields| fields.len() == 5)
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let field = |key: &str| -> Result<String> {
                fields
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| Error::new(Kind::Protocol))
            };
            if fields.get("v").and_then(Value::as_u64) != Some(1) {
                return Err(Error::new(Kind::Protocol));
            }
            let association = PostAssociation {
                v: 1,
                profile: field("profile")?,
                shortcode: field("shortcode")?,
                original_author: field("original_author")?,
                published_at_utc: field("published_at_utc")?,
            };
            association.validate(profile, shortcode)?;
            Ok(Some(association))
        }
        _ => Err(Error::new(Kind::Protocol)),
    }
}

const RESOLVER_REFUSAL_STAGES: &[&str] = &[
    "route_invalid",
    "selected_invalid",
    "preflight_blocked",
    "preflight_scope",
    "preflight_error",
    "summary_refused",
    "summary_route_changed",
    "summary_hit_failed",
    "summary_read_error",
    "summary_click_error",
    "open_route_changed",
    "open_article_detached",
    "open_dialog_detached",
    "popup_lost",
    "popup_replaced",
    "popup_not_recognized",
    "popup_read_error",
    "preclose_deadline",
    "preclose_article_detached",
    "preclose_dialog_detached",
    "preclose_article_moved",
    "preclose_popup_lost",
    "preclose_popup_replaced",
    "preclose_blocked",
    "close_refused",
    "close_read_error",
    "close_click_error",
    "close_route_changed",
    "close_article_detached",
    "close_dialog_detached",
    "participants_refused",
    "after_close_blocked",
    "after_close_scope",
    "after_close_summary",
    "after_close_deadline",
    "after_close_read_error",
];

fn collaborator_resolver_reply(raw: &str) -> Result<(Value, Option<Value>)> {
    let mut value = strict_json::parse(raw.as_bytes(), 1024)?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    // Only this resolver accepts the optional observation. Removing it cannot
    // grant authority or relax validation of any other field in the reply.
    let diagnostics = object.remove("diagnostics");
    let facts = (|| {
        if object.len() != 1
            || !matches!(object.get("kind")?.as_str(), Some("missing" | "wrong_page"))
        {
            return None;
        }
        let diagnostic = diagnostics.as_ref()?.as_object()?;
        if diagnostic.len() != 2 {
            return None;
        }
        let stage = diagnostic.get("stage")?.as_str()?;
        let stage = RESOLVER_REFUSAL_STAGES
            .iter()
            .copied()
            .find(|known| *known == stage)?;
        let popup = diagnostic.get("popup")?.as_u64()?;
        if !matches!(popup, 0 | 1 | 2 | 4 | 5 | 6 | 7 | 8 | 99) {
            return None;
        }
        Some(json!({"phase":"publication","resolver_stage":stage,"resolver_popup_code":popup}))
    })();
    Ok((value, facts))
}

const MAX_POST_GRID_HINTS: usize = 4096;
pub struct Browser {
    pub pipe: Arc<NativePipe>,
    pub settings: Settings,
    generation: u64,
    closed: bool,
    provenance: Option<PostProvenance>,
    grid_position: Option<GridPositionHint>,
    post_grid_positions: BTreeMap<String, GridPositionHint>,
    post_grid_position_order: VecDeque<String>,
    observed_profile_count: Option<ObservedProfileCount>,
    grid_membership_diagnostics: BTreeMap<&'static str, u64>,
    pauses: u32,
    review_pauses: Duration,
    pacing_nanoseconds: AtomicU64,
    /// Scrolls down the list since its last rest.
    list_scrolls: u32,
    /// The height of the list at its last counted scroll, and the scrolls since then.
    list_counted: (f64, u32),
    permit: Mutex<Option<(Action, Permit)>>,
    load: Mutex<Option<Load>>,
    retained_document_available: AtomicBool,
    unhealthy: bool,
    cancellation: Cancellation,
}

/// Only operator review and intentional safety pacing extend readiness.
/// Requests, observations and ordinary work still consume their original budget.
struct DwellDeadline {
    end: Instant,
    pacing_mark: Duration,
}
struct ReadinessDeadline {
    end: Instant,
    pause_mark: Duration,
}
impl ReadinessDeadline {
    fn new(seconds: f64, pause_mark: Duration) -> Self {
        Self {
            end: Instant::now() + Duration::from_secs_f64(seconds),
            pause_mark,
        }
    }
    fn expired(&mut self, pauses: Duration) -> bool {
        self.remaining(pauses).is_zero()
    }
    fn remaining(&mut self, pauses: Duration) -> Duration {
        self.end += pauses.saturating_sub(self.pause_mark);
        self.pause_mark = pauses;
        self.end.saturating_duration_since(Instant::now())
    }
}

fn grid_loading_reason(value: &Value) -> &'static str {
    match value["reason"].as_str() {
        Some("missing_grid_root") => "missing_grid_root",
        Some("missing_visible_main") => "missing_visible_main",
        Some("missing_profile_owner") => "missing_profile_owner",
        Some("missing_scrolling_element") => "missing_scrolling_element",
        Some("invalid_scroll_geometry") => "invalid_scroll_geometry",
        Some("dom_inspection_error") => "dom_inspection_error",
        _ => "unclassified_readiness",
    }
}

fn grid_dispatch_reason(value: &str) -> &'static str {
    match value {
        "loading" => "loading",
        "wrong_page" => "wrong_page",
        _ => "unclassified_reply",
    }
}

fn grid_diagnostic_number(value: f64) -> String {
    if value.is_finite() && (0.0..=1e12).contains(&value) {
        (value.round() as u64).to_string()
    } else {
        "unknown".to_owned()
    }
}

const MEMBERSHIP_CANDIDATE_REASONS: &[&str] = &[
    "wrapper_grid",
    "wrapper_path",
    "wrapper_depth",
    "row_structure",
    "tile_cell",
    "tile_anchor",
    "tile_action",
    "tile_image_count",
    "tile_image_ready",
    "tile_geometry",
    "row_identity",
    "row_geometry",
    "row_spacing",
    "admitted",
    "foreign_reel_route",
    "foreign_tv_route",
];
const MAX_GRID_MEMBERSHIP_CANDIDATES: usize = 32;

fn membership_diagnostics(value: &Value) -> BTreeMap<&'static str, u64> {
    const FACTORY_REASONS: [&str; 6] = [
        "factory_header",
        "factory_composite",
        "factory_tabs_collection",
        "factory_selected",
        "factory_selected_route",
        "candidate_collection",
    ];
    const FACTS: [&str; 11] = [
        "header_parts",
        "first_is_header",
        "third_is_hr",
        "tab_children",
        "first_is_tablist",
        "second_is_tabpanel",
        "panel_children",
        "panel_has_text",
        "root_tablists",
        "selected_count",
        "foreign_candidates",
    ];
    const FLAGS: [&str; 5] = [
        "first_is_header",
        "third_is_hr",
        "first_is_tablist",
        "second_is_tabpanel",
        "panel_has_text",
    ];
    let Some(object) = value.as_object().filter(|object| {
        object.len() <= FACTORY_REASONS.len() + MEMBERSHIP_CANDIDATE_REASONS.len() + FACTS.len()
    }) else {
        return BTreeMap::new();
    };
    object
        .iter()
        .filter_map(|(reason, count)| {
            let reason = FACTORY_REASONS
                .iter()
                .chain(MEMBERSHIP_CANDIDATE_REASONS.iter())
                .chain(FACTS.iter())
                .copied()
                .find(|known| *known == reason)?;
            let count = count.as_u64().filter(|count| {
                *count <= 10000
                    && (*count > 0 || FACTS.contains(&reason))
                    && (!FLAGS.contains(&reason) || *count <= 1)
            })?;
            Some((reason, count))
        })
        .collect()
}

fn membership_candidate(value: &Value) -> Option<(String, Value)> {
    let fields = value
        .as_array()
        .filter(|fields| matches!(fields.len(), 9 | 10))?;
    let shortcode = fields[0].as_str().filter(|code| {
        !code.is_empty()
            && code.len() <= 64
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    })?;
    let reason = fields[1]
        .as_str()
        .filter(|reason| *reason != "admitted" && MEMBERSHIP_CANDIDATE_REASONS.contains(reason))?;
    let mut facts = json!({"reason":reason});
    for (index, key, minimum, maximum, detail_reason) in [
        (2, "wrapper_depth", 1, 8, "wrapper_path"),
        (3, "wrapper_children", 0, 4097, "wrapper_path"),
        (5, "candidate_slot", 0, 2, "tile_image_count"),
        (6, "failing_slot", 0, 2, "tile_image_count"),
        (7, "image_count", 0, 64, "tile_image_count"),
        (8, "rendered_image_count", 0, 64, "tile_image_count"),
    ] {
        if fields[index].is_null() {
            continue;
        }
        let number = fields[index].as_u64().filter(|number| {
            (reason == detail_reason || (matches!(index, 5 | 6) && reason == "tile_geometry"))
                && (minimum..=maximum).contains(number)
        })?;
        facts[key] = json!(number);
    }
    if !fields[4].is_null() {
        let kind = fields[4].as_str().filter(|kind| {
            reason == "wrapper_path"
                && matches!(
                    *kind,
                    "none"
                        | "empty_div"
                        | "structural_div"
                        | "other"
                        | "mixed"
                        | "capped"
                        | "missing_parent"
                        | "outside_collection"
                        | "nonstructural_parent"
                        | "wrong_first_child"
                )
        })?;
        facts["sibling_kind"] = json!(kind);
    }
    if let Some(details) = fields.get(9).filter(|value| !value.is_null()) {
        let details = details.as_object()?;
        let mut bounds = BTreeMap::from([("detail_capped", (0, 1))]);
        match reason {
            "tile_geometry" => {
                bounds.extend([
                    ("geometry_mask", (0, 1023)),
                    ("anchor_width", (0, 1_000_000_000)),
                    ("anchor_height", (0, 1_000_000_000)),
                ]);
                for key in [
                    "image_left_delta",
                    "image_top_delta",
                    "image_right_delta",
                    "image_bottom_delta",
                    "cell_left_delta",
                    "cell_top_delta",
                    "cell_right_delta",
                    "cell_bottom_delta",
                ] {
                    bounds.insert(key, (-1_000_000_000, 1_000_000_000));
                }
            }
            "wrapper_path" => {
                bounds.extend([("held_index", (0, 4096)), ("sibling_index", (0, 4096))]);
                for key in [
                    "sibling_children",
                    "sibling_links",
                    "sibling_post_links",
                    "sibling_actions",
                    "sibling_semantics",
                ] {
                    bounds.insert(key, (0, 4097));
                }
                for key in [
                    "held_left_delta",
                    "held_top_delta",
                    "held_right_delta",
                    "held_bottom_delta",
                    "sibling_left_delta",
                    "sibling_top_delta",
                    "sibling_right_delta",
                    "sibling_bottom_delta",
                ] {
                    bounds.insert(key, (-1_000_000_000, 1_000_000_000));
                }
            }
            _ => return None,
        }
        if details.len() != bounds.len() {
            return None;
        }
        for (key, (minimum, maximum)) in bounds {
            let number = details
                .get(key)?
                .as_i64()
                .filter(|n| (minimum..=maximum).contains(n))?;
            facts[key] = json!(number);
        }
    }
    Some((shortcode.to_owned(), facts))
}

fn media_loading_reason(value: &Value) -> &'static str {
    match value["reason"].as_str() {
        Some("native_media_unavailable") => "native_media_unavailable",
        Some("missing_post_owner") => "missing_post_owner",
        Some("ambiguous_active_media") => "ambiguous_active_media",
        Some("ambiguous_controls") => "ambiguous_controls",
        Some("carousel_control_not_visible") => "carousel_control_not_visible",
        Some("missing_media_identity") => "missing_media_identity",
        Some("missing_photo_url") => "missing_photo_url",
        _ => "unclassified_loading",
    }
}

const MEDIA_FAILURE_REASONS: &[&str] = &[
    "unclassified",
    "challenge",
    "login_required",
    "restricted",
    "association_invalid",
    "post_dialog_not_unique",
    "dialog_obscured",
    "article_not_unique",
    "scope_offscreen",
    "owner_conflict",
    "route_owner_conflict",
    "media_ambiguous",
    "media_not_ready",
    "linked_thumbnail",
    "split_timed_owner_missing",
    "split_inspection_limit",
    "split_metadata_missing",
    "split_owner_row",
    "split_post_conflict",
    "split_card",
    "split_card_not_unique",
    "main_not_unique",
    "scope_inspection_limit",
    "scope_owner_missing",
    "scope_owner_conflict",
    "scope_owner_header",
    "scope_not_unique",
    "scope_foreign_article",
    "scope_foreign_post",
];

/// Independent entry uses these refusals to admit either preparation or a
/// profile fallback, so malformed optional diagnostics cannot be ignored here.
fn validate_independent_refusal(value: &Value) -> Result<()> {
    let fields = value
        .as_object()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if value["kind"] == "wrong_page" {
        return if fields.len() == 1 {
            Ok(())
        } else {
            Err(Error::new(Kind::Protocol))
        };
    }
    if value["kind"] != "loading" || media_loading_reason(value) == "unclassified_loading" {
        return Err(Error::new(Kind::Protocol));
    }
    if value["reason"] != "native_media_unavailable" {
        return if fields.len() == 2 {
            Ok(())
        } else {
            Err(Error::new(Kind::Protocol))
        };
    }
    if fields.len() != 3 {
        return Err(Error::new(Kind::Protocol));
    }
    let diagnostic = value["diagnostic"]
        .as_object()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if !matches!(
        value["diagnostic"]["stage"].as_str(),
        Some("blocking_surface" | "active_scope" | "media_cardinality")
    ) || !value["diagnostic"]["reason"]
        .as_str()
        .is_some_and(|reason| MEDIA_FAILURE_REASONS.contains(&reason))
        || diagnostic.keys().any(|key| {
            !matches!(
                key.as_str(),
                "stage" | "reason" | "scope" | "mediaCount" | "scrollY" | "viewportHeight"
            )
        })
        || diagnostic
            .get("scope")
            .is_some_and(|v| v != "split_media_pane")
        || diagnostic
            .get("mediaCount")
            .is_some_and(|v| v.as_u64().is_none_or(|count| count > 10000))
        || diagnostic.get("scrollY").is_some_and(|v| {
            v.as_i64()
                .is_none_or(|scroll| !(-1_000_000_000..=1_000_000_000).contains(&scroll))
        })
        || diagnostic
            .get("viewportHeight")
            .is_some_and(|v| v.as_u64().is_none_or(|height| height > 1_000_000_000))
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(())
}

/// These observations grant no owner authority. A genuine profile visit may
/// establish the missing association; contradictory route/permalink evidence may not.
fn independent_owner_unavailable(value: &Value) -> bool {
    value["kind"] == "loading"
        && (value["reason"] == "missing_post_owner"
            || (value["reason"] == "native_media_unavailable"
                && value["diagnostic"]["stage"] == "active_scope"
                && matches!(
                    value["diagnostic"]["reason"].as_str(),
                    Some(
                        "owner_conflict"
                            | "split_owner_row"
                            | "scope_owner_missing"
                            | "scope_owner_header"
                            | "split_timed_owner_missing"
                    )
                )))
}

fn independent_owner_rejection(value: &Value) -> Option<Kind> {
    if value["kind"] != "loading" || value["reason"] != "native_media_unavailable" {
        return None;
    }
    match value["diagnostic"]["reason"].as_str() {
        Some("login_required") => Some(Kind::Login),
        Some("challenge" | "restricted") => Some(Kind::Restriction),
        Some(
            "association_invalid"
            | "post_dialog_not_unique"
            | "article_not_unique"
            | "route_owner_conflict"
            | "scope_owner_conflict"
            | "scope_not_unique"
            | "scope_foreign_article"
            | "scope_foreign_post"
            | "split_post_conflict",
        ) => Some(Kind::Validation),
        _ => None,
    }
}

fn media_failure_diagnostic(value: &Value) -> Option<String> {
    if value["kind"] != "loading" || value["reason"] != "native_media_unavailable" {
        return None;
    }
    let diagnostic = value.get("diagnostic")?.as_object()?;
    let stage = match diagnostic.get("stage")?.as_str()? {
        "blocking_surface" => "blocking_surface",
        "active_scope" => "active_scope",
        "media_cardinality" => "media_cardinality",
        _ => return None,
    };
    let reason = diagnostic
        .get("reason")
        .and_then(Value::as_str)
        .and_then(|reason| {
            MEDIA_FAILURE_REASONS
                .iter()
                .copied()
                .find(|known| *known == reason)
        })
        .unwrap_or("unclassified");
    let mut fields = vec![
        format!("diagnostic_stage={stage}"),
        format!("diagnostic_reason={reason}"),
    ];
    if diagnostic.get("scope").and_then(Value::as_str) == Some("split_media_pane") {
        fields.push("scope=split_media_pane".to_owned());
    }
    if let Some(count) = diagnostic
        .get("mediaCount")
        .and_then(Value::as_u64)
        .filter(|count| *count <= 10000)
    {
        fields.push(format!("media_count={count}"));
    }
    if let Some(scroll) = diagnostic
        .get("scrollY")
        .and_then(Value::as_i64)
        .filter(|scroll| (-1_000_000_000..=1_000_000_000).contains(scroll))
    {
        fields.push(format!("scroll_y={scroll}"));
    }
    if let Some(height) = diagnostic
        .get("viewportHeight")
        .and_then(Value::as_u64)
        .filter(|height| *height <= 1_000_000_000)
    {
        fields.push(format!("viewport_height={height}"));
    }
    Some(fields.join("; "))
}

fn anchor_refusal_reason(value: &str) -> &'static str {
    match value {
        "wrong_page" => "wrong_page",
        "ambiguous" => "ambiguous",
        "not_visible" => "not_visible",
        _ => "unclassified",
    }
}

/// A page that Instagram has not answered yet.
#[derive(Clone, Copy)]
struct Load {
    started: Instant,
    /// The pauses before it, which are not Instagram's time.
    pauses: Duration,
    /// Has its own HTTP answer, unlike a page that the open one shows by itself.
    document: bool,
}
/// How a page came, for the shared pace.
enum Loaded {
    Ready(Instant),
    Blank,
    /// Not ready in time.
    Late,
    /// Seen only after the app's own wait, so its time says nothing.
    Unmeasured,
}
enum NavigationObservation {
    Ready,
    Empty,
    TimedOut { route_matches: bool },
}
#[derive(Clone, Copy)]
enum WorklistReadPhase {
    PreEntryStatus,
    NavigationReadiness,
}
impl WorklistReadPhase {
    fn label(self) -> &'static str {
        match self {
            Self::PreEntryStatus => "pre_entry_status",
            Self::NavigationReadiness => "navigation_readiness",
        }
    }
}

enum PreparationDiagnostic {
    Missing,
    Ambiguous,
    NotVisible,
    UnknownAcknowledgement,
}
impl PreparationDiagnostic {
    fn message(self) -> &'static str {
        match self {
            Self::Missing => {
                "Browser preparation outcome: missing; continuing fresh reads without another activation."
            }
            Self::Ambiguous => {
                "Browser preparation outcome: ambiguous; continuing fresh reads without another activation."
            }
            Self::NotVisible => {
                "Browser preparation outcome: not_visible; continuing fresh reads without another activation."
            }
            Self::UnknownAcknowledgement => {
                "Browser preparation outcome: unknown_acknowledgement; reconciling by fresh reads without another activation."
            }
        }
    }
}

impl Browser {
    pub async fn begin(
        pipe: Arc<NativePipe>,
        settings: Settings,
        cancellation: Cancellation,
    ) -> Result<Self> {
        let generation = pipe.next_generation();
        let b = Self {
            pipe,
            settings,
            generation,
            closed: false,
            provenance: None,
            grid_position: None,
            post_grid_positions: BTreeMap::new(),
            post_grid_position_order: VecDeque::new(),
            observed_profile_count: None,
            grid_membership_diagnostics: BTreeMap::new(),
            pauses: 0,
            review_pauses: Duration::ZERO,
            pacing_nanoseconds: AtomicU64::new(0),
            list_scrolls: 0,
            list_counted: (0.0, 0),
            permit: Mutex::new(None),
            load: Mutex::new(None),
            retained_document_available: AtomicBool::new(true),
            unhealthy: false,
            cancellation,
        };
        b.expect("begin", json!({"profile":b.settings.profile}), "ready")
            .await?;
        Ok(b)
    }
    pub async fn command(&self, op: &str, args: Value) -> Result<String> {
        self.cancellation.check()?;
        if self.closed {
            return Err(Error::new(Kind::Pipe));
        }
        if self.unhealthy && !matches!(op, "close" | "replace") {
            return Err(Error::new(Kind::EmptyDocument));
        }
        if !matches!(op, "begin" | "close")
            && (op != "evaluate" || args["script"] != scripts::STATUS)
        {
            // A retained document belongs only to the invocation's initial
            // status reads, never to an already attempted browser operation.
            self.retained_document_available
                .store(false, Ordering::Relaxed);
        }
        if matches!(op, "navigate" | "reload") {
            // Everything but a post is the profile, whose list has limits of its own.
            let post = args["url"].as_str().is_none_or(|url| url.contains("/p/"));
            let action = if post {
                Action::Navigation
            } else {
                Action::Profile
            };
            self.action_pause(action).await?;
            self.admit(action).await?;
            self.begin_load(true);
        }
        self.pipe
            .request(
                self.generation,
                op,
                args,
                self.settings.automation.clamp(0.1, 600.0),
            )
            .await
    }
    async fn expect(&self, op: &str, args: Value, expected: &str) -> Result<()> {
        if self.command(op, args).await? != expected {
            return Err(Error::new(Kind::Pipe));
        }
        Ok(())
    }
    pub async fn evaluate(&self, script: &str) -> Result<String> {
        if script.trim().is_empty() {
            return Err(Error::new(Kind::Protocol));
        }
        self.command("evaluate", json!({"script":script})).await
    }
    /// Every script that opens a page, scrolls or changes a slide.
    async fn act(&self, action: Action, script: &str) -> Result<String> {
        self.admit(action).await?;
        if action == Action::Navigation {
            self.begin_load(false);
        }
        let reply = self.evaluate(script).await;
        if matches!(&reply, Ok(reply) if !matches!(reply.as_str(), "clicked" | "back_started")) {
            self.take_load();
        }
        reply
    }
    pub async fn json(&self, script: &str) -> Result<Value> {
        strict_json::parse(self.evaluate(script).await?.as_bytes(), 1_048_576)
    }
    pub async fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        // Cleanup retains its acknowledgement even when ordinary browser work was cancelled.
        let result = self
            .pipe
            .request(
                self.generation,
                "close",
                json!({}),
                self.settings.automation.clamp(0.1, 600.0),
            )
            .await
            .and_then(|reply| {
                if reply == "closed" {
                    Ok(())
                } else {
                    Err(Error::new(Kind::Pipe))
                }
            });
        self.closed = true;
        self.provenance = None;
        self.grid_position = None;
        self.post_grid_positions.clear();
        self.post_grid_position_order.clear();
        self.observed_profile_count = None;
        result
    }
    pub async fn replace(&mut self) -> Result<()> {
        let previous = self.generation;
        self.generation = self.pipe.next_generation();
        self.provenance = None;
        self.grid_position = None;
        self.post_grid_positions.clear();
        self.post_grid_position_order.clear();
        self.expect(
            "replace",
            json!({"previous_generation":previous}),
            "replaced",
        )
        .await?;
        self.unhealthy = false;
        Ok(())
    }
    /// Campaign continuation has no post-entry capability yet. Restore only its
    /// selected profile, loading the new view before any evaluation is requested.
    pub async fn replace_and_load_profile(&mut self) -> Result<()> {
        let result = async {
            let expected = canonical_url(
                &format!("https://www.instagram.com/{}/", self.settings.profile),
                false,
            )?;
            if expected.contains("/p/") {
                return Err(Error::new(Kind::Validation));
            }
            self.replace().await?;
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            match self
                .expect("navigate", json!({"url":expected}), "started")
                .await
            {
                Ok(()) => {}
                Err(error) if error.kind == Kind::PipeTimeout => {
                    self.reconcile_navigation(&expected, error.clone()).await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            // This continuation owns one replacement, with no nested retry or
            // replacement budget. The next member retains its own entry guards.
            self.ready(&expected).await?;
            self.remaining_dwell(dwell_end).await
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub fn review_pause_elapsed(&self) -> Duration {
        self.review_pauses
    }
    fn proven_shortcode(&self) -> Option<&str> {
        self.provenance
            .as_ref()
            .filter(|proof| {
                !self.closed
                    && proof.generation == self.generation
                    && proof.profile == self.settings.profile
            })
            .map(|proof| proof.shortcode.as_str())
    }
    fn post_association(&self, shortcode: &str) -> Option<&PostAssociation> {
        (self.profile_link_shortcode() == Some(shortcode))
            .then(|| self.provenance.as_ref()?.association.as_ref())
            .flatten()
    }
    fn profile_link_shortcode(&self) -> Option<&str> {
        self.proven_shortcode().filter(|_| {
            self.provenance
                .as_ref()
                .is_some_and(|proof| proof.entry == PostEntry::ProfileLink)
        })
    }
    fn acknowledged_profile_link(&self, shortcode: &str) -> bool {
        self.profile_link_shortcode() == Some(shortcode)
            && self
                .provenance
                .as_ref()
                .is_some_and(|proof| proof.profile_click_acknowledged)
    }
    fn collaborator_capture_pending(&self, shortcode: &str) -> bool {
        self.acknowledged_profile_link(shortcode)
            && self.provenance.as_ref().is_some_and(|proof| {
                proof.association_capture_pending && proof.association.is_none()
            })
    }
    /// A count is a campaign/profile completeness fact, never navigation or
    /// click authority. Unknown transient reads and same-profile document
    /// replacement do not erase an independently observed count.
    fn known_profile_post_count(&self) -> Option<u64> {
        self.observed_profile_count
            .as_ref()
            .filter(|count| !self.closed && count.profile == self.settings.profile)
            .map(|count| count.total)
    }
    /// A first-seen grid position is only a lookup hint, never post ownership.
    fn remember_grid_positions(&mut self, grid: &Grid) {
        if !grid.scroll.is_finite()
            || !(0.0..=1e12).contains(&grid.scroll)
            || !grid.max_scroll.is_finite()
            || grid.scroll > grid.max_scroll + 1.0
        {
            return;
        }
        for observation in &grid.observations {
            if !self
                .post_grid_positions
                .contains_key(&observation.shortcode)
            {
                self.remember_post_grid_position(&observation.shortcode, grid.scroll);
            }
        }
    }
    fn remember_post_grid_position(&mut self, shortcode: &str, scroll: f64) {
        if self.closed
            || !scroll.is_finite()
            || !(0.0..=1e12).contains(&scroll)
            || shortcode.is_empty()
            || shortcode.len() > 64
            || !shortcode
                .bytes()
                .all(|value| value.is_ascii_alphanumeric() || b"_-".contains(&value))
        {
            return;
        }
        if !self.post_grid_positions.contains_key(shortcode) {
            if self.post_grid_positions.len() == MAX_POST_GRID_HINTS
                && let Some(oldest) = self.post_grid_position_order.pop_front()
            {
                self.post_grid_positions.remove(&oldest);
            }
            self.post_grid_position_order
                .push_back(shortcode.to_owned());
        }
        self.post_grid_positions.insert(
            shortcode.to_owned(),
            GridPositionHint {
                generation: self.generation,
                profile: self.settings.profile.clone(),
                scroll,
            },
        );
    }
    fn forget_post_grid_position(&mut self, shortcode: &str) {
        self.post_grid_positions.remove(shortcode);
        self.post_grid_position_order
            .retain(|value| value != shortcode);
    }
    fn grid_restoration_target(&mut self, shortcode: &str, grid: &Grid) -> Option<f64> {
        if self.grid_position.as_ref().is_some_and(|hint| {
            hint.generation != self.generation
                || hint.profile != self.settings.profile
                || !hint.scroll.is_finite()
                || !(0.0..=1e12).contains(&hint.scroll)
        }) {
            self.grid_position = None;
        }
        if self.post_grid_positions.get(shortcode).is_some_and(|hint| {
            hint.generation != self.generation
                || hint.profile != self.settings.profile
                || !hint.scroll.is_finite()
                || !(0.0..=1e12).contains(&hint.scroll)
        }) {
            self.forget_post_grid_position(shortcode);
        }
        if !grid
            .observations
            .iter()
            .any(|value| value.shortcode == shortcode)
            && let Some(hint) = self.post_grid_positions.get(shortcode)
        {
            // A restored profile may have rehydrated only its first rows. Keep
            // the desired depth; each admitted seek clamps to loaded geometry.
            let target = hint.scroll;
            if (target - grid.scroll).abs() > grid.viewport {
                return Some(target);
            }
        }
        self.grid_position
            .as_ref()
            .map(|hint| hint.scroll)
            .filter(|target| *target > grid.scroll + grid.viewport)
    }
    fn pacing_elapsed(&self) -> Duration {
        Duration::from_nanos(self.pacing_nanoseconds.load(Ordering::Relaxed))
    }
    fn budget_pauses(&self) -> Duration {
        self.review_pauses.saturating_add(self.pacing_elapsed())
    }
    /// The time before an action, and then its permit. All of it is outside the budgets
    /// of the browser work.
    async fn action_pause(&self, action: Action) -> Result<Duration> {
        self.cancellation.check()?;
        let duration = self
            .settings
            .action_pacing
            .announce(Some(&self.pipe), action)
            .await?;
        self.pause_for(action, duration).await
    }
    async fn pause_for(&self, action: Action, duration: Duration) -> Result<Duration> {
        if duration.is_zero() && self.settings.action_pacing.pace().is_none() {
            return Ok(Duration::ZERO);
        }
        self.paused(async {
            if !duration.is_zero() {
                self.wait(duration.as_secs_f64()).await?;
            }
            self.ask(action).await
        })
        .await
    }
    async fn paused(&self, work: impl Future<Output = Result<()>>) -> Result<Duration> {
        let started = Instant::now();
        let result = work.await;
        let elapsed = started.elapsed();
        let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        let _ =
            self.pacing_nanoseconds
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    Some(value.saturating_add(nanos))
                });
        result?;
        Ok(elapsed)
    }
    async fn ask(&self, action: Action) -> Result<()> {
        let permit = self
            .settings
            .action_pacing
            .permit(action, &self.cancellation)
            .await?;
        if let Ok(mut current) = self.permit.lock() {
            *current = Some((action, permit));
        }
        Ok(())
    }
    fn permitted(&self, action: Action) -> bool {
        match action {
            Action::Navigation | Action::Profile | Action::Scroll => {
                self.permit.lock().is_ok_and(|current| {
                    current.is_some_and(|(kind, permit)| kind == action && permit.valid())
                })
            }
            Action::Carousel | Action::LoadedPosts | Action::Photo => {
                self.settings.action_pacing.at_work()
            }
        }
    }
    /// The last thing before an action. A permit that was used or is over is asked for
    /// again, so no action starts without one.
    async fn admit(&self, action: Action) -> Result<()> {
        if self.settings.action_pacing.pace().is_some() {
            while !self.permitted(action) {
                self.paused(self.ask(action)).await?;
            }
        }
        if let Ok(mut current) = self.permit.lock() {
            *current = None;
        }
        #[cfg(all(test, unix))]
        if action == Action::LoadedPosts {
            crate::pace::tests::lend();
        }
        Ok(())
    }
    fn begin_load(&self, document: bool) {
        if let Ok(mut load) = self.load.lock() {
            *load = Some(Load {
                started: Instant::now(),
                pauses: self.budget_pauses(),
                document,
            });
        }
    }
    fn take_load(&self) -> Option<Load> {
        self.load.lock().ok()?.take()
    }
    /// Tell the shared pace how quickly Instagram answered. A page without any answer is a
    /// lost network and no sign.
    async fn finish_load(&self, loaded: Loaded) {
        let (Some(load), Some(pace)) = (self.take_load(), self.settings.action_pacing.pace())
        else {
            return;
        };
        let end = match loaded {
            Loaded::Ready(end) => end,
            _ => Instant::now(),
        };
        let time = end
            .saturating_duration_since(load.started)
            .saturating_sub(self.budget_pauses().saturating_sub(load.pauses));
        let answer = if load.document {
            let status = self
                .evaluate(scripts::DOCUMENT_STATUS)
                .await
                .ok()
                .and_then(|status| status.parse::<u16>().ok())
                .unwrap_or(0);
            match (loaded, status) {
                // A post that is gone is no sign, and a 429 has its own message.
                (_, 404 | 410 | 429) => return,
                (_, 400..) => None,
                (Loaded::Unmeasured, _) => return,
                (Loaded::Ready(_), _) => Some(time),
                (_, 0) => return,
                (Loaded::Blank, _) => None,
                (Loaded::Late, _) => Some(time),
            }
        } else if matches!(loaded, Loaded::Ready(_)) {
            Some(time)
        } else {
            return;
        };
        pace.page_answered(answer).await;
    }
    fn dwell_deadline(&self, base: f64) -> DwellDeadline {
        DwellDeadline {
            end: Instant::now() + self.dwell_duration(base),
            pacing_mark: self.pacing_elapsed(),
        }
    }
    pub async fn wait(&self, seconds: f64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        loop {
            self.cancellation.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(Duration::from_millis(250))).await;
        }
    }
    pub async fn dwell(&self, base: f64) -> Result<()> {
        self.wait(self.dwell_duration(base).as_secs_f64()).await
    }
    /// The rest after a post, when the pace has one.
    pub async fn rest_after_post(&self) -> Result<()> {
        if self.settings.action_pacing.rests_after_a_post() {
            self.dwell(self.settings.post_delay).await?;
        }
        Ok(())
    }
    fn dwell_duration(&self, base: f64) -> Duration {
        let variation = if self.settings.rhythm == "steady" {
            0.0
        } else {
            (rand::random::<f64>() * 2.0 - 1.0) * self.settings.variation
        };
        let pacing = &self.settings.action_pacing;
        let slower = if pacing.pace().is_some() {
            pacing.factor()
        } else {
            1.0 / self.settings.speed
        };
        Duration::from_secs_f64((base * slower * (1.0 + variation)).max(0.0))
    }
    async fn remaining_dwell(&self, deadline: DwellDeadline) -> Result<()> {
        let end = deadline.end + self.pacing_elapsed().saturating_sub(deadline.pacing_mark);
        self.wait(end.saturating_duration_since(Instant::now()).as_secs_f64())
            .await
    }
    pub async fn status(&mut self) -> Result<Value> {
        self.retained_document_available
            .store(false, Ordering::Relaxed);
        self.status_for_worklist_entry(false).await
    }
    async fn status_for_worklist_entry(
        &mut self,
        mut retained_response_available: bool,
    ) -> Result<Value> {
        loop {
            let v = match self.json(scripts::STATUS).await {
                Ok(value) => value,
                Err(error) => {
                    if error.kind == Kind::Protocol {
                        let _ = self
                            .pipe
                            .event("Browser refusal: status; reason=invalid_json.", true)
                            .await;
                    }
                    return Err(error);
                }
            };
            if let Err(error) = validate_status(&v) {
                let _ = self
                    .pipe
                    .event("Browser refusal: status; reason=invalid_fields.", true)
                    .await;
                return Err(error);
            }
            if let Some(proof) = self.provenance.as_mut()
                && status_route(&v).is_some_and(|route| {
                    route != format!("https://www.instagram.com/p/{}/", proof.shortcode)
                })
            {
                // Definite departure ends this visit's association. Transient
                // empty-route reads during the intentional reload grant no
                // ownership and are still handled by ordinary readiness guards.
                proof.association = None;
                proof.association_capture_pending = false;
            }
            let retained_response = std::mem::take(&mut retained_response_available)
                && v["state"] == "rate_limited"
                && v["reason"] == "rate_limit_response"
                && v["origin"] == "https://www.instagram.com"
                && v["ready"] != "loading"
                && status_route(&v).is_some();
            match v["state"].as_str() {
                Some("ok") => return Ok(v),
                Some("login") => return Err(Error::new(Kind::Login)),
                Some("rate_limited") if retained_response => {
                    // This is only pre-entry navigation permission. It grants
                    // no healthy-page, ownership, slide or acquisition proof.
                    self.pipe.event(
                        "The retained page reports HTTP 429 before this attempt's first navigation. Checking the registered post with one fresh navigation.",
                        false,
                    ).await?;
                    return Ok(v);
                }
                Some("rate_limited") => return Err(browser_rate_limit(&v)),
                Some("challenge")
                    if self.settings.restriction_action == "pause"
                        && self.pauses < self.settings.restriction_max_pauses =>
                {
                    self.pauses += 1;
                    self.pipe.news(News::ReviewAsked,None,"Instagram requires review in the visible browser. Waiting for the configured pause.",true).await?;
                    let started = Instant::now();
                    let result = self.wait(self.settings.restriction_pause).await;
                    self.review_pauses += started.elapsed();
                    result?;
                }
                Some("challenge") => return Err(Error::new(Kind::Restriction)),
                _ => return Err(Error::new(Kind::Protocol)),
            }
        }
    }
    pub async fn navigate(&mut self, url: &str) -> Result<()> {
        let result = async {
            let expected = canonical_url(url, false)?;
            if expected.contains("/p/") {
                // Generic navigation never grants managed post-entry authority.
                // The separate worklist capability retains its own admission.
                return Err(Error::new(Kind::Validation));
            }
            let exact_profile =
                expected == format!("https://www.instagram.com/{}/", self.settings.profile);
            self.provenance = None;
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            self.expect("navigate", json!({"url":expected}), "started")
                .await?;
            let mut empty_reload = false;
            let mut replacement = false;
            let mut ordinary_retries = 0;
            loop {
                let observation = match self.observe_navigation(&expected).await {
                    Ok(observation) => observation,
                    Err(error)
                        if exact_profile
                            && !replacement
                            && matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) =>
                    {
                        // Only the readiness read failed. Mutation acknowledgments
                        // remain outside this recovery, and replacement must still
                        // be admitted by the settled host under its existing guard.
                        replacement = true;
                        self.recovery_backoff(2).await?;
                        self.replace().await?;
                        self.expect("navigate", json!({"url":expected}), "started")
                            .await?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                match observation {
                    NavigationObservation::Ready => return self.remaining_dwell(dwell_end).await,
                    NavigationObservation::Empty if !empty_reload => {
                        empty_reload = true;
                        self.recovery_backoff(1).await?;
                        self.guarded_reload(&expected).await?;
                    }
                    NavigationObservation::Empty if !replacement => {
                        replacement = true;
                        self.recovery_backoff(2).await?;
                        self.replace().await?;
                        self.expect("navigate", json!({"url":expected}), "started")
                            .await?;
                    }
                    NavigationObservation::Empty => {
                        self.unhealthy = true;
                        return Err(Error::new(Kind::EmptyDocument));
                    }
                    NavigationObservation::TimedOut { route_matches }
                        if ordinary_retries < self.settings.navigation_retries =>
                    {
                        ordinary_retries += 1;
                        self.recovery_backoff(ordinary_retries).await?;
                        if route_matches {
                            self.guarded_reload(&expected).await?;
                        } else {
                            self.expect("navigate", json!({"url":expected}), "started")
                                .await?;
                        }
                    }
                    NavigationObservation::TimedOut { .. } => {
                        return Err(Error::new(Kind::Navigation));
                    }
                }
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub async fn reload(&mut self, url: &str) -> Result<()> {
        self.provenance = None;
        self.reload_document(url).await
    }
    async fn reload_document(&mut self, url: &str) -> Result<()> {
        let result = async {
            let expected = canonical_url(url, false)?;
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            self.guarded_reload(&expected).await?;
            self.ready(&expected).await?;
            self.remaining_dwell(dwell_end).await
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub async fn restart_post_from_first(&mut self, shortcode: &str) -> Result<()> {
        scripts::anchor(&self.settings.profile, shortcode, false)
            .map_err(|error| error.at_local_operation(LocalOperation::PostNavigation))?;
        if self.proven_shortcode() != Some(shortcode) {
            return Err(
                Error::new(Kind::Validation).at_local_operation(LocalOperation::PostNavigation)
            );
        }
        // A profile-link click can retain SPA carousel position or display query.
        // Native reload acknowledges only a new document at this query-free route;
        // an ambiguous acknowledgment propagates without another mutation.
        if let Some(proof) = self.provenance.as_mut() {
            // Only the original, independently inspected profile-click view can
            // establish an association. A canonical recovery cannot recapture it.
            proof.association_capture_pending = false;
        }
        let result = self
            .reload_document(&format!("https://www.instagram.com/p/{shortcode}/"))
            .await;
        if result.is_err() {
            self.provenance = None;
        }
        result
    }
    async fn guarded_reload(&self, expected: &str) -> Result<()> {
        let result = self.command("reload", json!({"url":expected})).await?;
        if result != "reload_scheduled" {
            return Err(Error::new(if result == "wrong_page" {
                Kind::Validation
            } else {
                Kind::Protocol
            }));
        }
        Ok(())
    }
    async fn recovery_backoff(&self, attempt: u32) -> Result<()> {
        self.wait(
            crate::wake::retry_after(
                self.settings.backoff,
                self.settings.max_backoff,
                attempt.saturating_sub(1),
            ) * self.settings.action_pacing.factor(),
        )
        .await
    }
    async fn ready(&mut self, expected: &str) -> Result<()> {
        match self.observe_navigation(expected).await? {
            NavigationObservation::Ready => Ok(()),
            NavigationObservation::Empty => Err(Error::new(Kind::EmptyDocument)),
            NavigationObservation::TimedOut { .. } => Err(Error::new(Kind::Navigation)),
        }
    }
    async fn reconcile_navigation(&mut self, expected: &str, ambiguous: Error) -> Result<()> {
        self.ready(expected).await.map_err(|error| {
            if matches!(error.kind, Kind::Navigation | Kind::EmptyDocument) {
                ambiguous
            } else {
                error
            }
        })
    }
    async fn observe_navigation(&mut self, expected: &str) -> Result<NavigationObservation> {
        let mut ready = None;
        let outcome = self.observe_readiness(expected, &mut ready).await;
        match &outcome {
            Ok(NavigationObservation::Ready) => {
                let end = ready.unwrap_or_else(Instant::now);
                self.finish_load(Loaded::Ready(end)).await;
            }
            Ok(NavigationObservation::Empty) => self.finish_load(Loaded::Blank).await,
            Ok(NavigationObservation::TimedOut { .. }) => self.finish_load(Loaded::Late).await,
            Err(_) => {
                self.take_load();
            }
        }
        outcome
    }
    async fn observe_readiness(
        &mut self,
        expected: &str,
        ready: &mut Option<Instant>,
    ) -> Result<NavigationObservation> {
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        let mut empty = 0;
        let mut stable_ready = 0;
        let post = expected.contains("/p/");
        loop {
            let s = self.status().await?;
            let route = status_route(&s);
            let matches = route.as_deref() == Some(expected);
            let target = s["hasMain"] == true || (post && s["hasArticle"] == true);
            if matches && s["ready"] != "loading" && target {
                stable_ready += 1;
                ready.get_or_insert_with(Instant::now);
                if stable_ready >= 2 {
                    return Ok(NavigationObservation::Ready);
                }
            } else {
                stable_ready = 0;
                *ready = None;
            }
            if matches && stable_empty(&s) {
                empty += 1;
                if empty >= 2 {
                    let _ = self.pipe.event(if post {
                        "Browser failure: navigation_readiness; target=post; reason=empty_document."
                    } else {
                        "Browser failure: navigation_readiness; target=profile; reason=empty_document."
                    }, true).await;
                    return Ok(NavigationObservation::Empty);
                }
            } else {
                empty = 0;
            }
            if deadline.expired(self.budget_pauses()) {
                let _ = self.pipe.event(&format!(
                    "Browser failure: navigation_readiness; target={}; route_matches={matches}; document_loading={}; has_main={}; has_article={}.",
                    if post { "post" } else { "profile" }, s["ready"] == "loading",
                    s["hasMain"] == true, s["hasArticle"] == true
                ), true).await;
                return Ok(NavigationObservation::TimedOut {
                    route_matches: matches,
                });
            }
            self.wait(self.settings.poll).await?;
        }
    }
    pub async fn grid(&mut self) -> Result<Grid> {
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        self.grid_until(&mut deadline).await
    }
    /// A restored SPA route can retain the preceding modal instead of its grid.
    /// A completed read-only readiness attempt may admit a fresh profile load;
    /// it never authorizes another history mutation or a direct post navigation.
    async fn reacquire_profile_grid(&mut self, mut return_failure: Option<Error>) -> Result<Grid> {
        let profile_url = format!("https://www.instagram.com/{}/", self.settings.profile);
        for attempt in 0..=self.settings.navigation_retries {
            if attempt > 0 {
                self.pipe
                    .news(
                        News::ListAgain,
                        None,
                        &format!(
                            "Profile grid recovery {attempt}: loading the exact profile again."
                        ),
                        true,
                    )
                    .await?;
                self.recovery_backoff(attempt).await?;
                self.navigate(&profile_url).await?;
            }
            let observation = match return_failure.take() {
                Some(error) => Err(error),
                None => self.grid().await,
            };
            match observation {
                Ok(grid) => return Ok(grid),
                Err(error)
                    if matches!(
                        error.kind,
                        Kind::Grid | Kind::Navigation | Kind::EmptyDocument
                    ) && attempt < self.settings.navigation_retries => {}
                Err(error) => return Err(error),
            }
        }
        Err(Error::new(Kind::Grid))
    }
    async fn grid_until(&mut self, deadline: &mut ReadinessDeadline) -> Result<Grid> {
        let result = async {
            let mut last_reason = None;
            loop {
                let status = self.status().await;
                if let Err(error) = status {
                    if error.kind != Kind::PipeTimeout || deadline.expired(self.budget_pauses()) {
                        return Err(error);
                    }
                    self.wait(self.settings.poll).await?;
                    continue;
                }
                let observed = self.json(&scripts::grid(&self.settings.profile)?).await;
                let mut v = match observed {
                    Ok(value) => value,
                    Err(error)
                        if error.kind == Kind::PipeTimeout
                            && !deadline.expired(self.budget_pauses()) =>
                    {
                        self.wait(self.settings.poll).await?;
                        continue;
                    }
                    Err(error) => {
                        if error.kind == Kind::Protocol {
                            let _ = self
                                .pipe
                                .event("Browser refusal: profile_grid; reason=invalid_json.", true)
                                .await;
                        }
                        return Err(error);
                    }
                };
                match v["kind"].as_str() {
                    Some("grid") => {
                        // Optional closed diagnostics are presentation only. The original
                        // observation still passes its exact field and ownership validator.
                        let diagnostics = v
                            .as_object_mut()
                            .and_then(|object| object.remove("membershipDiagnostics"))
                            .map(|value| membership_diagnostics(&value))
                            .unwrap_or_default();
                        let candidates = v
                            .as_object_mut()
                            .and_then(|object| object.remove("membershipCandidates"));
                        let mut result = validate_grid(&v, &self.settings.profile);
                        if let Ok(grid) = &mut result {
                            if let Some(rows) = candidates.as_ref().and_then(Value::as_array) {
                                grid.membership_candidates_capped =
                                    rows.len() >= MAX_GRID_MEMBERSHIP_CANDIDATES;
                                grid.membership_candidates = rows
                                    .iter()
                                    .take(MAX_GRID_MEMBERSHIP_CANDIDATES)
                                    .filter_map(membership_candidate)
                                    .collect();
                            }
                            if !diagnostics.is_empty() {
                                self.grid_membership_diagnostics = diagnostics;
                            }
                            if let Some(total) = grid.profile_post_count {
                                self.observed_profile_count = Some(ObservedProfileCount {
                                    profile: self.settings.profile.clone(),
                                    total,
                                });
                            }
                            self.remember_grid_positions(grid);
                        } else {
                            let _ = self
                                .pipe
                                .event(
                                    "Browser refusal: profile_grid; reason=invalid_observation.",
                                    true,
                                )
                                .await;
                        }
                        return result;
                    }
                    Some("wrong_page") => {
                        let _ = self
                            .pipe
                            .event("Browser refusal: profile_grid; reason=wrong_page.", true)
                            .await;
                        return Err(Error::grid_route_refusal(GridRouteRefusal::Observation));
                    }
                    Some("loading") => {
                        let reason = grid_loading_reason(&v);
                        if last_reason != Some(reason) {
                            self.pipe
                                .event(&format!("Waiting for profile grid: {reason}."), false)
                                .await?;
                            last_reason = Some(reason);
                        }
                    }
                    _ => {
                        let _ = self
                            .pipe
                            .event(
                                "Browser refusal: profile_grid; reason=unclassified_reply.",
                                true,
                            )
                            .await;
                        return Err(Error::new(Kind::Protocol));
                    }
                }
                if deadline.expired(self.budget_pauses()) {
                    self.pipe
                        .event(
                            "Profile grid readiness timed out; no post link was clicked.",
                            true,
                        )
                        .await?;
                    let mut error = Error::new(Kind::Grid);
                    error.code = last_reason.map(str::to_owned);
                    return Err(error);
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    pub async fn report_grid_membership(&self) {
        let counts = self
            .grid_membership_diagnostics
            .iter()
            .map(|(reason, count)| format!("{reason}={count}"))
            .collect::<Vec<_>>();
        for part in counts.chunks(8) {
            let _ = self.pipe.event(&format!(
                "Profile grid membership diagnostic: last foreign-candidate observation; {}.", part.join("; ")
            ), true).await;
        }
    }
    pub async fn reset(&mut self) -> Result<()> {
        let result = async {
            self.action_pause(Action::Scroll).await?;
            let dispatch = self
                .act(Action::Scroll, &scripts::reset(&self.settings.profile)?)
                .await;
            let unknown = dispatch
                .as_ref()
                .is_err_and(|error| error.kind == Kind::PipeTimeout);
            match dispatch {
                Ok(result) if matches!(result.as_str(), "reset" | "top") => {}
                Err(error) if error.kind == Kind::PipeTimeout => {}
                Ok(result) => {
                    let reason = grid_dispatch_reason(&result);
                    let _ = self
                        .pipe
                        .event(
                            &format!("Browser refusal: profile_reset; reason={reason}."),
                            true,
                        )
                        .await;
                    return Err(if result == "wrong_page" {
                        Error::grid_route_refusal(GridRouteRefusal::Reset)
                    } else {
                        Error::new(Kind::Grid)
                    });
                }
                Err(error) => return Err(error),
            }
            let mut deadline =
                ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
            let mut first_geometry = None;
            loop {
                let grid = match self.grid_until(&mut deadline).await {
                    Err(error) if unknown && error.is_grid_route_refusal() => {
                        return Err(Error::new(Kind::PipeTimeout));
                    }
                    result => result?,
                };
                if grid.scroll <= 1.0 {
                    return Ok(());
                }
                let first = first_geometry.get_or_insert((grid.scroll, grid.height, grid.viewport));
                if deadline.expired(self.budget_pauses()) {
                    // These are the first/last existing post-dispatch reads,
                    // not an invented pre-reset snapshot or another grid read.
                    let _ = self.pipe.event(&format!(
                        "Browser failure: profile_reset; reason=top_not_observed; unknown_acknowledgement={unknown}; first_y={}; first_height={}; first_viewport={}; last_y={}; last_height={}; last_viewport={}.",
                        grid_diagnostic_number(first.0), grid_diagnostic_number(first.1),
                        grid_diagnostic_number(first.2), grid_diagnostic_number(grid.scroll),
                        grid_diagnostic_number(grid.height), grid_diagnostic_number(grid.viewport),
                    ), true).await;
                    return Err(Error::new(Kind::Grid));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    pub async fn scroll(&mut self, before: &Grid, search: Option<&str>) -> Result<Grid> {
        let (script, motion) = if let Some(direction) = search {
            (
                scripts::search(&self.settings.profile, direction)?,
                GridMotion::Search,
            )
        } else {
            (
                scripts::scroll(&self.settings.profile)?,
                GridMotion::Discovery,
            )
        };
        self.scroll_script(before, &script, motion, |_| {}).await
    }
    /// Retain intermediate membership in the current discovery pass. The final
    /// snapshot remains the caller's source of geometry and bottom evidence.
    async fn scroll_discovery(
        &mut self,
        before: &Grid,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        let script = scripts::scroll(&self.settings.profile)?;
        let pacing = self.settings.action_pacing.clone();
        if !pacing.reads_in_one_go() {
            self.list_scrolls = 0;
            return self
                .scroll_script(before, &script, GridMotion::Discovery, observe)
                .await;
        }
        let poll = self.settings.poll.min(LIST_POLL);
        let grown;
        let mut before = before;
        if before.bottom {
            let usual = pacing.long_sample();
            if !usual.is_zero()
                && let Some(more) = self.more_of_the_list(before, usual, poll).await?
            {
                observe(&more);
                grown = more;
                before = &grown;
            }
            self.list_scrolls = 0;
        }
        // Posts come in groups that are higher than one scroll, and only a group costs
        // Instagram a request. A longer list or its end makes the next scroll count.
        let (height, free) = self.list_counted;
        let action =
            if before.bottom || (before.height - height).abs() > 1.0 || free >= FREE_SCROLLS {
                Action::Scroll
            } else {
                Action::LoadedPosts
            };
        let rest = pacing.list_rest(self.list_scrolls);
        let paced = async {
            pacing.announce_for(Some(&self.pipe), action, rest).await?;
            self.pause_for(action, rest).await
        }
        .await
        .map_err(|error| error.at_local_operation(LocalOperation::ProfileGrid))?;
        self.list_scrolls = if rest.is_zero() {
            self.list_scrolls + 1
        } else {
            1
        };
        self.list_counted = if action == Action::Scroll {
            (before.height, 0)
        } else {
            (height, free + 1)
        };
        let time = (paced, poll);
        self.scroll_after(
            time,
            action,
            before,
            &script,
            GridMotion::Discovery,
            observe,
        )
        .await
    }
    /// The page ends here, but its next posts may still be on their way. Another scroll
    /// would not bring them sooner, so look for them during the usual time.
    async fn more_of_the_list(
        &mut self,
        before: &Grid,
        time: Duration,
        poll: f64,
    ) -> Result<Option<Grid>> {
        let end = Instant::now() + time;
        let mut last: Option<Grid> = None;
        loop {
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let current = self.grid_until(&mut deadline).await?;
            let grew = grid_grew(before, &current);
            // The page may be just drawing the new posts. Two equal reads are settled.
            if grew
                && !current.coverage_incomplete
                && last.as_ref().is_some_and(|last| {
                    last.height == current.height && codes(last) == codes(&current)
                })
            {
                return Ok(Some(current));
            }
            if Instant::now() >= end {
                return Ok(grew.then_some(current));
            }
            last = Some(current);
            self.wait(poll).await?;
        }
    }
    async fn seek_grid_position(
        &mut self,
        before: &Grid,
        target_y: f64,
        motion: GridMotion,
    ) -> Result<Grid> {
        let script = scripts::seek(&self.settings.profile, target_y)?;
        self.scroll_script(before, &script, motion, |_| {}).await
    }
    async fn scroll_script(
        &mut self,
        before: &Grid,
        script: &str,
        motion: GridMotion,
        observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        let paced = self
            .action_pause(Action::Scroll)
            .await
            .map_err(|error| error.at_local_operation(LocalOperation::ProfileGrid))?;
        let time = (paced, self.settings.poll);
        self.scroll_after(time, Action::Scroll, before, script, motion, observe)
            .await
    }
    /// The scroll itself, after the time before it.
    async fn scroll_after(
        &mut self,
        (paced, poll): (Duration, f64),
        action: Action,
        before: &Grid,
        script: &str,
        motion: GridMotion,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        let result = async {
            let fresh;
            let before = if paced.is_zero() {
                before
            } else {
                fresh = loop {
                    let grid = self.grid().await?;
                    observe(&grid);
                    // The grid may have taken longer than the permit.
                    if self.settings.action_pacing.pace().is_none() || self.permitted(action) {
                        break grid;
                    }
                    self.paused(self.ask(action)).await?;
                };
                &fresh
            };
            let dwell_end = self.dwell_deadline(self.settings.scroll_delay);
            let dispatch = self.act(action, script).await;
            let unknown = dispatch
                .as_ref()
                .is_err_and(|e| e.kind == Kind::PipeTimeout);
            if !unknown {
                let result = dispatch?;
                if !matches!(result.as_str(), "scrolled" | "bottom" | "edge") {
                    let reason = grid_dispatch_reason(&result);
                    let _ = self
                        .pipe
                        .event(
                            &format!("Browser refusal: profile_scroll; reason={reason}."),
                            true,
                        )
                        .await;
                    return Err(if result == "wrong_page" {
                        Error::grid_route_refusal(GridRouteRefusal::Scroll)
                    } else {
                        Error::new(Kind::Grid)
                    });
                }
                if matches!(result.as_str(), "bottom" | "edge") {
                    return self.grid().await;
                }
            }
            let preserve_unknown_scroll = |error: Error| {
                if unknown && error.is_grid_route_refusal() {
                    Error::new(Kind::PipeTimeout)
                } else {
                    error
                }
            };
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut last = before.clone();
            let mut stable = 0;
            let require_offset_progress = matches!(
                motion,
                GridMotion::RestorePosition | GridMotion::RecheckPosition
            );
            loop {
                let current = self
                    .grid_until(&mut deadline)
                    .await
                    .map_err(preserve_unknown_scroll)?;
                observe(&current);
                // Rehydration alone cannot establish that a seek with an unknown
                // acknowledgment changed position. Do not admit another such seek.
                let changed = if require_offset_progress {
                    (current.scroll - before.scroll).abs() > 1.0
                } else {
                    grid_changed(before, &current)
                };
                if (current.scroll - last.scroll).abs() <= 1.0
                    && current.height == last.height
                    && codes(&current) == codes(&last)
                {
                    stable += 1;
                } else {
                    stable = 0;
                }
                let deadline_expired = deadline.expired(self.budget_pauses());
                // A smooth seek may acknowledge before its offset changes. Wait
                // through the existing motion deadline before consuming an
                // acknowledged stationary recheck and taking a fresh grid read.
                let acknowledged_stationary = deadline_expired
                    && motion == GridMotion::RecheckPosition
                    && !unknown
                    && !changed
                    && stable >= 2
                    && (last.scroll - before.scroll).abs() <= 1.0;
                if stable >= 1
                    && (changed
                        || (motion == GridMotion::Discovery && before.bottom)
                        || acknowledged_stationary)
                {
                    self.remaining_dwell(dwell_end).await?;
                    // Hydration or scroll anchoring can change geometry during
                    // the remaining rhythm dwell. Keep the early movement proof
                    // and original budget, but return a fresh validated snapshot.
                    return self
                        .grid_until(&mut deadline)
                        .await
                        .map_err(preserve_unknown_scroll);
                }
                last = current;
                if deadline_expired {
                    let _ = self.pipe.event(&format!(
                        "Browser failure: profile_scroll; reason=movement_not_confirmed; unknown_acknowledgement={unknown}; offset_required={require_offset_progress}; before_y={}; before_height={}; before_viewport={}; after_y={}; after_height={}; after_viewport={}.",
                        grid_diagnostic_number(before.scroll), grid_diagnostic_number(before.height),
                        grid_diagnostic_number(before.viewport), grid_diagnostic_number(last.scroll),
                        grid_diagnostic_number(last.height), grid_diagnostic_number(last.viewport),
                    ), true).await;
                    return Err(Error::new(if unknown {
                        Kind::PipeTimeout
                    } else {
                        Kind::Grid
                    }));
                }
                self.wait(poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    async fn search_status(&self, stage: &str, grid: &Grid, mutations: usize) -> Result<()> {
        self.pipe
            .event(
                &format!(
                    "{stage}: currently loaded {} post links; search scrolls {}; scroll position {}/{}.",
                    grid.observations.len().min(1_000_000), mutations.min(1_000_000),
                    grid.scroll.round() as u64, grid.max_scroll.round() as u64
                ),
                false,
            )
            .await
    }
    async fn wait_for_grid_growth(
        &mut self,
        before: &Grid,
        deadline: &mut ReadinessDeadline,
        mutations: usize,
        last_status: &mut Instant,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Option<Grid>> {
        loop {
            let current = self.grid_until(deadline).await?;
            self.cancellation.check()?;
            observe(&current);
            // An admitted read still owns its result when it returns after the
            // deadline. New rows or a changed bottom invalidate exhaustion.
            if grid_grew(before, &current) {
                return Ok(Some(current));
            }
            if deadline.expired(self.budget_pauses()) {
                return Ok(None);
            }
            if last_status.elapsed() >= Duration::from_secs(5) {
                self.search_status("Waiting for profile grid", &current, mutations)
                    .await?;
                *last_status = Instant::now();
            }
            self.wait(self.settings.poll).await?;
        }
    }
    async fn recover_worklist_read(
        &mut self,
        phase: WorklistReadPhase,
        error: Error,
        replacement_used: &mut bool,
    ) -> Result<()> {
        let eligible = matches!(error.kind, Kind::PipeTimeout | Kind::Navigation);
        let reason = match error.kind {
            Kind::PipeTimeout => "pipe_timeout",
            Kind::Navigation => "navigation",
            Kind::Protocol => "protocol",
            Kind::Login => "login",
            Kind::Restriction => "restriction",
            Kind::RateLimited => "rate_limited",
            Kind::LeaseLost => "lease_lost",
            Kind::Cancelled | Kind::Stopped => "stopped",
            _ => "other",
        };
        let admitted = eligible && !*replacement_used;
        let _ = self.pipe.event(&format!(
            "Browser worklist read failed: phase={}; reason={reason}; replacement_requested={admitted}.",
            phase.label(),
        ), true).await;
        if !admitted {
            return Err(error);
        }
        *replacement_used = true;
        self.recovery_backoff(2).await?;
        // The host still owns actual settlement, quarantine and generation
        // admission. A refused or uncertain replacement is never replayed.
        self.replace().await
    }
    async fn open_worklist_post(
        &mut self,
        member: workflow::WorklistPost<'_>,
    ) -> Result<PostEntry> {
        let result = async {
            self.cancellation.check()?;
            if member.profile() != self.settings.profile {
                return Err(Error::new(Kind::Validation));
            }
            let shortcode = member.shortcode();
            scripts::anchor(&self.settings.profile, shortcode, false)?;
            let expected =
                canonical_url(&format!("https://www.instagram.com/p/{shortcode}/"), false)?;
            self.pipe.trace(
                "navigation",
                "begin",
                "info",
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({"operation":"open_post","mode":"direct_worklist"}),
                None,
            );
            self.provenance = None;
            self.pipe
                .progress(crate::progress::Update::Phase(
                    crate::progress::Phase::Posts,
                ))
                .await?;
            self.pipe
                .news(
                    News::PostOpened,
                    None,
                    "Opening the next registered post directly.",
                    false,
                )
                .await?;
            match self.navigate_worklist_canonical(&expected).await {
                Ok(()) => {}
                Err(error) if error.is_post_route_refused() => {
                    self.pipe.event(
                        "Instagram opened a different route. Searching the verified profile grid for the exact post.",
                        true,
                    ).await?;
                    self.open_worklist_profile_link(shortcode, false).await?;
                    return Ok(PostEntry::ProfileLink);
                }
                Err(error) => return Err(error),
            }
            let skip_eligible = member.ownership_skip_eligible();
            let mut direct_ownership = None;
            if skip_eligible {
                let proof = self
                    .ownership_skip_check(shortcode, &expected, false)
                    .await?;
                if matches!(
                    proof,
                    OwnershipCheck::OwnerUnverified
                        | OwnershipCheck::OwnerMissing
                        | OwnershipCheck::PossibleCollaborator
                ) {
                    return match self.short_profile_ownership_check(shortcode, true).await? {
                        ShortProfileCheck::NoProof
                            if matches!(
                                proof,
                                OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
                            ) =>
                        {
                            Ok(PostEntry::OwnershipSkipped)
                        }
                        ShortProfileCheck::NoProof | ShortProfileCheck::Inconclusive => {
                            // A settled short sample cannot rule out an exact
                            // profile link elsewhere in the bounded grid search.
                            self.open_worklist_profile_link(shortcode, false).await?;
                            Ok(PostEntry::ProfileLink)
                        }
                        ShortProfileCheck::Entered => {
                            if matches!(
                                self.ownership_skip_check(shortcode, &expected, true)
                                    .await?,
                                OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
                            ) {
                                self.provenance = None;
                                Ok(PostEntry::OwnershipSkipped)
                            } else {
                                Ok(PostEntry::ProfileLink)
                            }
                        }
                    };
                }
                direct_ownership = Some(proof);
            } else {
                self.trace_ownership_skip(shortcode, "ownership_skip_ineligible");
            }
            if self.observe_media(shortcode, None, true).await?.is_none() {
                self.pipe.trace("navigation","decision","warning",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"profile_fallback","reason":"missing_post_owner","outcome":"unknown"}),None);
                self.pipe.event(
                    "Independent post ownership is unavailable; using its guarded profile link.",
                    false,
                ).await?;
                // Worklist entry never receives profile-click provenance, so
                // open_post navigates to the exact profile instead of Back.
                let ownership = match direct_ownership {
                    Some(proof) => proof,
                    None => {
                        self.ownership_skip_check(shortcode, &expected, false)
                            .await?
                    }
                };
                let allow_skip = match ownership {
                    OwnershipCheck::OwnerMissing | OwnershipCheck::OwnerUnverified => {
                        !skip_eligible
                    }
                    OwnershipCheck::Unavailable => {
                        match self.membership_observation(shortcode, &expected).await? {
                            MembershipCheck::Ignored(reason) => {
                                !skip_eligible || reason == "membership_unavailable"
                            }
                            MembershipCheck::Refused(reason) => {
                                self.trace_membership_refusal(
                                    shortcode,
                                    &mut FirstMembershipRefusal::default(),
                                    reason,
                                );
                                false
                            }
                        }
                    }
                    OwnershipCheck::Owned | OwnershipCheck::PossibleCollaborator => false,
                };
                self.open_worklist_profile_link(shortcode, allow_skip)
                    .await?;
                return Ok(PostEntry::ProfileLink);
            }
            self.provenance = Some(PostProvenance {
                shortcode: shortcode.to_owned(),
                profile: self.settings.profile.clone(),
                generation: self.generation,
                entry: PostEntry::WorklistCanonical,
                profile_click_acknowledged: false,
                association_capture_pending: false,
                association: None,
            });
            self.pipe.trace("navigation","end","info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"mode":"direct_worklist","profile_proven":true,"first_slide":true,"outcome":"accepted"}),None);
            self.pipe
                .event(
                    "Registered post entered fresh; independent profile ownership verified.",
                    false,
                )
                .await?;
            Ok(PostEntry::WorklistCanonical)
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    async fn navigate_worklist_canonical(&mut self, expected: &str) -> Result<()> {
        // Consume the retained-page allowance before any status result, error
        // or uncertain navigation can occur. It never survives another entry.
        let retained_response_available = self
            .retained_document_available
            .swap(false, Ordering::Relaxed);
        let mut replacement_used = false;
        loop {
            // An acknowledged replacement has no loaded document yet. Its
            // first command must load this same admitted member. Only the
            // invocation's retained view may report an old response before
            // the first fresh request; every later status remains strict.
            if !replacement_used
                && let Err(error) = self
                    .status_for_worklist_entry(retained_response_available)
                    .await
            {
                self.recover_worklist_read(
                    WorklistReadPhase::PreEntryStatus,
                    error,
                    &mut replacement_used,
                )
                .await?;
                continue;
            }
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            match self
                .expect("navigate", json!({"url":expected}), "started")
                .await
            {
                Ok(()) => {}
                Err(error) if error.is_post_route_refused() => {
                    // A committed redirect is settled. Treat login, challenges and
                    // limits first. The caller may search the profile independently.
                    self.status().await?;
                    return Err(error);
                }
                Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                    // A refused fresh-document barrier permits only reads.
                    // Preserve login/restriction/rate-limit classification,
                    // but even a ready page cannot turn refusal or an
                    // unknown acknowledgment into fresh-entry authority.
                    self.reconcile_navigation(expected, error.clone()).await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            match self.observe_navigation(expected).await {
                Ok(NavigationObservation::Ready) => {}
                Ok(NavigationObservation::Empty) => {
                    return Err(Error::new(Kind::EmptyDocument));
                }
                Ok(NavigationObservation::TimedOut { .. }) => {
                    return Err(Error::new(Kind::Navigation));
                }
                Err(error) => {
                    self.recover_worklist_read(
                        WorklistReadPhase::NavigationReadiness,
                        error,
                        &mut replacement_used,
                    )
                    .await?;
                    continue;
                }
            }
            // Canonical-post `started` now acknowledges the host's fresh
            // exact document barrier. No second request is needed to reset
            // retained carousel state; readiness and ownership remain reads.
            self.remaining_dwell(dwell_end).await?;
            break;
        }
        Ok(())
    }

    fn trace_ownership_skip(&self, shortcode: &str, reason: &str) {
        self.pipe.trace(
            "navigation",
            "decision",
            "info",
            json!({"shortcode":shortcode,"generation":self.generation}),
            json!({"phase":"independent_owner","reason":reason}),
            None,
        );
    }

    async fn ownership_skip_check(
        &mut self,
        shortcode: &str,
        expected: &str,
        profile_link: bool,
    ) -> Result<OwnershipCheck> {
        let script =
            scripts::ownership_skip_check(&self.settings.profile, shortcode, profile_link)?;
        let status = self.status().await?;
        if status_route(&status).as_deref() != Some(expected) || status["ready"] == "loading" {
            self.trace_ownership_skip(shortcode, "ownership_skip_document_unavailable");
            return Ok(OwnershipCheck::Unavailable);
        }
        let raw = self
            .command(
                "evaluate",
                json!({
                    "script":script,
                    "ownership_document":{
                        "url":expected,
                        "profile":self.settings.profile,
                        "entry":if profile_link {"profile_link"} else {"direct"}
                    }
                }),
            )
            .await?;
        let (check, reason) = match raw.as_str() {
            "owned" => (OwnershipCheck::Owned, "ownership_skip_owned"),
            "owner_unverified" => (
                OwnershipCheck::OwnerUnverified,
                "ownership_skip_foreign_author",
            ),
            "owner_missing" => (
                OwnershipCheck::OwnerMissing,
                "ownership_skip_missing_author",
            ),
            "possible_collaborator" => (
                OwnershipCheck::PossibleCollaborator,
                "ownership_skip_possible_collaborator",
            ),
            "ownership_document_unavailable" | "wrong_page" => (
                OwnershipCheck::Unavailable,
                "ownership_skip_document_unavailable",
            ),
            "unavailable" => (
                OwnershipCheck::Unavailable,
                "ownership_skip_probe_unavailable",
            ),
            "login" => return Err(Error::new(Kind::Login)),
            "challenge" | "restricted" => return Err(Error::new(Kind::Restriction)),
            _ => return Err(Error::new(Kind::Protocol)),
        };
        self.trace_ownership_skip(shortcode, reason);
        Ok(check)
    }

    async fn short_browser_request(
        &self,
        deadline: Instant,
        op: &str,
        args: Value,
    ) -> Result<String> {
        self.cancellation.check()?;
        if self.closed {
            return Err(Error::new(Kind::Pipe));
        }
        if self.unhealthy {
            return Err(Error::new(Kind::EmptyDocument));
        }
        let seconds = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .min(self.settings.automation);
        if seconds < 0.1 {
            return Err(Error::new(Kind::Navigation));
        }
        self.pipe.request(self.generation, op, args, seconds).await
    }

    async fn short_profile_evaluate(
        &self,
        deadline: Instant,
        expected: &str,
        script: &str,
    ) -> Result<Option<String>> {
        let raw = self
            .short_browser_request(
                deadline,
                "evaluate",
                json!({
                    "script":script,
                    "ownership_document":{
                        "url":expected,
                        "profile":self.settings.profile,
                        "entry":"profile_grid"
                    }
                }),
            )
            .await?;
        Ok((raw != "ownership_document_unavailable").then_some(raw))
    }

    async fn short_profile_status(&self, deadline: Instant, expected: &str) -> Result<bool> {
        let raw = self
            .short_browser_request(deadline, "evaluate", json!({"script":scripts::STATUS}))
            .await?;
        let status = strict_json::parse(raw.as_bytes(), 1_048_576)?;
        validate_status(&status)?;
        match status["state"].as_str() {
            Some("ok") => {
                if status_route(&status).as_deref() != Some(expected)
                    || status["ready"] == "loading"
                    || status["hasMain"] != true
                {
                    return Ok(false);
                }
                let script = scripts::profile_ownership_health(&self.settings.profile)?;
                let Some(raw) = self
                    .short_profile_evaluate(deadline, expected, &script)
                    .await?
                else {
                    return Ok(false);
                };
                match raw.as_str() {
                    "ready" => Ok(true),
                    "unavailable" | "wrong_page" => Ok(false),
                    "login" => Err(Error::new(Kind::Login)),
                    "challenge" | "restricted" => Err(Error::new(Kind::Restriction)),
                    _ => Err(Error::new(Kind::Protocol)),
                }
            }
            Some("login") => Err(Error::new(Kind::Login)),
            Some("rate_limited") => Err(browser_rate_limit(&status)),
            Some("challenge") => Err(Error::new(Kind::Restriction)),
            _ => Err(Error::new(Kind::Protocol)),
        }
    }

    async fn short_profile_ownership_check(
        &mut self,
        shortcode: &str,
        may_enter: bool,
    ) -> Result<ShortProfileCheck> {
        let started = Instant::now();
        let result = self
            .short_profile_ownership_check_with_budget(shortcode, may_enter, Duration::from_secs(8))
            .await;
        let facts = match &result {
            Ok(outcome) => json!({
                "phase":"profile_fallback","mode":"check",
                "reason":match outcome {
                    ShortProfileCheck::Entered => "clicked",
                    ShortProfileCheck::NoProof => "missing",
                    ShortProfileCheck::Inconclusive => "unavailable",
                }
            }),
            Err(error) => json!({
                "phase":"profile_fallback","mode":"check",
                "kind":crate::trace::kind(error.kind)
            }),
        };
        self.pipe.trace(
            "navigation",
            if result.is_ok() { "end" } else { "fail" },
            if result.is_ok() { "info" } else { "warning" },
            json!({"shortcode":shortcode,"generation":self.generation}),
            facts,
            Some(started.elapsed()),
        );
        result
    }

    async fn short_profile_ownership_check_with_budget(
        &mut self,
        shortcode: &str,
        may_enter: bool,
        budget: Duration,
    ) -> Result<ShortProfileCheck> {
        let profile_url = format!("https://www.instagram.com/{}/", self.settings.profile);
        let expected = format!("https://www.instagram.com/p/{shortcode}/");
        self.action_pause(Action::Profile).await?;
        self.admit(Action::Profile).await?;
        // The dwell inside this budget grows with the shared pace.
        let mut deadline = Instant::now() + budget.mul_f64(self.settings.action_pacing.factor());
        let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
        self.provenance = None;
        self.begin_load(true);
        let navigated = self
            .short_browser_request(deadline, "navigate", json!({"url":profile_url}))
            .await;
        match navigated {
            Ok(reply) if reply == "started" => {}
            Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                self.reconcile_navigation(&profile_url, error.clone())
                    .await?;
                return Err(error);
            }
            Ok(_) => return Err(Error::new(Kind::Pipe)),
            Err(error) => return Err(error),
        }
        if dwell_end.end > deadline {
            return Ok(ShortProfileCheck::Inconclusive);
        }
        self.remaining_dwell(dwell_end).await?;
        let mut prior_absent = None;
        while deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            >= 0.1
        {
            if self.short_profile_status(deadline, &profile_url).await? {
                self.finish_load(Loaded::Unmeasured).await;
                let Some(raw) = self
                    .short_profile_evaluate(
                        deadline,
                        &profile_url,
                        &scripts::grid(&self.settings.profile)?,
                    )
                    .await?
                else {
                    return Ok(ShortProfileCheck::Inconclusive);
                };
                let mut value = strict_json::parse(raw.as_bytes(), 1_048_576)?;
                if value["kind"] == "wrong_page" {
                    return Ok(ShortProfileCheck::Inconclusive);
                }
                if value["kind"] == "grid" {
                    if let Some(fields) = value.as_object_mut() {
                        fields.remove("membershipDiagnostics");
                        fields.remove("membershipCandidates");
                    }
                    let grid = validate_grid(&value, &self.settings.profile)?;
                    let verified = grid
                        .observations
                        .iter()
                        .any(|entry| entry.shortcode == shortcode);
                    let Some(anchor) = self
                        .short_profile_evaluate(
                            deadline,
                            &profile_url,
                            &scripts::anchor(&self.settings.profile, shortcode, false)?,
                        )
                        .await?
                    else {
                        return Ok(ShortProfileCheck::Inconclusive);
                    };
                    match anchor.as_str() {
                        "found" if verified && may_enter => {
                            deadline += self.action_pause(Action::Navigation).await?;
                            self.admit(Action::Navigation).await?;
                            self.begin_load(false);
                            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
                            let click = self.short_browser_request(deadline, "evaluate",
                                json!({"script":scripts::verified_anchor(&self.settings.profile, shortcode)?})).await;
                            match click {
                                Ok(reply) if reply == "clicked" => {
                                    self.ready(&expected).await?;
                                    self.remaining_dwell(dwell_end).await?;
                                    self.provenance = Some(PostProvenance {
                                        shortcode: shortcode.to_owned(),
                                        profile: self.settings.profile.clone(),
                                        generation: self.generation,
                                        entry: PostEntry::ProfileLink,
                                        profile_click_acknowledged: true,
                                        association_capture_pending: true,
                                        association: None,
                                    });
                                    self.remember_post_grid_position(shortcode, grid.scroll);
                                    self.grid_position = Some(GridPositionHint {
                                        generation: self.generation,
                                        profile: self.settings.profile.clone(),
                                        scroll: grid.scroll,
                                    });
                                    return Ok(ShortProfileCheck::Entered);
                                }
                                Err(error) if error.kind == Kind::PipeTimeout => {
                                    self.reconcile_navigation(&expected, error.clone()).await?;
                                    return Err(error);
                                }
                                Ok(reply)
                                    if matches!(
                                        reply.as_str(),
                                        "not_found"
                                            | "loading"
                                            | "above"
                                            | "below"
                                            | "not_visible"
                                            | "ambiguous"
                                            | "wrong_page"
                                    ) =>
                                {
                                    return Ok(ShortProfileCheck::Inconclusive);
                                }
                                Ok(_) => return Err(Error::new(Kind::Protocol)),
                                Err(error) => return Err(error),
                            }
                        }
                        "not_found"
                            if !verified
                                && !grid.coverage_incomplete
                                && !grid.observations.is_empty()
                                && !grid
                                    .unresolved_members
                                    .iter()
                                    .any(|member| member.shortcode == shortcode) =>
                        {
                            // A short absence is never grid coverage. Only the
                            // separate positive exact-post author proof can
                            // combine with this settled check to permit a skip.
                            if prior_absent
                                .as_ref()
                                .is_some_and(|prior| !grid_changed(prior, &grid))
                                && self.short_profile_status(deadline, &profile_url).await?
                            {
                                return Ok(ShortProfileCheck::NoProof);
                            }
                            prior_absent = Some(grid);
                        }
                        "found" | "not_found" | "above" | "below" | "not_visible" | "ambiguous"
                        | "wrong_page" => {
                            return Ok(ShortProfileCheck::Inconclusive);
                        }
                        "loading" => prior_absent = None,
                        _ => return Err(Error::new(Kind::Protocol)),
                    }
                } else if value["kind"] == "loading" {
                    prior_absent = None;
                } else {
                    return Err(Error::new(Kind::Protocol));
                }
            } else {
                prior_absent = None;
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f64();
            if remaining <= self.settings.poll {
                break;
            }
            self.wait(self.settings.poll).await?;
        }
        Ok(ShortProfileCheck::Inconclusive)
    }

    async fn check_unresolved_ownership(&mut self, shortcode: &str) -> Result<bool> {
        scripts::anchor(&self.settings.profile, shortcode, false)?;
        let expected = format!("https://www.instagram.com/p/{shortcode}/");
        self.provenance = None;
        self.navigate_worklist_canonical(&expected).await?;
        if !matches!(
            self.ownership_skip_check(shortcode, &expected, false)
                .await?,
            OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
        ) {
            return Ok(false);
        }
        Ok(self.short_profile_ownership_check(shortcode, false).await?
            == ShortProfileCheck::NoProof)
    }

    pub async fn open_post(&mut self, shortcode: &str) -> Result<()> {
        self.open_profile_link(shortcode, false, None).await
    }

    async fn check_unresolved_membership(
        &mut self,
        shortcode: &str,
    ) -> Result<Option<&'static str>> {
        scripts::membership_check(&self.settings.profile, shortcode)?;
        let expected = format!("https://www.instagram.com/p/{shortcode}/");
        self.provenance = None;
        // Fresh acknowledged metadata-only visit; no WorklistPost media authority.
        self.status().await?;
        let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
        match self
            .expect("navigate", json!({"url":expected}), "started")
            .await
        {
            Ok(()) => {}
            Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                self.reconcile_navigation(&expected, error.clone()).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        }
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        let mut first_refusal = FirstMembershipRefusal::default();
        loop {
            let status = self.status().await?;
            let route_matches = status_route(&status).as_deref() == Some(&expected);
            if route_matches && status["ready"] != "loading" {
                self.finish_load(Loaded::Ready(Instant::now())).await;
                match self.membership_observation(shortcode, &expected).await? {
                    MembershipCheck::Ignored(reason) => {
                        self.remaining_dwell(dwell_end).await?;
                        return Ok(Some(reason));
                    }
                    MembershipCheck::Refused(reason) => {
                        self.trace_membership_refusal(shortcode, &mut first_refusal, reason);
                    }
                }
            }
            if deadline.expired(self.budget_pauses()) {
                self.finish_load(Loaded::Late).await;
                self.trace_membership_refusal(
                    shortcode,
                    &mut first_refusal,
                    if route_matches {
                        "busy"
                    } else {
                        "scope_mismatch"
                    },
                );
                return Ok(None);
            }
            self.wait(self.settings.poll).await?;
        }
    }

    async fn membership_observation(
        &self,
        shortcode: &str,
        expected: &str,
    ) -> Result<MembershipCheck> {
        let result = self.command("evaluate", json!({
            "script":scripts::membership_check(&self.settings.profile, shortcode)?,
            "ownership_document":{"url":expected,"profile":self.settings.profile,"entry":"membership_check"}
        })).await?;
        MembershipCheck::reply(&result)
    }

    fn trace_membership_refusal(
        &self,
        shortcode: &str,
        first: &mut FirstMembershipRefusal,
        reason: &'static str,
    ) {
        if let Some(reason) = first.observe(reason) {
            self.pipe.trace(
                "navigation",
                "decision",
                "info",
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({"phase":"canonical_readiness","reason":reason}),
                None,
            );
        }
    }

    async fn open_worklist_profile_link(
        &mut self,
        shortcode: &str,
        allow_skip: bool,
    ) -> Result<()> {
        match self
            .open_profile_link(shortcode, false, Some(allow_skip))
            .await
        {
            Err(error) if error.is_grid_route_refusal() => {}
            result => return result,
        }
        self.cancellation.check()?;
        self.pipe.event(
            "The profile grid refused the current page. Reopening the exact profile once before retrying this post.",
            true,
        ).await?;
        self.status().await?;
        self.navigate(&format!(
            "https://www.instagram.com/{}/",
            self.settings.profile
        ))
        .await?;
        self.open_profile_link(shortcode, false, Some(allow_skip))
            .await
    }
    async fn open_profile_link(
        &mut self,
        shortcode: &str,
        require_profile_route: bool,
        worklist_absence_skip: Option<bool>,
    ) -> Result<()> {
        let result = async {
            scripts::anchor(&self.settings.profile, shortcode, false)?;
            let previous = self.profile_link_shortcode().map(str::to_owned);
            self.provenance = None;
            self.pipe
                .progress(crate::progress::Update::Phase(
                    crate::progress::Phase::Posts,
                ))
                .await?;
            self.pipe
                .news(
                    News::PostOpened,
                    None,
                    "Opening the next eligible post through its profile link.",
                    false,
                )
                .await?;
            let profile_url = format!("https://www.instagram.com/{}/", self.settings.profile);
            let mut return_failure = None;
            let status = self.status().await?;
            if status_route(&status).as_deref() != Some(&profile_url) {
                if require_profile_route {
                    self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if let Some(previous) = previous {
                    self.pipe
                        .event("Returning from the open post to its profile grid.", false)
                        .await?;
                    self.action_pause(Action::Profile).await?;
                    let returned = self
                        .act(
                            Action::Profile,
                            &scripts::history(&self.settings.profile, &previous)?,
                        )
                        .await;
                    match returned {
                        Ok(value) if value == "back_started" => {
                            match self.ready(&profile_url).await {
                                Ok(()) => {}
                                Err(error)
                                    if matches!(
                                        error.kind,
                                        Kind::Navigation | Kind::EmptyDocument
                                    ) =>
                                {
                                    self.pipe.event("Acknowledged profile return is not ready; reacquiring its grid.", true).await?;
                                    return_failure = Some(error);
                                }
                                Err(error) => return Err(error),
                            }
                        }
                        Err(error) if error.kind == Kind::PipeTimeout => {
                            self.reconcile_navigation(&profile_url, error).await?;
                        }
                        Ok(value) if matches!(value.as_str(), "wrong_page" | "unavailable") => {
                            let reason = if value == "wrong_page" {
                                "wrong_page"
                            } else {
                                "unavailable"
                            };
                            let _ = self
                                .pipe
                                .event(
                                    &format!("Browser refusal: history_return; reason={reason}."),
                                    true,
                                )
                                .await;
                            self.navigate(&profile_url).await?;
                        }
                        Ok(_) => {
                            let _ = self
                                .pipe
                                .event(
                                    "Browser refusal: history_return; reason=unclassified_reply.",
                                    true,
                                )
                                .await;
                            return Err(Error::new(Kind::Protocol));
                        }
                        Err(error) => return Err(error),
                    }
                } else {
                    self.navigate(&profile_url).await?;
                }
            }
            let mut grid = if require_profile_route {
                self.grid().await?
            } else {
                self.reacquire_profile_grid(return_failure).await?
            };
            let start_scroll = grid.scroll;
            let start_height = grid.height;
            let mut restore_to = self.grid_restoration_target(shortcode, &grid);
            let mut restoration_finished = false;
            let mut admission =
                ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
            let mut bottom_wait = None;
            let mut direction = "up";
            let mut reversed = false;
            let mut mutations = 0;
            let mut last_anchor;
            let mut exit_reason = "deadline";
            let mut profile_reloaded = false;
            let mut reconciled_anchor = None;
            let mut sampled_target: Option<(u64, f64)> = None;
            let mut sampled_seek_used = false;
            let mut last_stage = if restore_to.is_some() {
                "Restoring profile grid position"
            } else {
                "Searching profile grid"
            };
            self.search_status(last_stage, &grid, mutations).await?;
            let mut last_status = Instant::now();
            loop {
                let status = self.status().await?;
                if require_profile_route && status_route(&status).as_deref() != Some(&profile_url) {
                    self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                let state = match reconciled_anchor.take() {
                    Some(state) => state,
                    None => {
                        self.evaluate(&scripts::anchor(&self.settings.profile, shortcode, false)?)
                            .await?
                    }
                };
                last_anchor = match state.as_str() {
                    "found" => "found",
                    "not_found" => "not_found",
                    "above" => "above",
                    "below" => "below",
                    "loading" => "loading",
                    _ => "unclassified",
                };
                if state == "found" {
                    self.action_pause(Action::Navigation).await?;
                    let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
                    let result = self
                        .act(
                            Action::Navigation,
                            &scripts::anchor(&self.settings.profile, shortcode, true)?,
                        )
                        .await;
                    let url = format!("https://www.instagram.com/p/{shortcode}/");
                    let profile_click_acknowledged = match result {
                        Ok(value) if value == "clicked" => {
                            self.ready(&url).await?;
                            true
                        }
                        Err(error) if error.kind == Kind::PipeTimeout => {
                            // A click with an unknown acknowledgement is reconciled only by reads.
                            self.reconcile_navigation(&url, error).await?;
                            false
                        }
                        Ok(value)
                            if matches!(
                                value.as_str(),
                                "not_found" | "above" | "below" | "loading"
                            ) =>
                        {
                            if admission.expired(self.budget_pauses()) {
                                break;
                            }
                            self.wait(self.settings.poll).await?;
                            continue;
                        }
                        Ok(value)
                            if matches!(
                                value.as_str(),
                                "wrong_page" | "ambiguous" | "not_visible"
                            ) =>
                        {
                            let reason = anchor_refusal_reason(&value);
                            let _ = self
                                .pipe
                                .event(
                                    &format!("Browser refusal: anchor_click; reason={reason}."),
                                    true,
                                )
                                .await;
                            return Err(Error::new(Kind::Validation));
                        }
                        Ok(_) => {
                            let _ = self
                                .pipe
                                .event(
                                    "Browser refusal: anchor_click; reason=unclassified_reply.",
                                    true,
                                )
                                .await;
                            return Err(Error::new(Kind::Protocol));
                        }
                        Err(error) => return Err(error),
                    };
                    self.remaining_dwell(dwell_end).await?;
                    self.provenance = Some(PostProvenance {
                        shortcode: shortcode.to_owned(),
                        profile: self.settings.profile.clone(),
                        generation: self.generation,
                        entry: PostEntry::ProfileLink,
                        profile_click_acknowledged,
                        association_capture_pending: true,
                        association: None,
                    });
                    self.remember_post_grid_position(shortcode, grid.scroll);
                    self.grid_position = Some(GridPositionHint {
                        generation: self.generation,
                        profile: self.settings.profile.clone(),
                        scroll: grid.scroll,
                    });
                    return Ok(());
                }
                if matches!(state.as_str(), "wrong_page" | "ambiguous" | "not_visible") {
                    let reason = anchor_refusal_reason(&state);
                    let _ = self
                        .pipe
                        .event(
                            &format!("Browser refusal: anchor_probe; reason={reason}."),
                            true,
                        )
                        .await;
                    return Err(Error::new(Kind::Validation));
                }
                if !matches!(state.as_str(), "not_found" | "above" | "below" | "loading") {
                    let _ = self
                        .pipe
                        .event(
                            "Browser refusal: anchor_probe; reason=unclassified_reply.",
                            true,
                        )
                        .await;
                    return Err(Error::new(Kind::Protocol));
                }
                if mutations >= self.settings.max_scrolls || admission.expired(self.budget_pauses())
                {
                    if mutations >= self.settings.max_scrolls {
                        exit_reason = "max_scrolls";
                    }
                    break;
                }
                if state == "loading" {
                    self.wait(self.settings.poll).await?;
                    continue;
                }
                if state != "not_found"
                    || restore_to.is_some_and(|target| (grid.scroll - target).abs() <= 1.0)
                {
                    // Current exact-anchor geometry takes precedence over an old
                    // position hint, which never authorizes a click or transfer.
                    restoration_finished |= restore_to.is_some();
                    restore_to = None;
                }
                let seek_target = restore_to
                    .map(|target| target.min(grid.max_scroll))
                    .filter(|target| (grid.scroll - *target).abs() > 1.0);
                // A verified intermediate tile can disappear before the settled
                // read. Its offset is only a one-use hint for a fresh anchor read.
                let sampled_seek =
                    if state == "not_found" && restore_to.is_none() && !sampled_seek_used {
                        sampled_target
                            .take()
                            .filter(|(generation, offset)| {
                                *generation == self.generation
                                    && (0.0..=grid.max_scroll).contains(offset)
                                    && (grid.scroll - *offset).abs() > 1.0
                            })
                            .map(|(_, offset)| offset)
                    } else {
                        None
                    };
                direction = match state.as_str() {
                    "above" => "up",
                    "below" => "down",
                    _ => direction,
                };
                if let Some(target) = restore_to {
                    direction = if target < grid.scroll { "up" } else { "down" };
                } else if sampled_seek.is_none() && direction == "up" && grid.scroll <= 1.0 {
                    if reversed {
                        exit_reason = "top_revisited";
                        break;
                    }
                    direction = "down";
                    reversed = true;
                }
                if sampled_seek.is_none() && direction == "down" && grid.bottom {
                    if last_stage != "Waiting for profile grid" {
                        self.search_status("Waiting for profile grid", &grid, mutations)
                            .await?;
                        last_stage = "Waiting for profile grid";
                        last_status = Instant::now();
                    }
                    let deadline = bottom_wait.get_or_insert_with(|| {
                        ReadinessDeadline::new(self.settings.media, self.budget_pauses())
                    });
                    let growth = self
                        .wait_for_grid_growth(&grid, deadline, mutations, &mut last_status, |_| {})
                        .await?;
                    if growth.is_none() {
                        // The last admitted grid read may finish after the hydration
                        // deadline while making the target available. Reconcile by
                        // a fresh exact-anchor read before any reload or deferral.
                        let observed = self
                            .evaluate(&scripts::anchor(&self.settings.profile, shortcode, false)?)
                            .await?;
                        if observed != "not_found" {
                            if matches!(observed.as_str(), "found" | "above" | "below") {
                                grid = self.grid().await?;
                            }
                            reconciled_anchor = Some(observed);
                            continue;
                        }
                    }
                    match growth {
                        Some(current) => {
                            grid = current;
                            admission = ReadinessDeadline::new(
                                self.settings.navigation,
                                self.budget_pauses(),
                            );
                            continue;
                        }
                        None if admission.expired(self.budget_pauses()) => {
                            break;
                        }
                        None if restore_to.is_some() => {
                            // A stable loaded edge cannot establish the remembered
                            // depth. Abandon it once and search the observed grid;
                            // a later fresh-profile recovery must not replay it.
                            self.forget_post_grid_position(shortcode);
                            restore_to = None;
                            restoration_finished = true;
                            direction = "up";
                            reversed = false;
                            admission = ReadinessDeadline::new(
                                self.settings.navigation,
                                self.budget_pauses(),
                            );
                            continue;
                        }
                        None if state == "not_found"
                            && !profile_reloaded
                            && mutations < self.settings.max_scrolls =>
                        {
                            self.cancellation.check()?;
                            profile_reloaded = true;
                            self.pipe.news(News::ListAgain,None,
                            "Waiting for profile grid: reloading the exact profile once after its current bottom omitted the target.",
                            false,
                        ).await?;
                            // This one guarded fresh document has its own readiness
                            // proof. Do not route failures through navigation retry
                            // recovery or replay an ambiguous reload acknowledgment.
                            self.reload(&profile_url).await?;
                            grid = self.grid().await?;
                            sampled_target = None;
                            restore_to = if restoration_finished {
                                None
                            } else {
                                self.grid_restoration_target(shortcode, &grid)
                            };
                            direction = "up";
                            reversed = false;
                            bottom_wait = None;
                            admission = ReadinessDeadline::new(
                                self.settings.navigation,
                                self.budget_pauses(),
                            );
                            last_stage = if restore_to.is_some() {
                                "Restoring profile grid position"
                            } else {
                                "Searching profile grid"
                            };
                            self.search_status(last_stage, &grid, mutations).await?;
                            last_status = Instant::now();
                            continue;
                        }
                        None => {
                            exit_reason = "bottom";
                            break;
                        }
                    }
                }
                // Admission bounds new mutations; this admitted step owns its complete read-only proof.
                if admission.expired(self.budget_pauses()) {
                    break;
                }
                let stage = if seek_target.is_some() || sampled_seek.is_some() {
                    "Restoring profile grid position"
                } else {
                    "Searching profile grid"
                };
                if stage != last_stage || last_status.elapsed() >= Duration::from_secs(5) {
                    self.search_status(stage, &grid, mutations).await?;
                    last_stage = stage;
                    last_status = Instant::now();
                }
                mutations += 1;
                let current = if let Some(target) = sampled_seek {
                    sampled_seek_used = true;
                    self.seek_grid_position(&grid, target, GridMotion::RecheckPosition)
                        .await?
                } else {
                    let (script, motion) = if let Some(target) = seek_target {
                        (
                            scripts::seek(&self.settings.profile, target)?,
                            GridMotion::RestorePosition,
                        )
                    } else {
                        (
                            scripts::search(&self.settings.profile, direction)?,
                            GridMotion::Search,
                        )
                    };
                    let generation = self.generation;
                    sampled_target = None;
                    self.scroll_script(&grid, &script, motion, |sample| {
                        if !sampled_seek_used
                            && sample.observations.iter().any(|member| {
                                member.shortcode == shortcode
                                    && member.membership_state == MembershipState::Verified
                            })
                        {
                            sampled_target = Some((generation, sample.scroll));
                        }
                    })
                    .await?
                };
                if sampled_seek.is_none() && grid_changed(&grid, &current) {
                    // Verified search progress admits another bounded step. A long
                    // profile must not spend one navigation budget across all its
                    // successful scrolls; max_scrolls still bounds the whole search.
                    // Neither a loading probe nor an unchanged edge renews readiness.
                    admission =
                        ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
                }
                if sampled_seek.is_none() && (current.scroll - grid.scroll).abs() > 1.0 {
                    bottom_wait = None;
                }
                if restore_to.is_some_and(|target| (current.scroll - target).abs() <= 1.0) {
                    // A temporary loaded edge does not consume a deeper hint.
                    // Reaching its actual depth admits ordinary bounded search.
                    self.forget_post_grid_position(shortcode);
                    restore_to = None;
                    restoration_finished = true;
                    direction = "up";
                    reversed = false;
                }
                grid = current;
                if last_status.elapsed() >= Duration::from_secs(5) {
                    self.search_status(stage, &grid, mutations).await?;
                    last_stage = stage;
                    last_status = Instant::now();
                }
            }
            // Grid validation already requires finite nonnegative geometry <= 1e12.
            let geometry = |value: f64| value.round() as u64;
            self.pipe.trace(
                "navigation",
                "fail",
                "warning",
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({
                    "phase":"anchor_search", "mode":"profile_link", "outcome":"exhausted",
                    "anchor_result":last_anchor, "search_stop":exit_reason,
                    "search_scrolls":mutations.min(1_000_000), "search_direction":direction,
                    "direction_reversed":reversed, "profile_reloaded":profile_reloaded,
                    "start_scroll_y":geometry(start_scroll), "start_grid_height":geometry(start_height),
                    "end_scroll_y":geometry(grid.scroll), "end_grid_height":geometry(grid.height)
                }),
                None,
            );
            let _ = self.pipe.event(&format!(
            "Browser failure: anchor_search; last={last_anchor}; budget={exit_reason}; scrolls={}; direction={direction}; reversed={reversed}; start_y={}; start_height={}; end_y={}; end_height={}.",
            mutations.min(1_000_000), geometry(start_scroll), geometry(start_height),
            geometry(grid.scroll), geometry(grid.height)
        ), true).await;
            if let Some(allow_skip) = worklist_absence_skip
                && exit_reason == "bottom"
                && profile_reloaded
                && last_anchor == "not_found"
            {
                self.cancellation.check()?;
                // Revalidate the exact healthy profile and absent link on
                // its current document before granting a terminal outcome.
                let deadline = Instant::now() + Duration::from_secs_f64(self.settings.navigation);
                if self.short_profile_status(deadline, &profile_url).await?
                    && self
                        .short_profile_evaluate(
                            deadline,
                            &profile_url,
                            &scripts::anchor(&self.settings.profile, shortcode, false)?,
                        )
                        .await?
                        .as_deref()
                        == Some("not_found")
                {
                    return Err(Error::settled_missing_profile_link(allow_skip));
                }
            }
            Err(Error::new(Kind::Navigation))
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub async fn publication(&mut self, shortcode: &str) -> Result<String> {
        let result = async {
            let expected = format!("https://www.instagram.com/p/{shortcode}/");
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut reentered = false;
            let mut last_loading_reason = None;
            let mut waiting_for_collaborators = false;
            let mut collaborator_association: Option<PostAssociation> = None;
            loop {
                let status = self.status().await?;
                let route = status_route(&status);
                if (collaborator_association.is_some() || waiting_for_collaborators)
                    && route.as_deref() != Some(expected.as_str())
                {
                    self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if route.as_deref().is_some_and(|route| route != expected) {
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                if waiting_for_collaborators && deadline.expired(self.budget_pauses()) {
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                let v = self
                    .json(&scripts::publication_with_association(
                        &self.settings.profile,
                        shortcode,
                        self.profile_link_shortcode() == Some(shortcode),
                        collaborator_association
                            .as_ref()
                            .or_else(|| self.post_association(shortcode)),
                    )?)
                    .await?;
                if waiting_for_collaborators && deadline.expired(self.budget_pauses()) {
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if matches!(
                    v["kind"].as_str(),
                    Some("wrong_page" | "wrong_owner" | "collaborator_summary")
                ) && v.as_object().is_none_or(|object| object.len() != 1)
                {
                    return Err(Error::new(Kind::Protocol));
                }
                if v["kind"] == "wrong_page" {
                    if collaborator_association.is_some() || waiting_for_collaborators {
                        self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                        return Err(Error::new(Kind::Validation));
                    }
                    let status = self.status().await?;
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                if v["kind"] == "wrong_owner" {
                    // The original author can render before the summary and
                    // its publication evidence. Only an acknowledged visit may
                    // wait for those reads, and it still grants no association.
                    if collaborator_association.is_none()
                        && route.as_deref() == Some(expected.as_str())
                        && self.collaborator_capture_pending(shortcode)
                        && !deadline.expired(self.budget_pauses())
                    {
                        if !waiting_for_collaborators {
                            self.trace_publication(shortcode, "observe", "wrong_owner", "unknown");
                        }
                        waiting_for_collaborators = true;
                        self.wait(self.settings.poll).await?;
                        continue;
                    }
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if v["kind"] == "collaborator_summary" {
                    collaborator_association = Some(
                        self.resolve_collaborator_association(
                            shortcode,
                            &expected,
                            waiting_for_collaborators.then_some(&mut deadline),
                        )
                        .await?,
                    );
                    waiting_for_collaborators = false;
                    continue;
                }
                if v["kind"] == "publication" {
                    if let Err(error) = owners(&v, &self.settings.profile) {
                        let reason = if v["owners"]
                            .as_array()
                            .is_some_and(|owners| !owners.is_empty())
                        {
                            "wrong_owner"
                        } else {
                            "missing_post_owner"
                        };
                        self.trace_publication(shortcode, "refuse", reason, "rejected");
                        return Err(error);
                    }
                    let candidates = v["candidates"]
                        .as_array()
                        .filter(|v| !v.is_empty())
                        .ok_or_else(|| Error::new(Kind::Protocol))?;
                    let mut instants = BTreeSet::new();
                    for c in candidates {
                        if !matches!(
                            c["source"].as_str(),
                            Some("permalink_time" | "structured_meta")
                        ) {
                            return Err(Error::new(Kind::Protocol));
                        }
                        let timestamp = c["timestamp"]
                            .as_str()
                            .ok_or_else(|| Error::new(Kind::Protocol))?;
                        let parsed = chrono::DateTime::parse_from_rfc3339(timestamp)
                            .map_err(|_| Error::new(Kind::Publication))?;
                        instants.insert(
                            parsed
                                .with_timezone(&chrono::Utc)
                                .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
                        );
                    }
                    if instants.len() == 1 {
                        let published = instants
                            .into_iter()
                            .next()
                            .ok_or_else(|| Error::new(Kind::Publication))?;
                        if let Some(association) = collaborator_association.take() {
                            if let Err(error) = association.verify_publication(&published) {
                                self.trace_publication(
                                    shortcode,
                                    "refuse",
                                    "association_invalid",
                                    "rejected",
                                );
                                return Err(error);
                            }
                            let proof = self
                                .provenance
                                .as_mut()
                                .ok_or_else(|| Error::new(Kind::Validation))?;
                            proof.association = Some(association);
                            return Ok(published);
                        }
                        if self.profile_link_shortcode() == Some(shortcode)
                            && self
                                .provenance
                                .as_ref()
                                .is_some_and(|proof| proof.association_capture_pending)
                        {
                            if let Some(proof) = self.provenance.as_mut() {
                                proof.association_capture_pending = false;
                            }
                            let captured = async {
                                let capture = self
                                    .evaluate(&scripts::association(
                                        &self.settings.profile,
                                        shortcode,
                                    )?)
                                    .await?;
                                parse_post_association(
                                    &capture,
                                    &self.settings.profile,
                                    shortcode,
                                    &published,
                                )
                            }
                            .await;
                            let association = match captured {
                                Ok(association) => association,
                                Err(error) => {
                                    if matches!(error.kind, Kind::Validation | Kind::Protocol) {
                                        self.trace_publication(
                                            shortcode,
                                            "refuse",
                                            "association_invalid",
                                            "rejected",
                                        );
                                    }
                                    self.provenance = None;
                                    return Err(error);
                                }
                            };
                            if let Some(proof) = self.provenance.as_mut() {
                                proof.association = association;
                            }
                        }
                        return Ok(published);
                    }
                } else if v["kind"] == "loading" {
                    let reason = match v["reason"].as_str() {
                        Some("missing_post_owner") => Some("missing_post_owner"),
                        Some("association_invalid") => Some("association_invalid"),
                        Some("owner_conflict") => Some("owner_conflict"),
                        _ => None,
                    };
                    if let Some(reason) = reason
                        && last_loading_reason != Some(reason)
                    {
                        self.trace_publication(shortcode, "observe", reason, "unknown");
                    }
                    last_loading_reason = reason;
                } else {
                    return Err(Error::new(Kind::Protocol));
                }
                if deadline.expired(self.budget_pauses()) {
                    return Err(Error::new(Kind::Publication));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::Publication))
    }

    async fn resolve_collaborator_association(
        &mut self,
        shortcode: &str,
        expected: &str,
        mut deadline: Option<&mut ReadinessDeadline>,
    ) -> Result<PostAssociation> {
        if !self.collaborator_capture_pending(shortcode) {
            self.trace_publication(shortcode, "refuse", "association_invalid", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        // A rest has to be over before the time limit of the script is fixed.
        self.admit(Action::Carousel).await?;
        let status = self.status().await?;
        if status_route(&status).as_deref() != Some(expected) {
            self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        let readiness_cutoff_unix_ms = if let Some(deadline) = deadline.as_deref_mut() {
            let wall_time = SystemTime::now();
            let remaining = deadline.remaining(self.budget_pauses());
            if remaining.as_millis() == 0 {
                self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                return Err(Error::new(Kind::Validation));
            }
            // Capture an absolute cutoff before dispatch. Host queueing cannot
            // renew the remaining monotonic readiness allowance.
            Some(
                wall_time
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|elapsed| elapsed.checked_add(remaining))
                    .and_then(|cutoff| u64::try_from(cutoff.as_millis()).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
            )
        } else {
            None
        };
        let script = scripts::resolve_collaborators(
            &self.settings.profile,
            shortcode,
            readiness_cutoff_unix_ms,
        )?;
        let proof = self
            .provenance
            .as_mut()
            .ok_or_else(|| Error::new(Kind::Validation))?;
        proof.association_capture_pending = false;
        let result = async {
            let raw = self.act(Action::Carousel, &script).await?;
            let (value, facts) = collaborator_resolver_reply(&raw)?;
            let association = parse_association_value(&value, &self.settings.profile, shortcode)
                .and_then(|tuple| tuple.ok_or_else(|| Error::new(Kind::Validation)));
            if let (Err(_), Some(facts)) = (&association, facts) {
                self.pipe.trace(
                    "navigation",
                    "observe",
                    "warning",
                    json!({"shortcode":shortcode,"generation":self.generation}),
                    facts,
                    None,
                );
            }
            if association.is_ok()
                && deadline.is_some_and(|deadline| deadline.expired(self.budget_pauses()))
            {
                return Err(Error::new(Kind::Validation)
                    .at_local_operation(LocalOperation::CollaboratorVerification));
            }
            association.map_err(|error| {
                if error.kind == Kind::Validation
                    && matches!(value["kind"].as_str(), Some("missing" | "wrong_page"))
                {
                    return error.at_local_operation(LocalOperation::CollaboratorVerification);
                }
                error
            })
        }
        .await;
        if let Err(error) = &result {
            let reason = if error.kind == Kind::PipeTimeout {
                "unknown_acknowledgement"
            } else {
                "association_invalid"
            };
            self.trace_publication(shortcode, "refuse", reason, "rejected");
            self.provenance = None;
        }
        result
    }

    async fn reenter_publication(
        &mut self,
        shortcode: &str,
        status: &Value,
        reentered: bool,
    ) -> Result<()> {
        let selected_profile = format!("https://www.instagram.com/{}/", self.settings.profile);
        let acknowledged = self.acknowledged_profile_link(shortcode);
        if !acknowledged || status_route(status).as_deref() != Some(&selected_profile) {
            self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        if reentered {
            self.trace_publication(shortcode, "refuse", "wrong_page", "deferred");
            return Err(Error::new(Kind::Publication));
        }
        self.trace_publication(shortcode, "decision", "wrong_page", "unknown");
        self.open_profile_link(shortcode, true, None).await
    }

    fn trace_publication(&self, shortcode: &str, event: &str, reason: &str, outcome: &str) {
        self.pipe.trace(
            "navigation",
            event,
            "warning",
            json!({"shortcode":shortcode,"generation":self.generation}),
            json!({"phase":"publication","reason":reason,"outcome":outcome,
                "profile_proven":self.profile_link_shortcode()==Some(shortcode),
                "association_present":self.post_association(shortcode).is_some()}),
            None,
        );
    }
    pub async fn media(&mut self, shortcode: &str, previous: Option<&str>) -> Result<Media> {
        self.observe_media(shortcode, previous, false)
            .await?
            .ok_or_else(|| Error::new(Kind::Protocol))
    }
    async fn observe_media(
        &mut self,
        shortcode: &str,
        previous: Option<&str>,
        independent_entry: bool,
    ) -> Result<Option<Media>> {
        let trace_started = Instant::now();
        let mut early_rejection = None;
        let result = async {
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut prior: Option<Media> = None;
            let mut preparation_attempted = false;
            let mut unknown_preparation = None;
            let mut trace_reason = None;
            loop {
                self.status().await?;
                // Only the entry read may request guarded profile navigation.
                // Subsequent media reads use the established provenance mode.
                let observation_script = if independent_entry {
                    scripts::worklist_media(&self.settings.profile, shortcode)?
                } else {
                    scripts::media_with_association(
                        &self.settings.profile,
                        shortcode,
                        self.profile_link_shortcode() == Some(shortcode),
                        self.post_association(shortcode),
                    )?
                };
                let v = self.json(&observation_script).await?;
                // This local value belongs only to this poll; an absent or
                // malformed diagnostic cannot retain an earlier observation.
                let diagnostic = media_failure_diagnostic(&v);
                let last_reason;
                if independent_entry && matches!(v["kind"].as_str(), Some("loading" | "wrong_page"))
                {
                    validate_independent_refusal(&v)
                        .inspect_err(|_| early_rejection = Some("invalid_fields"))?;
                }
                if v["kind"] == "wrong_page" {
                    early_rejection = Some("wrong_page");
                    return Err(Error::new(Kind::Validation));
                }
                if matches!(v["kind"].as_str(), Some("photo" | "video")) {
                    let current =
                        validate_media(&v, &self.settings.profile).inspect_err(|error| {
                            early_rejection = Some(if error.kind == Kind::Validation {
                                "wrong_owner"
                            } else {
                                "invalid_fields"
                            });
                        })?;
                    let changed =
                        previous.is_none_or(|s| !scripts::equivalent(s, &current.signature));
                    if changed
                        && prior.as_ref().is_some_and(|p| {
                            p.kind == current.kind
                                && p.next == current.next
                                && scripts::equivalent(&p.signature, &current.signature)
                        })
                    {
                        self.pipe.trace("carousel","end","info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"media_readiness","kind":current.kind,"next":current.next,"signature_equal":previous.is_some_and(|s|scripts::equivalent(s,&current.signature)),"raw_signature_equal":previous.is_some_and(|s|s==current.signature),"prepared":preparation_attempted,"outcome":"accepted"}),Some(trace_started.elapsed()));
                        return Ok(Some(current));
                    }
                    last_reason = if !changed {
                        "unchanged_slide"
                    } else if prior.is_some() {
                        "unstable_media"
                    } else {
                        "awaiting_stability"
                    };
                    prior = Some(current);
                } else if v["kind"] != "loading" {
                    early_rejection = Some("invalid_fields");
                    return Err(Error::new(Kind::Protocol));
                } else {
                    if independent_entry {
                        if let Some(kind) = independent_owner_rejection(&v) {
                            early_rejection = MEDIA_FAILURE_REASONS
                                .iter()
                                .copied()
                                .find(|reason| v["diagnostic"]["reason"] == *reason);
                            return Err(Error::new(kind));
                        }
                        if independent_owner_unavailable(&v) {
                            if let Some(error) = unknown_preparation.take() {
                                return Err(error);
                            }
                            return Ok(None);
                        }
                    }
                    last_reason = media_loading_reason(&v);
                    if matches!(
                        last_reason,
                        "native_media_unavailable" | "carousel_control_not_visible"
                    ) && !preparation_attempted
                        && !deadline.expired(self.budget_pauses())
                    {
                        self.admit(Action::Carousel).await?;
                        // Activation is not media proof. An unknown acknowledgement
                        // permits only fresh reads, never another click in this call.
                        preparation_attempted = true;
                        prior = None;
                        let preparation = self
                            .act(
                                Action::Carousel,
                                &scripts::prepare_media_with_association(
                                    &self.settings.profile,
                                    shortcode,
                                    self.profile_link_shortcode() == Some(shortcode),
                                    self.post_association(shortcode),
                                )?,
                            )
                            .await;
                        self.pipe.trace("carousel",if preparation.is_ok(){"decision"}else{"refuse"},"info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"operation":"prepare","phase":"prepare","reason":preparation.as_ref().map_or("unknown_acknowledgement",|reply|crate::trace::reason(reply)),"unknown_ack":preparation.as_ref().err().is_some_and(|error|error.kind==Kind::PipeTimeout),"profile_proven":self.profile_link_shortcode()==Some(shortcode),"association_present":self.post_association(shortcode).is_some()}),None);
                        match preparation {
                            Ok(reply) if reply == "prepared" => {
                                self.pipe.event(
                                    "Activated the visible post video Play control; waiting for verified media.",
                                    false,
                                ).await?;
                            }
                            Ok(reply) if reply == "revealed" => {
                                self.pipe.event(
                                    "Revealed the owned carousel Next control; verifying the current slide before advancing.",
                                    false,
                                ).await?;
                            }
                            Ok(reply) if reply == "photo_revealed" => {
                                self.pipe.event(
                                    "Revealed the current post photo vertically; waiting for fresh verified media.",
                                    false,
                                ).await?;
                            }
                            Ok(reply)
                                if matches!(
                                    reply.as_str(),
                                    "missing" | "ambiguous" | "not_visible"
                                ) =>
                            {
                                let diagnostic = match reply.as_str() {
                                    "missing" => PreparationDiagnostic::Missing,
                                    "ambiguous" => PreparationDiagnostic::Ambiguous,
                                    _ => PreparationDiagnostic::NotVisible,
                                };
                                let _ = self.pipe.event(diagnostic.message(), true).await;
                            }
                            Ok(reply) if matches!(reply.as_str(), "wrong_page" | "wrong_owner") => {
                                early_rejection = Some(if reply == "wrong_page" {
                                    "wrong_page"
                                } else {
                                    "wrong_owner"
                                });
                                return Err(Error::new(Kind::Validation));
                            }
                            Ok(_) => return Err(Error::new(Kind::Protocol)),
                            Err(error) if error.kind == Kind::PipeTimeout => {
                                if independent_entry {
                                    unknown_preparation = Some(error);
                                }
                                let _ = self
                                    .pipe
                                    .event(
                                        PreparationDiagnostic::UnknownAcknowledgement.message(),
                                        true,
                                    )
                                    .await;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                }
                if trace_reason != Some(last_reason) {
                    trace_reason = Some(last_reason);
                    let mut facts = json!({"phase":"media_readiness","reason":last_reason,"prepared":preparation_attempted,"profile_proven":self.profile_link_shortcode()==Some(shortcode),"association_present":self.post_association(shortcode).is_some()});
                    for (source, target) in [
                        ("scrollY", "scroll_y"),
                        ("viewportHeight", "viewport_height"),
                        ("mediaCount", "media_count"),
                    ] {
                        if let Some(n) = v["diagnostic"][source]
                            .as_f64()
                            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 1_000_000_000.0)
                        {
                            facts[target] = json!(n.round() as u64);
                        }
                    }
                    self.pipe.trace(
                        "carousel",
                        "observe",
                        "info",
                        json!({"shortcode":shortcode,"generation":self.generation}),
                        facts,
                        None,
                    );
                    if let Some(reason) = v["diagnostic"]["reason"].as_str() {
                        self.pipe.trace("carousel","observe","info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"media_readiness","reason":crate::trace::reason(reason)}),None);
                    }
                }
                if deadline.expired(self.budget_pauses()) {
                    self.pipe.trace("carousel","fail","warning",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"media_readiness","reason":last_reason,"prepared":preparation_attempted,"unknown_ack":unknown_preparation.is_some()}),Some(trace_started.elapsed()));
                    let mut message = format!(
                        "Browser failure: media_readiness; reason={last_reason}; expects_change={}.",
                        previous.is_some()
                    );
                    if let Some(diagnostic) = diagnostic {
                        message.push_str(&format!(
                            " {diagnostic}; preparation_attempted={preparation_attempted}; profile_proven={}; association_present={}.",
                            self.profile_link_shortcode() == Some(shortcode),
                            self.post_association(shortcode).is_some()
                        ));
                    }
                    let _ = self.pipe.event(&message, true).await;
                    return Err(unknown_preparation.unwrap_or_else(|| Error::new(Kind::Media)));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        let outcome = result.await;
        if let Err(error) = &outcome {
            let mut facts =
                json!({"phase":"media_readiness","kind":crate::trace::kind(error.kind)});
            if independent_entry && let Some(reason) = early_rejection {
                facts["mode"] = json!("direct_worklist");
                facts["reason"] = json!(reason);
            }
            self.pipe.trace(
                "carousel",
                "fail",
                "warning",
                json!({"shortcode":shortcode,"generation":self.generation}),
                facts,
                Some(trace_started.elapsed()),
            );
        }
        outcome.map_err(|error: Error| error.at_local_operation(LocalOperation::MediaObservation))
    }
    pub async fn next(&mut self, shortcode: &str, signature: &str) -> Result<String> {
        let result = async {
            self.action_pause(Action::Carousel).await?;
            self.status().await?;
            let result = self
                .act(
                    Action::Carousel,
                    &scripts::next_with_association(
                        &self.settings.profile,
                        shortcode,
                        signature,
                        self.profile_link_shortcode() == Some(shortcode),
                        self.post_association(shortcode),
                    )?,
                )
                .await?;
            if !matches!(
                result.as_str(),
                "clicked"
                    | "already_changed"
                    | "missing"
                    | "ambiguous"
                    | "wrong_page"
                    | "wrong_owner"
            ) {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(result)
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::MediaObservation))
    }
}
fn codes(g: &Grid) -> BTreeSet<&str> {
    g.observations
        .iter()
        .map(|o| o.shortcode.as_str())
        .collect()
}
/// New rows, or an end of the page that is not the end anymore.
fn grid_grew(before: &Grid, current: &Grid) -> bool {
    !current.bottom
        || current.height > before.height + 1.0
        || !codes(current).is_subset(&codes(before))
        || current.unresolved_members.iter().any(|member| {
            !before
                .observations
                .iter()
                .chain(&before.unresolved_members)
                .any(|prior| prior.shortcode == member.shortcode)
        })
}
fn grid_changed(before: &Grid, current: &Grid) -> bool {
    (current.scroll - before.scroll).abs() > 1.0
        || current.height != before.height
        || codes(current) != codes(before)
}
fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1e12)
        .ok_or_else(|| Error::new(Kind::Protocol))
}
pub fn validate_grid(v: &Value, profile: &str) -> Result<Grid> {
    let keys = [
        "kind",
        "links",
        "observations",
        "unresolvedMembers",
        "coverageIncomplete",
        "postObservationCount",
        "profilePostCount",
        "height",
        "scrollY",
        "viewport",
        "maxScroll",
        "bottom",
    ];
    if v["kind"] != "grid"
        || v.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        })
    {
        return Err(Error::new(Kind::Protocol));
    }
    let profile_post_count = if v["profilePostCount"].is_null() {
        None
    } else {
        Some(
            v["profilePostCount"]
                .as_u64()
                .filter(|value| *value <= 1_000_000_000)
                .ok_or_else(|| Error::new(Kind::Protocol))?,
        )
    };
    let raw = v["observations"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let links = v["links"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let unresolved = v["unresolvedMembers"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let coverage_incomplete = v["coverageIncomplete"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if raw.len() != links.len()
        || v["postObservationCount"].as_u64() != Some(raw.len() as u64)
        || raw.len().saturating_add(unresolved.len()) > 10000
    {
        return Err(Error::new(Kind::Protocol));
    }
    let mut seen = BTreeSet::new();
    let mut positions = BTreeSet::new();
    let mut observations = Vec::new();
    for (index, o) in raw.iter().enumerate() {
        let keys = ["url", "pin_state", "owner", "ownership", "position"];
        if o.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        }) || o["owner"] != profile
            || o["ownership"] != "exact_profile_grid"
            || !matches!(
                o["pin_state"].as_str(),
                Some("pinned" | "unpinned" | "unknown")
            )
            || o["url"] != links[index]
        {
            return Err(Error::new(Kind::Protocol));
        }
        let raw_url = o["url"]
            .as_str()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let url = canonical_url(raw_url, false)?;
        let shortcode = url
            .strip_prefix("https://www.instagram.com/p/")
            .and_then(|path| path.strip_suffix('/'))
            .filter(|code| !code.is_empty())
            .ok_or_else(|| Error::new(Kind::Protocol))?
            .to_owned();
        if url != raw_url {
            return Err(Error::new(Kind::Protocol));
        }
        if !seen.insert(shortcode.clone()) {
            return Err(Error::new(Kind::Protocol));
        }
        let position = o["position"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        if !positions.insert(position) {
            return Err(Error::new(Kind::Protocol));
        }
        observations.push(Observation {
            shortcode,
            pin_state: o["pin_state"].as_str().unwrap_or("unknown").to_owned(),
            position,
            membership_state: MembershipState::Verified,
        });
    }
    let mut unresolved_members = Vec::new();
    for member in unresolved {
        let keys = ["shortcode", "position", "pin_state", "reason"];
        let shortcode = member["shortcode"]
            .as_str()
            .filter(|code| {
                !code.is_empty()
                    && code.len() <= 64
                    && code
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let position = member["position"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        if member.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        }) || member["reason"] != "grid_membership_unresolved"
            || !matches!(
                member["pin_state"].as_str(),
                Some("pinned" | "unpinned" | "unknown")
            )
            || !seen.insert(shortcode.to_owned())
            || !positions.insert(position)
        {
            return Err(Error::new(Kind::Protocol));
        }
        unresolved_members.push(Observation {
            shortcode: shortcode.to_owned(),
            pin_state: member["pin_state"].as_str().unwrap_or("unknown").to_owned(),
            position,
            membership_state: MembershipState::Unresolved,
        });
    }
    if positions.iter().copied().ne(1..=positions.len() as i64) {
        return Err(Error::new(Kind::Protocol));
    }
    let height = number(v, "height")?;
    let scroll = number(v, "scrollY")?;
    let viewport = number(v, "viewport")?;
    let max_scroll = number(v, "maxScroll")?;
    let bottom = v["bottom"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if viewport <= 0.0
        || height <= 0.0
        || scroll > max_scroll + 1.0
        || (max_scroll - (height - viewport).max(0.0)).abs() > 1.0
        || bottom != (scroll >= max_scroll - 10.0)
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(Grid {
        observations,
        unresolved_members,
        coverage_incomplete,
        profile_post_count,
        height,
        scroll,
        viewport,
        max_scroll,
        bottom,
        membership_candidates: Vec::new(),
        membership_candidates_capped: false,
    })
}
fn owners(v: &Value, profile: &str) -> Result<()> {
    if v["owners"] != json!([profile]) {
        return Err(Error::new(Kind::Validation));
    }
    Ok(())
}
pub fn validate_media(v: &Value, profile: &str) -> Result<Media> {
    owners(v, profile)?;
    let kind = v["kind"]
        .as_str()
        .filter(|v| matches!(*v, "photo" | "video"))
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let signature = v["signature"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 65536)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let identity = strict_json::parse(signature.as_bytes(), 65_536)?;
    if identity["v"].as_u64() != Some(2)
        || identity["kind"] != kind
        || !scripts::equivalent(signature, signature)
    {
        return Err(Error::new(Kind::Protocol));
    }
    let next = v["next"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if v["nextCount"].as_u64() != Some(u64::from(next)) {
        return Err(Error::new(Kind::Protocol));
    }
    let url = if kind == "photo" {
        Some(
            v["url"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .to_owned(),
        )
    } else {
        None
    };
    let keys: &[&str] = if kind == "photo" {
        &["kind", "signature", "next", "nextCount", "owners", "url"]
    } else {
        &["kind", "signature", "next", "nextCount", "owners"]
    };
    if v.as_object().is_none_or(|object| {
        object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(Media {
        kind: kind.to_owned(),
        signature: signature.to_owned(),
        next,
        url,
    })
}
fn browser_rate_limit(status: &Value) -> Error {
    let error = Error::new(Kind::RateLimited);
    if status["origin"] != "https://www.instagram.com" {
        return error;
    }
    match status["reason"].as_str() {
        Some("rate_limit_response") => {
            error.with_rate_limit_source(RateLimitSource::BrowserResponse)
        }
        Some("rate_limit_notice") => error.with_rate_limit_source(RateLimitSource::PageNotice),
        _ => error,
    }
}

fn validate_status(v: &Value) -> Result<()> {
    if !matches!(
        v["ready"].as_str(),
        Some("loading" | "interactive" | "complete")
    ) || !matches!(
        v["state"].as_str(),
        Some("ok" | "login" | "challenge" | "rate_limited")
    ) || !matches!(
        v["visibility"].as_str(),
        Some("visible" | "hidden" | "prerender" | "unloaded" | "unknown")
    ) {
        return Err(Error::new(Kind::Protocol));
    }
    for key in ["hasMain", "hasArticle", "bodyPresent"] {
        if !v[key].is_boolean() {
            return Err(Error::new(Kind::Protocol));
        }
    }
    for key in [
        "bodyChildCount",
        "bodyNodeCount",
        "scriptCount",
        "styleSheetCount",
        "resourceCount",
        "htmlLength",
    ] {
        if v[key].as_u64().is_none_or(|n| n > 1_000_000) {
            return Err(Error::new(Kind::Protocol));
        }
    }
    if v["origin"] != "" && v["origin"] != "https://www.instagram.com" {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(())
}
fn stable_empty(v: &Value) -> bool {
    v["ready"] == "complete"
        && v["bodyPresent"] == true
        && v["hasMain"] == false
        && v["hasArticle"] == false
        && [
            "bodyChildCount",
            "bodyNodeCount",
            "scriptCount",
            "styleSheetCount",
            "resourceCount",
        ]
        .iter()
        .all(|k| v[k].as_u64() == Some(0))
        && v["htmlLength"].as_u64().is_some_and(|n| n <= 512)
}
fn status_route(v: &Value) -> Option<String> {
    canonical_url(
        &format!("{}{}", v["origin"].as_str()?, v["path"].as_str()?),
        true,
    )
    .ok()
}
pub fn canonical_url(raw: &str, observed: bool) -> Result<String> {
    if raw.len() > 4096
        || raw
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        || raw.contains('\\')
    {
        return Err(Error::new(Kind::Navigation));
    }
    let url = url::Url::parse(raw).map_err(|_| Error::new(Kind::Navigation))?;
    if url.scheme() != "https"
        || !matches!(url.host_str(), Some("instagram.com" | "www.instagram.com"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || (!observed && (url.query().is_some() || url.fragment().is_some()))
    {
        return Err(Error::new(Kind::Navigation));
    }
    // URL parsing normalizes dot segments. Verify the original path before trusting that normalization.
    let authority = raw
        .find("://")
        .ok_or_else(|| Error::new(Kind::Navigation))?
        + 3;
    let authority_end = raw[authority..]
        .find(['/', '?', '#'])
        .map_or(raw.len(), |index| authority + index);
    let path_end = raw[authority_end..]
        .find(['?', '#'])
        .map_or(raw.len(), |index| authority_end + index);
    let path = &raw[authority_end..path_end];
    if path != url.path() || !path.starts_with('/') || path.contains("//") {
        return Err(Error::new(Kind::Navigation));
    }
    let path = path
        .strip_prefix('/')
        .ok_or_else(|| Error::new(Kind::Navigation))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() == 1 && muselens_core::profiles::normalize_username(parts[0]).is_ok() {
        return Ok(format!(
            "https://www.instagram.com/{}/",
            parts[0].to_ascii_lowercase()
        ));
    }
    if parts.len() == 2
        && matches!(parts[0], "p" | "reel" | "tv")
        && !parts[1].is_empty()
        && parts[1].len() <= 64
        && parts[1]
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Ok(format!("https://www.instagram.com/p/{}/", parts[1]));
    }
    Err(Error::new(Kind::Navigation))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    mod new_posts;

    const PROFILE: &str = "fixture_profile";
    const PROFILE_URL: &str = "https://www.instagram.com/fixture_profile/";

    struct Reply {
        value: std::result::Result<String, &'static str>,
        delay: Duration,
    }
    impl Reply {
        fn text(value: impl Into<String>) -> Self {
            Self {
                value: Ok(value.into()),
                delay: Duration::ZERO,
            }
        }
        fn json(mut value: Value) -> Self {
            // Existing browser fixtures describe genuine verified grids. Supply
            // their new explicit primary fields without altering refusal cases.
            if value["kind"] == "grid" {
                let object = value.as_object_mut().unwrap();
                object
                    .entry("unresolvedMembers")
                    .or_insert_with(|| json!([]));
                object.entry("coverageIncomplete").or_insert(json!(false));
                if let Some(observations) =
                    object.get_mut("observations").and_then(Value::as_array_mut)
                {
                    for (index, observation) in observations.iter_mut().enumerate() {
                        if let Some(record) = observation.as_object_mut() {
                            record.entry("position").or_insert(json!(index + 1));
                        }
                    }
                }
            }
            Self::text(value.to_string())
        }
        fn timeout() -> Self {
            Self {
                value: Err("command_timeout"),
                delay: Duration::ZERO,
            }
        }
    }

    /// Real descriptor-backed NDJSON, retaining the complete request trace for mutation counts.
    struct Driver {
        pipe: Arc<NativePipe>,
        requests: Arc<Mutex<Vec<Value>>>,
        events: Arc<Mutex<Vec<String>>>,
        task: tokio::task::JoinHandle<()>,
    }
    impl Driver {
        fn new(handler: impl FnMut(&Value) -> Option<Reply> + Send + 'static) -> Self {
            Self::answering("200", handler)
        }
        /// With the HTTP status of every document.
        fn answering(
            http: &'static str,
            mut handler: impl FnMut(&Value) -> Option<Reply> + Send + 'static,
        ) -> Self {
            let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
            native.set_nonblocking(true).unwrap();
            let input = engine.try_clone().unwrap();
            let pipe = NativePipe::from_descriptors(input.into(), engine.into()).unwrap();
            let native = tokio::net::UnixStream::from_std(native).unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let captured = requests.clone();
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured_events = events.clone();
            let task = tokio::spawn(async move {
                let mut reader = BufReader::new(native);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap() == 0 {
                        break;
                    }
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    if frame["type"] != "request" {
                        if frame["type"] == "event" {
                            captured_events
                                .lock()
                                .unwrap()
                                .push(frame["message"].as_str().unwrap().to_owned());
                        }
                        continue;
                    }
                    // Its own answer keeps the recorded traces about the browser work.
                    let measuring = frame["args"]["script"] == scripts::DOCUMENT_STATUS;
                    if !measuring {
                        captured.lock().unwrap().push(frame.clone());
                    }
                    if scripts::counts(&frame) {
                        crate::pace::tests::spend();
                    }
                    let reply = if measuring {
                        Some(Reply::text(http))
                    } else {
                        handler(&frame)
                    };
                    let reply = reply.unwrap_or_else(|| {
                        Reply::text(match frame["op"].as_str() {
                            Some("begin") => "ready",
                            Some("navigate") => "started",
                            Some("reload") => "reload_scheduled",
                            Some("replace") => "replaced",
                            Some("close") => "closed",
                            _ => panic!("unexpected browser fixture command"),
                        })
                    });
                    tokio::time::sleep(reply.delay).await;
                    let response = match reply.value {
                        Ok(value) => {
                            json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":value})
                        }
                        Err(code) => {
                            json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":false,"code":code})
                        }
                    };
                    let mut bytes = serde_json::to_vec(&response).unwrap();
                    bytes.push(b'\n');
                    if reader.get_mut().write_all(&bytes).await.is_err() {
                        break;
                    }
                }
            });
            Self {
                pipe,
                requests,
                events,
                task,
            }
        }
        fn count_op(&self, op: &str) -> usize {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|request| request["op"] == op)
                .count()
        }
        fn count_script(&self, script: &str) -> usize {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|request| request["args"]["script"] == script)
                .count()
        }
        fn messages(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
    }
    impl Drop for Driver {
        fn drop(&mut self) {
            self.task.abort();
            if !std::thread::panicking() {
                crate::pace::tests::assert_all_permitted();
            }
        }
    }
    fn settings() -> Settings {
        let mut value = Settings::fixture();
        value.action_pacing = crate::pacing::ActionPacing::asking(crate::pace::tests::generous());
        value.automation = 1.0;
        value.navigation = 0.5;
        value.media = 0.5;
        value.poll = 0.002;
        value
    }
    /// For the tests that count every reading of the grid. The shared pace reads it again
    /// before each scroll.
    fn unpaced() -> Settings {
        let mut value = settings();
        value.action_pacing = crate::pacing::ActionPacing::disabled();
        crate::pace::tests::unpaced();
        value
    }
    fn status(path: &str) -> Value {
        json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
            "state":"ok","reason":"","hasMain":true,"hasArticle":false,"visibility":"visible",
            "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,
            "styleSheetCount":1,"resourceCount":4,"htmlLength":1000000})
    }
    #[test]
    fn browser_rate_limit_distinguishes_response_notice_and_unattributed_page() {
        let mut value = status("/p/Example/");
        value["state"] = json!("rate_limited");
        for (reason, expected) in [
            (
                "rate_limit_response",
                Some(RateLimitSource::BrowserResponse),
            ),
            ("rate_limit_notice", Some(RateLimitSource::PageNotice)),
            ("unrecognized", None),
        ] {
            value["reason"] = json!(reason);
            validate_status(&value).unwrap();
            let error = browser_rate_limit(&value);
            assert_eq!(error.kind, Kind::RateLimited);
            assert_eq!(error.rate_limit_source(), expected);
        }
        value["origin"] = json!("");
        value["reason"] = json!("rate_limit_response");
        validate_status(&value).unwrap();
        assert_eq!(browser_rate_limit(&value).rate_limit_source(), None);
    }
    fn grid(scroll: f64) -> Value {
        json!({"kind":"grid","links":[],"observations":[],"unresolvedMembers":[],"coverageIncomplete":false,"postObservationCount":0,"profilePostCount":null,
            "height":2000,"scrollY":scroll,"viewport":800,"maxScroll":1200,"bottom":scroll>=1190.0})
    }
    fn sized_grid(scroll: f64, height: f64) -> Value {
        let max_scroll = (height - 800.0).max(0.0);
        json!({"kind":"grid","links":[],"observations":[],"unresolvedMembers":[],"coverageIncomplete":false,"postObservationCount":0,
            "profilePostCount":null,"height":height,"scrollY":scroll,"viewport":800,
            "maxScroll":max_scroll,"bottom":scroll>=max_scroll-10.0})
    }
    #[test]
    fn finite_scope_primary_grid_keeps_candidates_out_of_verified_links() {
        let mut value = grid(0.0);
        value["links"] = json!(["https://www.instagram.com/p/Verified/"]);
        value["observations"] = json!([{"url":"https://www.instagram.com/p/Verified/","pin_state":"unpinned","owner":PROFILE,"ownership":"exact_profile_grid","position":2}]);
        value["postObservationCount"] = json!(1);
        value["unresolvedMembers"] = json!([{"shortcode":"Candidate","position":1,"pin_state":"pinned","reason":"grid_membership_unresolved"}]);
        let parsed = validate_grid(&value, PROFILE).unwrap();
        assert_eq!(parsed.observations[0].shortcode, "Verified");
        assert_eq!(parsed.unresolved_members[0].shortcode, "Candidate");
        assert_eq!(parsed.unresolved_members[0].pin_state, "pinned");
        assert_eq!(
            parsed.unresolved_members[0].membership_state,
            MembershipState::Unresolved
        );
        for mutation in [
            "duplicate_position",
            "duplicate_identity",
            "reason",
            "pin",
            "coverage",
            "gap",
        ] {
            let mut invalid = value.clone();
            match mutation {
                "duplicate_position" => invalid["unresolvedMembers"][0]["position"] = json!(2),
                "duplicate_identity" => {
                    invalid["unresolvedMembers"][0]["shortcode"] = json!("Verified")
                }
                "reason" => invalid["unresolvedMembers"][0]["reason"] = json!("admitted"),
                "pin" => invalid["unresolvedMembers"][0]["pin_state"] = json!("other"),
                "coverage" => {
                    invalid
                        .as_object_mut()
                        .unwrap()
                        .remove("coverageIncomplete");
                }
                _ => invalid["unresolvedMembers"][0]["position"] = json!(3),
            }
            assert!(validate_grid(&invalid, PROFILE).is_err(), "{mutation}");
        }
    }
    #[test]
    fn finite_scope_membership_details_are_closed_and_bounded() {
        let details = json!({"geometry_mask":4,"anchor_width":24000,"anchor_height":32000,
            "image_left_delta":-5,"image_top_delta":0,"image_right_delta":0,"image_bottom_delta":0,
            "cell_left_delta":0,"cell_top_delta":0,"cell_right_delta":0,"cell_bottom_delta":0,"detail_capped":0});
        let mut row = json!([
            "Candidate",
            "tile_geometry",
            null,
            null,
            null,
            0,
            2,
            null,
            null,
            details
        ]);
        let (_, facts) = membership_candidate(&row).unwrap();
        assert_eq!(facts["image_left_delta"], -5);
        assert_eq!(facts["failing_slot"], 2);
        row[9]["raw_html"] = json!("must_not_escape");
        assert!(membership_candidate(&row).is_none());
        row[9].as_object_mut().unwrap().remove("raw_html");
        row[9]["image_left_delta"] = json!(-1_000_000_001i64);
        assert!(membership_candidate(&row).is_none());
        assert!(
            membership_candidate(&json!([
                "Candidate",
                "wrapper_path",
                1,
                2,
                "empty_div",
                null,
                null,
                null,
                null
            ]))
            .is_some()
        );
    }
    fn owned_worklist_media(owner: &str) -> Value {
        json!({"kind":"video","signature":json!({"v":2,"kind":"video",
            "strong":["/fixture-video"],"fallback":[]}).to_string(),
            "owners":[owner],"next":false,"nextCount":0})
    }

    #[tokio::test]
    async fn membership_ignore_probes_keep_session_readiness_and_unknown_ack_failures_retryable() {
        for (reply, expected) in [
            ("membership_unverified", Ok(Some("membership_unverified"))),
            ("membership_unavailable", Ok(Some("membership_unavailable"))),
            ("login", Err(Kind::Login)),
            ("challenge", Err(Kind::Restriction)),
            ("restricted", Err(Kind::Restriction)),
            ("unavailable", Ok(None)),
            ("ownership_document_unavailable", Ok(None)),
            ("wrong_page", Ok(None)),
            ("membership_refusal_authentication", Ok(None)),
            ("membership_refusal_missing", Ok(None)),
            ("membership_refusal_missing_main", Ok(None)),
            ("membership_refusal_missing_metadata", Ok(None)),
            ("membership_refusal_missing_exact_marker", Ok(None)),
            ("membership_refusal_generic_error_surface", Ok(None)),
            ("membership_refusal_ambiguous", Ok(None)),
            ("membership_refusal_busy", Ok(None)),
            ("membership_refusal_not_visible", Ok(None)),
            ("membership_refusal_scope_mismatch", Ok(None)),
            ("membership_refusal_context_changed", Ok(None)),
            ("membership_refusal_unknown", Err(Kind::Protocol)),
            ("rate_limited", Err(Kind::RateLimited)),
        ] {
            let mut path = PROFILE_URL
                .trim_start_matches("https://www.instagram.com")
                .to_owned();
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    path = "/p/Target/".into();
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut observed = status(&path);
                    if reply == "rate_limited" && path == "/p/Target/" {
                        observed["state"] = json!("rate_limited");
                        observed["reason"] = json!("rate_limit_notice");
                    }
                    return Some(Reply::json(observed));
                }
                if script == scripts::membership_check(PROFILE, "Target").unwrap() {
                    assert_eq!(
                        request["args"]["ownership_document"],
                        json!({"url":"https://www.instagram.com/p/Target/","profile":PROFILE,"entry":"membership_check"})
                    );
                    return Some(Reply::text(reply));
                }
                None
            });
            let mut configured = settings();
            configured.navigation = 0.015;
            configured.poll = 0.001;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let observed = browser.check_unresolved_membership("Target").await;
            match expected {
                Ok(reason) => assert_eq!(observed.unwrap(), reason),
                Err(kind) => assert_eq!(observed.unwrap_err().kind, kind),
            }
            assert_eq!(browser.proven_shortcode(), None);
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
        let driver = Driver::new(move |request| {
            if request["op"] == "navigate" {
                return Some(Reply::timeout());
            }
            if request["args"]["script"] == scripts::STATUS {
                return Some(Reply::json(status("/p/Target/")));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .check_unresolved_membership("Target")
                .await
                .unwrap_err()
                .kind,
            Kind::PipeTimeout
        );
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(
            driver.count_script(&scripts::membership_check(PROFILE, "Target").unwrap()),
            0
        );
        browser.close().await.unwrap();
    }

    #[test]
    fn membership_refusal_diagnostics_are_closed_and_keep_only_the_first_poll_reason() {
        let contract: Value = serde_json::from_str(crate::host_files::TRACE_CONTRACT).unwrap();
        let allowed = contract["facts"]["enums"]["reason"].as_array().unwrap();
        for (reply, reason) in [
            ("membership_refusal_authentication", "authentication"),
            ("membership_refusal_missing", "missing"),
            ("membership_refusal_missing_main", "membership_main_missing"),
            (
                "membership_refusal_missing_metadata",
                "membership_metadata_missing",
            ),
            (
                "membership_refusal_missing_exact_marker",
                "membership_marker_missing",
            ),
            (
                "membership_refusal_generic_error_surface",
                "membership_error_surface",
            ),
            ("membership_refusal_ambiguous", "ambiguous"),
            ("membership_refusal_busy", "busy"),
            ("membership_refusal_not_visible", "not_visible"),
            ("membership_refusal_scope_mismatch", "scope_mismatch"),
            ("membership_refusal_context_changed", "context_changed"),
        ] {
            assert_eq!(
                MembershipCheck::reply(reply).unwrap(),
                MembershipCheck::Refused(reason)
            );
            assert!(allowed.iter().any(|value| value.as_str() == Some(reason)));
            let mut candidate = FirstMembershipRefusal::default();
            let mut diagnostics = Vec::new();
            for observed in [reason, reason, "busy", "scope_mismatch", "context_changed"] {
                if let Some(first) = candidate.observe(observed) {
                    diagnostics.push(first);
                }
            }
            assert_eq!(diagnostics, vec![reason]);
            let mut next_candidate = FirstMembershipRefusal::default();
            assert_eq!(next_candidate.observe("missing"), Some("missing"));
        }
        for unknown in [
            "membership_refusal_unknown",
            "membership_refusal_authentication extra",
            "membership_refusal_",
            "membership_refusal_missing_main PRIVATE_MEMBERSHIP_CANARY",
            "membership_refusal_missing_metadata:https://private.invalid/",
            "<main>PRIVATE_MEMBERSHIP_CANARY</main>",
        ] {
            let error = MembershipCheck::reply(unknown).unwrap_err();
            assert_eq!(error.kind, Kind::Protocol);
            assert!(!error.to_string().contains(unknown));
            assert_eq!(crate::trace::reason(unknown), "unclassified");
        }
    }

    #[tokio::test]
    async fn membership_refusal_then_healthy_metadata_preserves_the_positive_decision() {
        for refusal in [
            "membership_refusal_busy",
            "membership_refusal_missing_main",
            "membership_refusal_missing_metadata",
            "membership_refusal_missing_exact_marker",
            "membership_refusal_generic_error_surface",
        ] {
            let mut path = "/fixture_profile/";
            let mut observations = 0;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    path = "/p/Target/";
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(path)));
                }
                if script == scripts::membership_check(PROFILE, "Target").unwrap() {
                    observations += 1;
                    return Some(Reply::text(if observations == 1 {
                        refusal
                    } else {
                        "membership_unverified"
                    }));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(
                browser.check_unresolved_membership("Target").await.unwrap(),
                Some("membership_unverified")
            );
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(
                driver.count_script(&scripts::membership_check(PROFILE, "Target").unwrap()),
                2
            );
            assert_eq!(browser.proven_shortcode(), None);
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn ownership_skip_requires_exact_positive_proof_and_one_short_guarded_check() {
        const URL: &str = "https://www.instagram.com/p/Target/";
        for (first, anchor, unresolved, skip) in [
            ("owner_unverified", "not_found", false, true),
            ("owner_missing", "not_found", false, true),
            ("owner_missing", "not_found", true, true),
            ("possible_collaborator", "not_found", false, false),
            ("owner_unverified", "not_found", true, true),
            ("owner_unverified", "found", true, false),
            ("ownership_document_unavailable", "not_found", true, false),
        ] {
            let mut path = "/fixture_profile/";
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    path = match request["args"]["url"].as_str().unwrap() {
                        URL => "/p/Target/",
                        PROFILE_URL => "/fixture_profile/",
                        _ => panic!("unexpected navigation"),
                    };
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(path)));
                }
                if script == scripts::ownership_skip_check(PROFILE, "Target", false).unwrap() {
                    assert_eq!(path, "/p/Target/");
                    assert_eq!(
                        request["args"]["ownership_document"],
                        json!({
                            "url":URL,"profile":PROFILE,"entry":"direct"
                        })
                    );
                    return Some(Reply::text(first));
                }
                if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    assert_eq!(
                        request["args"]["ownership_document"],
                        json!({
                            "url":PROFILE_URL,"profile":PROFILE,"entry":"profile_grid"
                        })
                    );
                    return Some(Reply::text("ready"));
                }
                if script == scripts::grid(PROFILE).unwrap() {
                    let mut profile = grid(0.0);
                    profile["links"] = json!(["https://www.instagram.com/p/Other/"]);
                    profile["observations"] = json!([{"url":"https://www.instagram.com/p/Other/",
                        "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}]);
                    profile["postObservationCount"] = json!(1);
                    return Some(Reply::json(profile));
                }
                if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text(
                        if first == "possible_collaborator"
                            && request["args"]["ownership_document"].is_null()
                        {
                            // The settled absence now reaches the full search,
                            // whose independent guard can still refuse entry.
                            "ambiguous"
                        } else {
                            anchor
                        },
                    ));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            if unresolved {
                assert_eq!(
                    browser.check_unresolved_ownership("Target").await.unwrap(),
                    skip
                );
            } else {
                let result = browser
                    .open_worklist_post(workflow::WorklistPost::ownership_skip_fixture(
                        "Target", PROFILE,
                    ))
                    .await;
                if skip {
                    assert_eq!(result.unwrap(), PostEntry::OwnershipSkipped);
                } else {
                    assert_eq!(
                        result.unwrap_err().kind,
                        if first == "possible_collaborator" {
                            Kind::Validation
                        } else {
                            Kind::Navigation
                        }
                    );
                }
            }
            assert_eq!(browser.proven_shortcode(), None);
            assert_eq!(
                driver.count_op("navigate"),
                if first == "ownership_document_unavailable" {
                    1
                } else {
                    2
                }
            );
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::verified_anchor(PROFILE, "Target").unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn settled_short_ownership_checks_use_one_full_guarded_profile_search() {
        for (proof, short_anchor) in [
            ("possible_collaborator", "not_found"),
            ("possible_collaborator", "ambiguous"),
            ("owner_missing", "ambiguous"),
            ("owner_unverified", "ambiguous"),
        ] {
            let mut path = "/fixture_profile/";
            let mut full_grid_reads = 0;
            let mut full_clicks = 0;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    path = match request["args"]["url"].as_str().unwrap() {
                        "https://www.instagram.com/p/Target/" => "/p/Target/",
                        PROFILE_URL => "/fixture_profile/",
                        _ => panic!("unexpected navigation"),
                    };
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(path)));
                }
                if script == scripts::ownership_skip_check(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text(proof));
                }
                if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                    return Some(Reply::text("ready"));
                }
                if script == scripts::grid(PROFILE).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    let full = request["args"]["ownership_document"].is_null();
                    if full {
                        full_grid_reads += 1;
                    }
                    let code = if full { "Target" } else { "Other" };
                    let url = format!("https://www.instagram.com/p/{code}/");
                    let mut value = grid(0.0);
                    value["links"] = json!([url]);
                    value["observations"] = json!([{"url":url,"owner":PROFILE,
                        "ownership":"exact_profile_grid","pin_state":"unpinned","position":1}]);
                    value["postObservationCount"] = json!(1);
                    return Some(Reply::json(value));
                }
                if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text(if full_grid_reads > 0 {
                        "found"
                    } else {
                        short_anchor
                    }));
                }
                if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
                    assert!(full_grid_reads > 0);
                    full_clicks += 1;
                    assert_eq!(full_clicks, 1, "full fallback must not replay its click");
                    path = "/p/Target/";
                    return Some(Reply::text("clicked"));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(browser.proven_shortcode(), None);
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::ownership_skip_fixture(
                        "Target", PROFILE,
                    ))
                    .await
                    .unwrap(),
                PostEntry::ProfileLink
            );
            assert_eq!(driver.count_op("navigate"), 2);
            assert_eq!(
                driver
                    .requests
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|request| {
                        request["args"]["script"] == scripts::grid(PROFILE).unwrap()
                            && request["args"]["ownership_document"].is_null()
                    })
                    .count(),
                1,
                "one settled short check admits one full search"
            );
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::verified_anchor(PROFILE, "Target").unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                1
            );
            assert_eq!(browser.profile_link_shortcode(), Some("Target"));
            let provenance = browser.provenance.as_ref().unwrap();
            assert!(provenance.profile_click_acknowledged);
            assert!(provenance.association_capture_pending);
            assert!(browser.post_association("Target").is_none());
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn failed_short_ownership_navigation_and_click_never_start_full_fallback() {
        for (case, expected) in [
            ("navigation_timeout", Kind::PipeTimeout),
            ("navigation_reply", Kind::Pipe),
            ("click_timeout", Kind::PipeTimeout),
            ("click_reply", Kind::Protocol),
        ] {
            let mut path = "/fixture_profile/";
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    if request["args"]["url"] == PROFILE_URL {
                        path = "/fixture_profile/";
                        if case == "navigation_timeout" {
                            return Some(Reply::timeout());
                        }
                        if case == "navigation_reply" {
                            return Some(Reply::text("unexpected"));
                        }
                    } else {
                        path = "/p/Target/";
                    }
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(path)));
                }
                if script == scripts::ownership_skip_check(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text("possible_collaborator"));
                }
                if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                    return Some(Reply::text("ready"));
                }
                if script == scripts::grid(PROFILE).unwrap() {
                    assert!(
                        !request["args"]["ownership_document"].is_null(),
                        "an error must not enter full profile search"
                    );
                    let mut value = grid(0.0);
                    value["links"] = json!(["https://www.instagram.com/p/Target/"]);
                    value["observations"] = json!([{"url":"https://www.instagram.com/p/Target/",
                        "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}]);
                    value["postObservationCount"] = json!(1);
                    return Some(Reply::json(value));
                }
                if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text("found"));
                }
                if script == scripts::verified_anchor(PROFILE, "Target").unwrap() {
                    path = "/p/Target/";
                    return Some(if case == "click_timeout" {
                        Reply::timeout()
                    } else {
                        Reply::text("unexpected")
                    });
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::ownership_skip_fixture(
                        "Target", PROFILE,
                    ))
                    .await
                    .unwrap_err()
                    .kind,
                expected
            );
            assert_eq!(driver.count_op("navigate"), 2);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_op("replace"), 0);
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::verified_anchor(PROFILE, "Target").unwrap()),
                usize::from(case.starts_with("click"))
            );
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            assert_eq!(browser.proven_shortcode(), None);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_retained_response_allows_only_one_fresh_guarded_entry() {
        for fresh in [
            "healthy",
            "rate_limit_response",
            "rate_limit_notice",
            "login",
            "challenge",
            "invalid",
            "wrong_route",
        ] {
            let later_limit = Arc::new(AtomicBool::new(false));
            let later = later_limit.clone();
            let mut navigated = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    navigated = true;
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut value = status(if !navigated {
                        "/p/Retained/"
                    } else if fresh == "wrong_route" {
                        "/p/Other/"
                    } else {
                        "/p/Target/"
                    });
                    if !navigated || later.load(Ordering::Relaxed) {
                        value["state"] = json!("rate_limited");
                        value["reason"] = json!("rate_limit_response");
                    } else {
                        match fresh {
                            "rate_limit_response" | "rate_limit_notice" => {
                                value["state"] = json!("rate_limited");
                                value["reason"] = json!(fresh);
                            }
                            "login" | "challenge" => value["state"] = json!(fresh),
                            "invalid" => {
                                value.as_object_mut().unwrap().remove("hasMain");
                            }
                            _ => {}
                        }
                    }
                    return Some(Reply::json(value));
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    assert!(
                        navigated,
                        "retained pre-entry state grants no media authority"
                    );
                    assert_eq!(fresh, "healthy");
                    return Some(Reply::json(owned_worklist_media(PROFILE)));
                }
                None
            });
            let mut configured = settings();
            configured.restriction_action = "stop".into();
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let result = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await;
            if fresh == "healthy" {
                assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
                assert_eq!(browser.proven_shortcode(), Some("Target"));
                assert_eq!(browser.profile_link_shortcode(), None);
                assert!(browser.post_association("Target").is_none());
                let requests = driver.requests.lock().unwrap().clone();
                let navigation = requests.iter().position(|r| r["op"] == "navigate").unwrap();
                let media = requests
                    .iter()
                    .position(|r| {
                        r["args"]["script"] == scripts::worklist_media(PROFILE, "Target").unwrap()
                    })
                    .unwrap();
                assert!(navigation < media);
                // The allowance belongs only to the retained pre-entry page.
                // A later response cannot grant another navigation or owner proof.
                later_limit.store(true, Ordering::Relaxed);
                let error = browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Next", PROFILE))
                    .await
                    .unwrap_err();
                assert_eq!(error.kind, Kind::RateLimited);
                assert_eq!(
                    error.rate_limit_source(),
                    Some(RateLimitSource::BrowserResponse)
                );
                assert!(browser.provenance.is_none());
            } else {
                let error = result.unwrap_err();
                assert_eq!(
                    error.kind,
                    match fresh {
                        "rate_limit_response" | "rate_limit_notice" => Kind::RateLimited,
                        "login" => Kind::Login,
                        "challenge" => Kind::Restriction,
                        "invalid" => Kind::Protocol,
                        _ => Kind::Navigation,
                    },
                    "{fresh}"
                );
                if fresh.starts_with("rate_limit_") {
                    assert_eq!(
                        error.rate_limit_source(),
                        Some(if fresh == "rate_limit_response" {
                            RateLimitSource::BrowserResponse
                        } else {
                            RateLimitSource::PageNotice
                        })
                    );
                }
                assert!(browser.provenance.is_none(), "{fresh}");
                assert_eq!(
                    driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                    0,
                    "{fresh}"
                );
            }
            assert_eq!(driver.count_op("navigate"), 1, "{fresh}");
            assert_eq!(driver.count_op("reload"), 0, "{fresh}");
            assert_eq!(driver.count_op("replace"), 0, "{fresh}");
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_retained_entry_keeps_notice_session_protocol_and_cancel_refusals() {
        for case in [
            "notice",
            "unattributed",
            "loading_response",
            "invalid_route",
            "invalid_fields",
            "foreign_origin",
            "empty_origin",
            "login",
            "challenge",
            "cancelled",
        ] {
            let cancellation = Cancellation::default();
            let trigger = cancellation.clone();
            let driver = Driver::new(move |request| {
                if request["args"]["script"] != scripts::STATUS {
                    return None;
                }
                let mut value = status("/p/Retained/");
                value["state"] = json!("rate_limited");
                value["reason"] = json!("rate_limit_response");
                match case {
                    "notice" => value["reason"] = json!("rate_limit_notice"),
                    "unattributed" => value["reason"] = json!("unrecognized"),
                    "loading_response" => value["ready"] = json!("loading"),
                    "invalid_route" => value["path"] = json!("/not/a/canonical/post/path/"),
                    "invalid_fields" => {
                        value.as_object_mut().unwrap().remove("hasMain");
                    }
                    "foreign_origin" => value["origin"] = json!("https://foreign.invalid"),
                    "empty_origin" => value["origin"] = json!(""),
                    "login" | "challenge" => value["state"] = json!(case),
                    "cancelled" => trigger.cancel(),
                    _ => unreachable!(),
                }
                Some(Reply::json(value))
            });
            let mut configured = settings();
            configured.restriction_action = "stop".into();
            let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
                .await
                .unwrap();
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err();
            assert_eq!(
                error.kind,
                match case {
                    "invalid_fields" | "foreign_origin" => Kind::Protocol,
                    "login" => Kind::Login,
                    "challenge" => Kind::Restriction,
                    "cancelled" => Kind::Stopped,
                    _ => Kind::RateLimited,
                },
                "{case}"
            );
            assert_eq!(driver.count_op("navigate"), 0, "{case}");
            assert_eq!(driver.count_op("reload"), 0, "{case}");
            assert_eq!(driver.count_op("replace"), 0, "{case}");
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            assert!(browser.provenance.is_none());
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_retained_permission_ends_after_prior_browser_operations() {
        for operation in ["navigate", "replace", "evaluate", "status"] {
            let driver = Driver::new(move |request| {
                if request["args"]["script"] == scripts::STATUS {
                    let mut value = status("/fixture_profile/");
                    value["state"] = json!("rate_limited");
                    value["reason"] = json!("rate_limit_response");
                    return Some(Reply::json(value));
                }
                if request["args"]["script"] == "fixture_read" {
                    return Some(Reply::text("observed"));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            match operation {
                "navigate" => {
                    assert_eq!(
                        browser.navigate(PROFILE_URL).await.unwrap_err().kind,
                        Kind::RateLimited
                    );
                }
                "replace" => browser.replace().await.unwrap(),
                "evaluate" => {
                    assert_eq!(browser.evaluate("fixture_read").await.unwrap(), "observed")
                }
                "status" => assert_eq!(browser.status().await.unwrap_err().kind, Kind::RateLimited),
                _ => unreachable!(),
            }
            let navigations = driver.count_op("navigate");
            let replacements = driver.count_op("replace");
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err();
            assert_eq!(error.kind, Kind::RateLimited, "{operation}");
            assert_eq!(driver.count_op("navigate"), navigations, "{operation}");
            assert_eq!(driver.count_op("replace"), replacements, "{operation}");
            assert_eq!(driver.count_op("reload"), 0);
            assert!(browser.provenance.is_none());
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_retained_permission_is_consumed_before_invalid_status_or_navigation_ack() {
        for refusal in ["invalid_status", "navigation_failed", "command_timeout"] {
            let mut status_reads = 0;
            let mut navigated = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    navigated = true;
                    return Some(Reply {
                        value: Err(refusal),
                        delay: Duration::ZERO,
                    });
                }
                if request["args"]["script"] == scripts::STATUS {
                    status_reads += 1;
                    let mut value = status("/p/Retained/");
                    if refusal == "invalid_status" && status_reads == 1 {
                        value.as_object_mut().unwrap().remove("hasMain");
                    } else if navigated && (2..=3).contains(&status_reads) {
                        // Even a healthy read cannot repair a refused/unknown ACK.
                        value = status("/p/Target/");
                    } else {
                        value["state"] = json!("rate_limited");
                        value["reason"] = json!("rate_limit_response");
                    }
                    return Some(Reply::json(value));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            for attempt in 0..2 {
                let error = browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap_err();
                assert_eq!(
                    error.kind,
                    if attempt == 1 {
                        Kind::RateLimited
                    } else {
                        match refusal {
                            "invalid_status" => Kind::Protocol,
                            "command_timeout" => Kind::PipeTimeout,
                            _ => Kind::Navigation,
                        }
                    },
                    "{refusal}/{attempt}"
                );
                assert!(browser.provenance.is_none());
            }
            assert_eq!(
                driver.count_op("navigate"),
                usize::from(refusal != "invalid_status")
            );
            assert_eq!(driver.count_op("replace"), 0);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_replacement_loads_same_member_before_reading_fresh_view() {
        for failed_phase in [0, 1] {
            let mut stage = 0;
            let mut replaced = false;
            let mut loaded = true;
            let driver = Driver::new(move |request| {
                if request["op"] == "replace" {
                    replaced = true;
                    loaded = false;
                    stage = 0;
                    return Some(Reply::text("replaced"));
                }
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    loaded = true;
                    stage = 1;
                    return Some(Reply::text("started"));
                }
                if request["op"] == "evaluate" && !loaded {
                    // A new WebContentsView has no loaded document in which this
                    // evaluation can complete. It becomes readable after load.
                    return Some(Reply::timeout());
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(if !replaced && stage == failed_phase {
                        Reply::timeout()
                    } else {
                        Reply::json(status(if stage == 0 {
                            "/fixture_profile/"
                        } else {
                            "/p/Target/"
                        }))
                    });
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    assert!(replaced && loaded && stage == 1);
                    return Some(Reply::json(owned_worklist_media(PROFILE)));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let result = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await;
            let requests = driver.requests.lock().unwrap().clone();
            let replacement = requests
                .iter()
                .position(|request| request["op"] == "replace")
                .unwrap();
            assert_eq!(
                requests[replacement + 1]["op"],
                "navigate",
                "failed phase {failed_phase}: first load must precede evaluation"
            );
            assert_eq!(
                requests[replacement + 1]["args"]["url"],
                "https://www.instagram.com/p/Target/"
            );
            assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
            assert_eq!(driver.count_op("replace"), 1);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(browser.proven_shortcode(), Some("Target"));
            assert_eq!(browser.profile_link_shortcode(), None);
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_unreadable_reads_reopen_the_same_member_with_one_guarded_replacement() {
        for (phase, label) in [(0, "pre_entry_status"), (1, "navigation_readiness")] {
            for code in ["command_timeout", "navigation_failed"] {
                let mut stage = 0;
                let mut replaced = false;
                let driver = Driver::new(move |request| {
                    if request["op"] == "replace" {
                        assert_eq!(
                            request["generation"].as_u64().unwrap(),
                            request["args"]["previous_generation"].as_u64().unwrap() + 1
                        );
                        replaced = true;
                        stage = 0;
                        return Some(Reply::text("replaced"));
                    }
                    if request["op"] == "navigate" {
                        assert_eq!(
                            request["args"]["url"],
                            "https://www.instagram.com/p/Target/"
                        );
                        stage = 1;
                        return Some(Reply::text("started"));
                    }
                    let script = request["args"]["script"].as_str().unwrap_or("");
                    if script == scripts::STATUS {
                        return Some(if !replaced && stage == phase {
                            Reply {
                                value: Err(code),
                                delay: Duration::ZERO,
                            }
                        } else {
                            Reply::json(status(if stage == 0 {
                                "/fixture_profile/"
                            } else {
                                "/p/Target/"
                            }))
                        });
                    }
                    if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                        assert!(replaced);
                        assert_eq!(
                            stage, 1,
                            "Replacement must cross a fresh navigation barrier"
                        );
                        return Some(Reply::json(owned_worklist_media(PROFILE)));
                    }
                    None
                });
                let mut browser =
                    Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                        .await
                        .unwrap();
                browser.remember_post_grid_position("OldHint", 1100.0);
                assert_eq!(
                    browser
                        .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                        .await
                        .unwrap(),
                    PostEntry::WorklistCanonical
                );
                assert_eq!(driver.count_op("replace"), 1, "{label}/{code}");
                assert_eq!(
                    driver.count_op("navigate"),
                    if phase == 0 { 1 } else { 2 },
                    "{label}/{code}"
                );
                assert_eq!(driver.count_op("reload"), 0, "{label}/{code}");
                assert_eq!(browser.proven_shortcode(), Some("Target"));
                assert_eq!(browser.profile_link_shortcode(), None);
                assert!(browser.post_association("Target").is_none());
                assert!(browser.post_grid_positions.is_empty());
                assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
                assert_eq!(
                    driver.count_script(&scripts::association(PROFILE, "Target").unwrap()),
                    0
                );
                let requests = driver.requests.lock().unwrap().clone();
                let replace = requests
                    .iter()
                    .position(|request| request["op"] == "replace")
                    .unwrap();
                let generation = requests[replace]["generation"].as_u64().unwrap();
                assert!(
                    requests[replace..]
                        .iter()
                        .all(|request| request["generation"].as_u64() == Some(generation))
                );
                assert!(
                    driver
                        .messages()
                        .iter()
                        .any(|message| message.contains(&format!("phase={label};"))
                            && message.contains("replacement_requested=true"))
                );
                browser.close().await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn worklist_read_recovery_bounds_replacement_and_preserves_readable_failures() {
        for case in [
            "replacement_navigation_refused",
            "repeat_navigation",
            "replace_refused",
            "replace_unknown",
            "cancel_before_replace",
            "cancel_after_replace",
            "empty_navigation",
            "timeout_navigation",
            "protocol_read",
        ] {
            let cancellation = Cancellation::default();
            let trigger = cancellation.clone();
            let mut stage = 0;
            let mut replaced = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "replace" {
                    replaced = true;
                    stage = 0;
                    if case == "cancel_after_replace" {
                        trigger.cancel();
                    }
                    return Some(match case {
                        "replace_refused" => Reply {
                            value: Err("unavailable"),
                            delay: Duration::ZERO,
                        },
                        "replace_unknown" => Reply::timeout(),
                        _ => Reply::text("replaced"),
                    });
                }
                if request["op"] == "navigate" {
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    stage = 1;
                    if case == "replacement_navigation_refused" {
                        return Some(Reply {
                            value: Err("navigation_failed"),
                            delay: Duration::ZERO,
                        });
                    }
                    return Some(Reply::text("started"));
                }
                if request["args"]["script"] == scripts::STATUS {
                    if case == "protocol_read" {
                        let mut value = status("/fixture_profile/");
                        value.as_object_mut().unwrap().remove("hasMain");
                        return Some(Reply::json(value));
                    }
                    let readable = case.starts_with("empty_") || case.starts_with("timeout_");
                    if (!readable && !replaced) || (case == "repeat_navigation" && stage == 1) {
                        if case == "cancel_before_replace" {
                            trigger.cancel();
                        }
                        return Some(Reply {
                            value: Err("navigation_failed"),
                            delay: Duration::ZERO,
                        });
                    }
                    if readable && stage == 1 {
                        if case.starts_with("timeout_") {
                            return Some(Reply::json(status("/p/Other/")));
                        }
                        let mut empty = status("/p/Target/");
                        empty["hasMain"] = json!(false);
                        for key in [
                            "bodyChildCount",
                            "bodyNodeCount",
                            "scriptCount",
                            "styleSheetCount",
                            "resourceCount",
                            "htmlLength",
                        ] {
                            empty[key] = json!(0);
                        }
                        return Some(Reply::json(empty));
                    }
                    return Some(Reply::json(status(if stage == 0 {
                        "/fixture_profile/"
                    } else {
                        "/p/Target/"
                    })));
                }
                None
            });
            let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation)
                .await
                .unwrap();
            let error = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await
                .unwrap_err();
            let expected = match case {
                "replace_refused" => Kind::Pipe,
                "replace_unknown" => Kind::PipeTimeout,
                "cancel_before_replace" | "cancel_after_replace" => Kind::Stopped,
                "empty_navigation" => Kind::EmptyDocument,
                "protocol_read" => Kind::Protocol,
                _ => Kind::Navigation,
            };
            assert_eq!(error.kind, expected, "{case}");
            let no_replacement = case.starts_with("empty_")
                || case.starts_with("timeout_")
                || matches!(case, "cancel_before_replace" | "protocol_read");
            assert_eq!(
                driver.count_op("replace"),
                usize::from(!no_replacement),
                "{case}"
            );
            let navigated =
                case.ends_with("navigation") || case == "replacement_navigation_refused";
            assert_eq!(
                driver.count_op("navigate"),
                usize::from(navigated),
                "{case}"
            );
            assert_eq!(driver.count_op("reload"), 0, "{case}");
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                0,
                "{case}"
            );
            assert_eq!(
                driver.count_script(&scripts::grid(PROFILE).unwrap()),
                0,
                "{case}"
            );
            assert!(browser.provenance.is_none());
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_recovery_never_replays_later_unknown_mutations() {
        for unknown in ["navigate", "prepare"] {
            let mut replaced = false;
            let mut on_post = false;
            let mut media_reads = 0;
            let driver = Driver::new(move |request| {
                if request["op"] == "replace" {
                    replaced = true;
                    return Some(Reply::text("replaced"));
                }
                if request["op"] == "navigate" {
                    assert!(replaced);
                    assert_eq!(
                        request["args"]["url"],
                        "https://www.instagram.com/p/Target/"
                    );
                    on_post = true;
                    return Some(if unknown == "navigate" {
                        Reply::timeout()
                    } else {
                        Reply::text("started")
                    });
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(if replaced {
                        Reply::json(status(if on_post {
                            "/p/Target/"
                        } else {
                            "/fixture_profile/"
                        }))
                    } else {
                        Reply::timeout()
                    });
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    media_reads += 1;
                    return Some(Reply::json(if media_reads == 1 {
                        json!({"kind":"loading","reason":"native_media_unavailable",
                            "diagnostic":{"stage":"media_cardinality","reason":"media_not_ready"}})
                    } else {
                        json!({"kind":"loading","reason":"missing_post_owner"})
                    }));
                }
                if script == scripts::prepare_media(PROFILE, "Target").unwrap() {
                    return Some(Reply::timeout());
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap_err()
                    .kind,
                Kind::PipeTimeout,
                "{unknown}"
            );
            assert_eq!(driver.count_op("replace"), 1, "{unknown}");
            assert_eq!(driver.count_op("navigate"), 1, "{unknown}");
            assert_eq!(driver.count_op("reload"), 0, "{unknown}");
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
                usize::from(unknown == "prepare"),
                "{unknown}"
            );
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                0
            );
            assert!(browser.provenance.is_none());
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_settled_redirect_recovers_only_through_exact_profile_link() {
        for protected in ["ok", "login", "challenge", "rate_limited"] {
            let mut path = "/fixture_profile/";
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    return Some(match request["args"]["url"].as_str().unwrap() {
                        "https://www.instagram.com/p/Target/" => {
                            path = "/p/Wrong/";
                            Reply {
                                value: Err("post_route_refused"),
                                delay: Duration::ZERO,
                            }
                        }
                        PROFILE_URL => {
                            assert_eq!(protected, "ok");
                            path = "/fixture_profile/";
                            Reply::text("started")
                        }
                        _ => panic!("Unadmitted navigation"),
                    });
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut value = status(path);
                    if path == "/p/Wrong/" {
                        value["state"] = json!(protected);
                    }
                    Some(Reply::json(value))
                } else if script == scripts::grid(PROFILE).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    Some(Reply::json(grid(0.0)))
                } else if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    Some(Reply::text("found"))
                } else if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    path = "/p/Target/";
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.restriction_action = "stop".into();
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let result = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await;
            match protected {
                "ok" => {
                    assert_eq!(result.unwrap(), PostEntry::ProfileLink);
                    assert_eq!(driver.count_op("navigate"), 2);
                    assert_eq!(browser.profile_link_shortcode(), Some("Target"));
                }
                _ => {
                    assert_eq!(
                        result.unwrap_err().kind,
                        match protected {
                            "login" => Kind::Login,
                            "challenge" => Kind::Restriction,
                            _ => Kind::RateLimited,
                        }
                    );
                    assert_eq!(driver.count_op("navigate"), 1);
                    assert!(browser.provenance.is_none());
                }
            }
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_fresh_navigation_refusals_only_reconcile_without_authority() {
        for code in ["navigation_failed", "command_timeout"] {
            for observed in [
                "ok",
                "foreign",
                "login",
                "challenge",
                "rate_limited",
                "invalid",
            ] {
                let mut navigated = false;
                let driver = Driver::new(move |request| {
                    if request["op"] == "navigate" {
                        assert_eq!(
                            request["args"]["url"],
                            "https://www.instagram.com/p/Target/"
                        );
                        navigated = true;
                        return Some(Reply {
                            value: Err(code),
                            delay: Duration::ZERO,
                        });
                    }
                    if request["args"]["script"] == scripts::STATUS {
                        let mut value = status(if !navigated {
                            "/fixture_profile/"
                        } else {
                            match observed {
                                "foreign" => "/p/Other/",
                                "login" => "/accounts/login/",
                                "challenge" => "/challenge/fixture/",
                                _ => "/p/Target/",
                            }
                        });
                        if navigated {
                            if matches!(observed, "login" | "challenge" | "rate_limited") {
                                value["state"] = json!(observed);
                            } else if observed == "invalid" {
                                value.as_object_mut().unwrap().remove("hasMain");
                            }
                        }
                        return Some(Reply::json(value));
                    }
                    None
                });
                let mut configured = settings();
                configured.restriction_action = "stop".into();
                let mut browser =
                    Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                        .await
                        .unwrap();
                let error = browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap_err();
                let expected = match observed {
                    "login" => Kind::Login,
                    "challenge" => Kind::Restriction,
                    "rate_limited" => Kind::RateLimited,
                    "invalid" => Kind::Protocol,
                    _ if code == "command_timeout" => Kind::PipeTimeout,
                    _ => Kind::Navigation,
                };
                assert_eq!(error.kind, expected, "{code}/{observed}");
                assert_eq!(driver.count_op("navigate"), 1, "{code}/{observed}");
                assert_eq!(driver.count_op("reload"), 0, "{code}/{observed}");
                assert_eq!(driver.count_op("replace"), 0, "{code}/{observed}");
                assert!(browser.provenance.is_none(), "{code}/{observed}");
                let requests = driver.requests.lock().unwrap().clone();
                let navigation = requests
                    .iter()
                    .position(|request| request["op"] == "navigate")
                    .unwrap();
                assert!(requests.len() > navigation + 1);
                assert!(
                    requests[navigation + 1..]
                        .iter()
                        .all(|request| request["op"] == "evaluate"
                            && request["args"]["script"] == scripts::STATUS),
                    "{code}/{observed}: refused/unknown navigation permits status reads only"
                );
                browser.close().await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn worklist_entry_bypasses_grid_without_profile_or_coauthor_authority() {
        let mut path = "/p/First/".to_owned();
        let driver = Driver::new(move |request| {
            match request["op"].as_str() {
                Some("navigate") => {
                    let url = request["args"]["url"].as_str().unwrap();
                    assert!(url.ends_with("/p/First/") || url.ends_with("/p/Second/"));
                    path = url
                        .trim_start_matches("https://www.instagram.com")
                        .to_owned();
                    return Some(Reply::text("started"));
                }
                Some("reload") => {
                    assert_eq!(
                        request["args"]["url"],
                        format!("https://www.instagram.com{path}")
                    );
                    return Some(Reply::text("reload_scheduled"));
                }
                _ => {}
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status(&path)));
            }
            for code in ["First", "Second"] {
                if script == scripts::worklist_media(PROFILE, code).unwrap()
                    || script == scripts::media(PROFILE, code).unwrap()
                {
                    return Some(Reply::json(owned_worklist_media(PROFILE)));
                }
                if script == scripts::publication(PROFILE, code).unwrap() {
                    return Some(Reply::json(json!({"kind":"publication","owners":[PROFILE],
                        "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})));
                }
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .navigate("https://www.instagram.com/p/First/")
                .await
                .unwrap_err()
                .kind,
            Kind::Validation
        );
        for code in ["First", "Second"] {
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::fixture(code, PROFILE))
                    .await
                    .unwrap(),
                PostEntry::WorklistCanonical
            );
            assert_eq!(browser.proven_shortcode(), Some(code));
            assert_eq!(browser.profile_link_shortcode(), None);
            assert!(browser.post_association(code).is_none());
            browser.publication(code).await.unwrap();
            browser.media(code, None).await.unwrap();
        }
        let reloads = driver.count_op("reload");
        browser.generation += 1;
        assert_eq!(
            browser
                .restart_post_from_first("Second")
                .await
                .unwrap_err()
                .kind,
            Kind::Validation
        );
        assert_eq!(driver.count_op("reload"), reloads);
        browser.generation -= 1;
        browser.restart_post_from_first("Second").await.unwrap();
        assert_eq!(browser.profile_link_shortcode(), None);
        browser.publication("Second").await.unwrap();
        assert_eq!(driver.count_op("navigate"), 2);
        assert_eq!(driver.count_op("reload"), 1);
        let requests = driver.requests.lock().unwrap().clone();
        let first_media = requests
            .iter()
            .position(|r| r["args"]["script"] == scripts::worklist_media(PROFILE, "First").unwrap())
            .unwrap();
        let first_reload = requests.iter().position(|r| r["op"] == "reload").unwrap();
        assert!(first_media < first_reload);
        for code in ["First", "Second"] {
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, code).unwrap()),
                2
            );
            assert_eq!(
                driver.count_script(&scripts::media(PROFILE, code).unwrap()),
                2
            );
            assert_eq!(
                driver.count_script(&scripts::association(PROFILE, code).unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::media_with_coauthors(PROFILE, code, true).unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::history(PROFILE, code).unwrap()),
                0
            );
        }
        assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn worklist_missing_independent_owner_falls_back_without_history_back() {
        for refusal in ["missing_post_owner", "owner_conflict", "split_owner_row"] {
            let mut path = "/p/Previous/".to_owned();
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    path = request["args"]["url"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches("https://www.instagram.com")
                        .to_owned();
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(&path)));
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    return Some(Reply::json(if refusal == "missing_post_owner" {
                        json!({"kind":"loading","reason":refusal})
                    } else {
                        json!({"kind":"loading","reason":"native_media_unavailable",
                            "diagnostic":{"stage":"active_scope","reason":refusal}})
                    }));
                }
                if script == scripts::ownership_skip_check(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text("owner_missing"));
                }
                if script == scripts::grid(PROFILE).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    return Some(Reply::json(grid(0.0)));
                }
                if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                    return Some(Reply::text("found"));
                }
                if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    path = "/p/Target/".to_owned();
                    return Some(Reply::text("clicked"));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap(),
                PostEntry::ProfileLink
            );
            assert_eq!(browser.profile_link_shortcode(), Some("Target"));
            assert!(browser.post_association("Target").is_none());
            assert_eq!(driver.count_op("navigate"), 2);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                1
            );
            assert_eq!(
                driver.count_script(&scripts::media(PROFILE, "Target").unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                1
            );
            let worklist_media = scripts::worklist_media(PROFILE, "Target").unwrap();
            let requests = driver.requests.lock().unwrap().clone();
            let direct_read = requests
                .iter()
                .position(|request| request["args"]["script"] == worklist_media)
                .unwrap();
            let profile_navigation = requests
                .iter()
                .position(|request| {
                    request["args"]["url"] == "https://www.instagram.com/fixture_profile/"
                })
                .unwrap();
            assert!(direct_read < profile_navigation);
            assert_eq!(
                driver.count_script(&scripts::history(PROFILE, "Previous").unwrap()),
                0
            );
            assert_eq!(
                driver.count_script(&scripts::history(PROFILE, "Target").unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_unknown_preparation_requires_read_only_owner_reconciliation() {
        for outcome in ["missing_post_owner", "owner_conflict", "owned"] {
            let mut on_post = false;
            let mut observations = 0;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    on_post = true;
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(if on_post {
                        "/p/Target/"
                    } else {
                        "/fixture_profile/"
                    })));
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    observations += 1;
                    return Some(Reply::json(if observations == 1 {
                        json!({"kind":"loading","reason":"native_media_unavailable",
                            "diagnostic":{"stage":"media_cardinality","reason":"media_not_ready"}})
                    } else if outcome == "owned" {
                        owned_worklist_media(PROFILE)
                    } else if outcome == "missing_post_owner" {
                        json!({"kind":"loading","reason":"missing_post_owner"})
                    } else {
                        json!({"kind":"loading","reason":"native_media_unavailable",
                            "diagnostic":{"stage":"active_scope","reason":"owner_conflict"}})
                    }));
                }
                if script == scripts::prepare_media(PROFILE, "Target").unwrap() {
                    return Some(Reply::timeout());
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let result = browser
                .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                .await;
            if outcome == "owned" {
                assert_eq!(result.unwrap(), PostEntry::WorklistCanonical);
                assert!(
                    driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()) >= 3
                );
            } else {
                assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
                assert!(browser.provenance.is_none());
            }
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
                1
            );
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_malformed_owner_refusals_never_prepare_or_fall_back() {
        for malformed in [
            json!({"kind":"loading","reason":"missing_post_owner","next":true}),
            json!({"kind":"loading","reason":"native_media_unavailable",
                "diagnostic":{"stage":"active_scope","reason":"owner_conflict","mediaCount":"bad"}}),
            json!({"kind":"loading","reason":"native_media_unavailable",
                "diagnostic":{"stage":"active_scope","reason":"owner_conflict","scrollY":1_000_000_001}}),
            json!({"kind":"loading","reason":"native_media_unavailable",
                "diagnostic":{"stage":"active_scope","reason":"owner_conflict","unknown":1}}),
            json!({"kind":"loading","reason":"native_media_unavailable"}),
            json!({"kind":"loading","reason":"unknown"}),
            json!({"kind":"wrong_page","next":true}),
        ] {
            let mut on_post = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    on_post = true;
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status(if on_post {
                        "/p/Target/"
                    } else {
                        "/fixture_profile/"
                    })));
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    return Some(Reply::json(malformed.clone()));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(
                browser
                    .open_worklist_post(workflow::WorklistPost::fixture("Target", PROFILE))
                    .await
                    .unwrap_err()
                    .kind,
                Kind::Protocol
            );
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
                0
            );
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_entry_refuses_foreign_stopped_and_unknown_mutations_without_replay() {
        for case in [
            "foreign_profile",
            "invalid_shortcode",
            "stopped",
            "cancel_during_navigation",
            "unknown_navigate",
            "foreign_route",
            "foreign_owner",
            "wrong_page",
            "owner_conflict",
            "split_post_conflict",
            "media_timeout",
            "login",
            "rate_limited",
            "challenge",
        ] {
            let cancellation = Cancellation::default();
            if case == "stopped" {
                cancellation.cancel();
            }
            let native_cancel = cancellation.clone();
            let mut path = "/fixture_profile/";
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    path = if case == "foreign_route" {
                        "/p/Other/"
                    } else {
                        "/p/Target/"
                    };
                    if case == "cancel_during_navigation" {
                        native_cancel.cancel();
                    }
                    return Some(if case == "unknown_navigate" {
                        Reply::timeout()
                    } else {
                        Reply::text("started")
                    });
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut value = status(path);
                    if matches!(case, "login" | "rate_limited" | "challenge") {
                        value["state"] = json!(case);
                    }
                    return Some(Reply::json(value));
                }
                if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
                    return Some(Reply::json(match case {
                        "foreign_owner" => owned_worklist_media("foreign_profile"),
                        "wrong_page" => json!({"kind":"wrong_page"}),
                        "owner_conflict" | "split_post_conflict" => {
                            json!({"kind":"loading","reason":"native_media_unavailable",
                            "diagnostic":{"stage":"active_scope","reason":if case == "owner_conflict" { "scope_owner_conflict" } else { "split_post_conflict" }}})
                        }
                        "media_timeout" => {
                            json!({"kind":"loading","reason":"missing_media_identity"})
                        }
                        _ => panic!("No media observation is admitted in {case}"),
                    }));
                }
                None
            });
            let mut configured = settings();
            configured.restriction_action = "stop".into();
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            browser.cancellation = cancellation;
            let member = workflow::WorklistPost::fixture(
                if case == "invalid_shortcode" {
                    "invalid/shortcode"
                } else {
                    "Target"
                },
                if case == "foreign_profile" {
                    "foreign_profile"
                } else {
                    PROFILE
                },
            );
            let error = browser.open_worklist_post(member).await.unwrap_err();
            let expected = match case {
                "stopped" | "cancel_during_navigation" => Kind::Stopped,
                "unknown_navigate" => Kind::PipeTimeout,
                "foreign_route" => Kind::Navigation,
                "media_timeout" => Kind::Media,
                "login" => Kind::Login,
                "rate_limited" => Kind::RateLimited,
                "challenge" => Kind::Restriction,
                "invalid_shortcode" => Kind::Protocol,
                _ => Kind::Validation,
            };
            assert_eq!(error.kind, expected, "{case}");
            let no_navigation = matches!(
                case,
                "foreign_profile"
                    | "invalid_shortcode"
                    | "stopped"
                    | "login"
                    | "rate_limited"
                    | "challenge"
            );
            assert_eq!(
                driver.count_op("navigate"),
                usize::from(!no_navigation),
                "{case}"
            );
            assert_eq!(driver.count_op("reload"), 0, "{case}");
            assert_eq!(driver.count_op("replace"), 0, "{case}");
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "Target").unwrap()),
                0,
                "{case}"
            );
            assert_eq!(
                driver.count_script(&scripts::grid(PROFILE).unwrap()),
                0,
                "{case}"
            );
            if matches!(
                case,
                "foreign_owner" | "wrong_page" | "owner_conflict" | "split_post_conflict"
            ) {
                assert_eq!(
                    driver.count_script(&scripts::worklist_media(PROFILE, "Target").unwrap()),
                    1,
                    "{case}"
                );
                assert_eq!(
                    driver.count_script(&scripts::anchor(PROFILE, "Target", true).unwrap()),
                    0,
                    "{case}"
                );
            }
            assert!(browser.provenance.is_none(), "{case}");
            browser.close().await.unwrap();
        }
    }
    #[test]
    fn membership_diagnostic_values_are_closed_bounded_and_optional() {
        let parsed = membership_diagnostics(&json!({
            "factory_header": 1, "tile_image_ready": 10000,
            "row_structure": 0, "row_geometry": 10001,
            "tile_geometry": -1, "admitted": "private",
            "header_parts": 4, "third_is_hr": 0, "first_is_header": 2,
            "foreign_candidates": 10001,
            "private_unknown_reason": 3
        }));
        assert_eq!(
            parsed,
            BTreeMap::from([
                ("factory_header", 1),
                ("header_parts", 4),
                ("third_is_hr", 0),
                ("tile_image_ready", 10000)
            ])
        );
        for value in [Value::Null, json!([]), json!("private")] {
            assert!(membership_diagnostics(&value).is_empty());
        }
    }
    #[tokio::test]
    async fn membership_diagnostics_preserve_grid_acceptance_and_mutation_count() {
        let driver = Driver::new(|request| match request["args"]["script"].as_str() {
            Some(script) if script == scripts::STATUS => {
                Some(Reply::json(status("/fixture_profile/")))
            }
            Some(_) => {
                let mut value = grid(0.0);
                value["membershipDiagnostics"] =
                    json!({"factory_composite": 1, "private": "secret"});
                value["membershipCandidates"] = json!([
                    [
                        "Candidate",
                        "tile_image_count",
                        null,
                        null,
                        null,
                        0,
                        1,
                        2,
                        2
                    ],
                    [
                        "https://private",
                        "wrapper_grid",
                        null,
                        null,
                        null,
                        null,
                        null,
                        null,
                        null
                    ],
                    [
                        "BadDetail",
                        "tile_image_count",
                        null,
                        null,
                        null,
                        3,
                        1,
                        2,
                        2
                    ]
                ]);
                Some(Reply::json(value))
            }
            _ => None,
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let observed = browser.grid().await.unwrap();
        assert!(observed.observations.is_empty());
        assert_eq!(
            observed.membership_candidates,
            vec![(
                "Candidate".to_owned(),
                json!({"reason":"tile_image_count","candidate_slot":0,"failing_slot":1,"image_count":2,"rendered_image_count":2})
            )]
        );
        browser.report_grid_membership().await;
        browser.close().await.unwrap();
        let messages = driver.messages();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("factory_composite=1"))
        );
        assert!(
            messages
                .iter()
                .all(|message| !message.contains("private") && !message.contains("secret"))
        );
        assert_eq!(driver.count_op("evaluate"), 2);
    }
    #[test]
    fn profile_total_is_an_exact_bounded_optional_integer() {
        assert_eq!(
            validate_grid(&grid(0.0), PROFILE)
                .unwrap()
                .profile_post_count,
            None
        );
        for value in [0, 12345, 1_000_000_000] {
            let mut observed = grid(0.0);
            observed["profilePostCount"] = json!(value);
            assert_eq!(
                validate_grid(&observed, PROFILE)
                    .unwrap()
                    .profile_post_count,
                Some(value)
            );
        }
        for value in [
            json!(true),
            json!("12345"),
            json!(12345.0),
            json!(-1),
            json!(1_000_000_001_u64),
            json!(u64::MAX),
        ] {
            let mut observed = grid(0.0);
            observed["profilePostCount"] = value;
            assert!(validate_grid(&observed, PROFILE).is_err());
        }
        let mut missing = grid(0.0);
        missing.as_object_mut().unwrap().remove("profilePostCount");
        assert!(validate_grid(&missing, PROFILE).is_err());
    }
    fn media() -> Value {
        json!({"kind":"photo","signature":json!({"v":2,"kind":"photo","strong":["/fixture-original.jpg"],"fallback":[]}).to_string(),
            "owners":[PROFILE],"next":false,"nextCount":0,"url":"https://cdn.example.test/fixture-original.jpg"})
    }

    #[tokio::test]
    async fn failed_diagnostic_pipe_keeps_the_original_operational_errors() {
        for failure in [Kind::Navigation, Kind::Media, Kind::Validation] {
            let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
            native.set_nonblocking(true).unwrap();
            let control = native.try_clone().unwrap();
            let pipe =
                NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
                    .unwrap();
            let task = tokio::spawn(async move {
                let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
                let mut line = String::new();
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let (result, last) = match request["op"].as_str().unwrap() {
                        "begin" => ("ready".to_owned(), false),
                        "evaluate" if request["args"]["script"] == scripts::STATUS => {
                            let mut observation = status("/p/PrivateCode/");
                            observation["hasMain"] = json!(failure != Kind::Navigation);
                            observation["hasArticle"] = json!(false);
                            (observation.to_string(), failure == Kind::Navigation)
                        }
                        "evaluate" => (
                            if failure == Kind::Validation {
                                json!({"kind":"wrong_page"})
                            } else {
                                json!({"kind":"loading","reason":"missing_post_owner"})
                            }
                            .to_string(),
                            true,
                        ),
                        _ => panic!("Failure observation must not mutate the browser"),
                    };
                    if last {
                        // Refuse further writes before delivering the final valid observation.
                        control.shutdown(std::net::Shutdown::Read).unwrap();
                    }
                    let mut response = serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":result})).unwrap();
                    response.push(b'\n');
                    reader.get_mut().write_all(&response).await.unwrap();
                    if last {
                        break;
                    }
                }
            });
            let mut configured = settings();
            configured.navigation = 0.0;
            configured.media = 0.0;
            let mut browser = Browser::begin(pipe.clone(), configured, Cancellation::default())
                .await
                .unwrap();
            let error = match failure {
                Kind::Media => browser.media("PrivateCode", None).await.err().unwrap(),
                Kind::Validation => browser.grid().await.err().unwrap(),
                _ => browser
                    .ready("https://www.instagram.com/p/PrivateCode/")
                    .await
                    .unwrap_err(),
            };
            task.await.unwrap();
            assert_eq!(error.kind, failure);
            assert_eq!(
                pipe.event("fixture diagnostic", false)
                    .await
                    .unwrap_err()
                    .kind,
                Kind::Pipe
            );
        }
    }

    #[tokio::test]
    async fn immediate_refusals_identify_the_exact_guard_without_exposing_replies() {
        let cases = [
            (
                Kind::Protocol,
                "Browser refusal: status; reason=invalid_fields.",
            ),
            (
                Kind::Validation,
                "Browser refusal: profile_grid; reason=wrong_page.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: profile_grid; reason=invalid_observation.",
            ),
            (
                Kind::Validation,
                "Browser refusal: anchor_probe; reason=not_visible.",
            ),
            (
                Kind::Validation,
                "Browser refusal: anchor_click; reason=ambiguous.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: history_return; reason=unclassified_reply.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: anchor_probe; reason=unclassified_reply.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: anchor_click; reason=unclassified_reply.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: status; reason=invalid_json.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: profile_grid; reason=invalid_json.",
            ),
            (
                Kind::Protocol,
                "Browser refusal: profile_grid; reason=unclassified_reply.",
            ),
        ];
        for (case, (kind, message)) in cases.into_iter().enumerate() {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "PrivateCode", false).unwrap();
            let expected_anchor = anchor.clone();
            let click = scripts::anchor(PROFILE, "PrivateCode", true).unwrap();
            let expected_click = click.clone();
            let history = scripts::history(PROFILE, "PrivatePrevious").unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    if case == 8 {
                        return Some(Reply::text("PRIVATE_CONTROLLED_REPLY"));
                    }
                    let mut value = status(if case == 5 {
                        "/p/PrivatePrevious/"
                    } else {
                        "/fixture_profile/"
                    });
                    if case == 0 {
                        value.as_object_mut().unwrap().remove("hasMain");
                    }
                    Some(Reply::json(value))
                } else if script == grid_script {
                    Some(match case {
                        1 => Reply::json(json!({"kind":"wrong_page"})),
                        2 => Reply::json(json!({"kind":"grid"})),
                        9 => Reply::text("PRIVATE_CONTROLLED_REPLY"),
                        10 => Reply::json(json!({"kind":"PRIVATE_CONTROLLED_REPLY"})),
                        _ => Reply::json(grid(0.0)),
                    })
                } else if script == expected_anchor {
                    Some(Reply::text(match case {
                        3 => "not_visible",
                        6 => "PRIVATE_CONTROLLED_REPLY",
                        _ => "found",
                    }))
                } else if script == expected_click {
                    Some(Reply::text(if case == 4 {
                        "ambiguous"
                    } else {
                        "PRIVATE_CONTROLLED_REPLY"
                    }))
                } else if script == history {
                    Some(Reply::text("PRIVATE_CONTROLLED_REPLY"))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            if case == 5 {
                browser.provenance = Some(PostProvenance {
                    shortcode: "PrivatePrevious".to_owned(),
                    profile: PROFILE.to_owned(),
                    generation: browser.generation,
                    entry: PostEntry::ProfileLink,
                    profile_click_acknowledged: true,
                    association_capture_pending: false,
                    association: None,
                });
            }
            let error = browser.open_post("PrivateCode").await.unwrap_err();
            assert_eq!(error.kind, kind);
            let operation = if matches!(case, 1 | 2 | 9 | 10) {
                "profile_grid"
            } else {
                "post_navigation"
            };
            assert!(
                error
                    .diagnostic()
                    .starts_with(&format!("Local operation {operation} failed."))
            );
            assert!(!error.retryable() && !error.definite());
            for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
                assert!(!output.contains("PRIVATE_CONTROLLED_REPLY"));
                assert!(!output.contains("PrivateCode"));
                assert!(!output.contains("PrivatePrevious"));
            }
            browser.close().await.unwrap();
            assert!(driver.messages().contains(&message.to_owned()));
            assert!(driver.messages().iter().all(|message| {
                !message.contains("PRIVATE_CONTROLLED_REPLY")
                    && !message.contains("PrivateCode")
                    && !message.contains("PrivatePrevious")
            }));
            assert_eq!(
                driver.count_script(&click),
                usize::from(matches!(case, 4 | 7))
            );
            assert_eq!(
                driver.count_script(&anchor),
                usize::from(matches!(case, 3 | 4 | 6 | 7))
            );
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), 0);
        }
    }

    #[tokio::test]
    async fn navigation_timeout_reports_validated_predicates_without_changing_the_failure() {
        let driver = Driver::new(|request| {
            if request["args"]["script"] == scripts::STATUS {
                let mut value = status("/p/PrivateCode/");
                value["hasMain"] = json!(false);
                value["hasArticle"] = json!(false);
                Some(Reply::json(value))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .ready("https://www.instagram.com/p/PrivateCode/")
                .await
                .unwrap_err()
                .kind,
            Kind::Navigation
        );
        browser.close().await.unwrap();
        assert!(driver.messages().contains(&"Browser failure: navigation_readiness; target=post; route_matches=true; document_loading=false; has_main=false; has_article=false.".to_owned()));
        assert!(
            driver
                .messages()
                .iter()
                .all(|message| !message.contains("PrivateCode") && !message.contains("https:"))
        );
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
    }

    #[tokio::test]
    async fn exhausted_anchor_search_reports_the_closed_state_and_budget_without_clicking() {
        let anchor = scripts::anchor(PROFILE, "PrivateCode", false).unwrap();
        let expected_anchor = anchor.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(grid(0.0)))
            } else if script == expected_anchor {
                Some(Reply::text("below"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 0;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser.open_post("PrivateCode").await.unwrap_err().kind,
            Kind::Navigation
        );
        browser.close().await.unwrap();
        assert!(
            driver.messages().contains(
                &"Browser failure: anchor_search; last=below; budget=max_scrolls; scrolls=0; direction=up; reversed=false; start_y=0; start_height=2000; end_y=0; end_height=2000."
                    .to_owned()
            )
        );
        assert_eq!(driver.count_script(&anchor), 1);
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, "PrivateCode", true).unwrap()),
            0
        );
        assert_eq!(driver.count_op("navigate"), 0);
    }

    #[tokio::test]
    async fn media_preparation_is_once_and_requires_fresh_observation_after_any_acknowledgement() {
        let cases = [
            ("revealed", Some("prepared"), true, None),
            ("carousel_revealed", Some("revealed"), true, None),
            ("photo_revealed", Some("photo_revealed"), true, None),
            (
                "photo_unready",
                Some("photo_revealed"),
                false,
                Some(Kind::Media),
            ),
            (
                "photo_stale",
                Some("photo_revealed"),
                false,
                Some(Kind::Media),
            ),
            (
                "photo_expired",
                Some("photo_revealed"),
                false,
                Some(Kind::Media),
            ),
            ("photo_unknown_revealed", None, true, None),
            ("photo_unknown_unready", None, false, Some(Kind::Media)),
            (
                "carousel_missing",
                Some("missing"),
                false,
                Some(Kind::Media),
            ),
            ("carousel_unknown", None, true, None),
            ("carousel_stale", Some("revealed"), false, Some(Kind::Media)),
            ("unready", Some("prepared"), false, Some(Kind::Media)),
            ("missing", Some("missing"), false, Some(Kind::Media)),
            ("ambiguous", Some("ambiguous"), false, Some(Kind::Media)),
            ("covered", Some("not_visible"), false, Some(Kind::Media)),
            ("unknown_revealed", None, true, None),
            ("unknown_unready", None, false, Some(Kind::Media)),
            (
                "foreign_page",
                Some("wrong_page"),
                false,
                Some(Kind::Validation),
            ),
            (
                "foreign_owner",
                Some("wrong_owner"),
                false,
                Some(Kind::Validation),
            ),
            (
                "invalid",
                Some("PRIVATE_UNTRUSTED_REPLY"),
                false,
                Some(Kind::Protocol),
            ),
            ("stale_sample", Some("prepared"), false, Some(Kind::Media)),
            ("expired", Some("prepared"), false, Some(Kind::Media)),
        ];
        for (case, acknowledgement, reveal, failure) in cases {
            let expired = matches!(case, "expired" | "photo_expired");
            let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
            let preparation = scripts::prepare_media(PROFILE, "PrivateCode").unwrap();
            let expected_preparation = preparation.clone();
            let expected_observation = observation.clone();
            let mut prepared = false;
            let mut reads = 0;
            let mut subsequent_reads = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status("/p/PrivateCode/")));
                }
                if script == expected_preparation {
                    prepared = true;
                    return Some(acknowledgement.map_or_else(Reply::timeout, Reply::text));
                }
                if script == expected_observation {
                    reads += 1;
                    if prepared {
                        subsequent_reads += 1;
                    }
                    // One valid observation before activation and only one
                    // afterward cannot satisfy two fresh post-activation reads.
                    let media_visible =
                        if matches!(case, "stale_sample" | "carousel_stale" | "photo_stale") {
                            reads == 1 || (prepared && subsequent_reads == 1)
                        } else {
                            prepared && reveal && subsequent_reads >= 3
                        };
                    return Some(Reply::json(
                        if media_visible && case.starts_with("carousel_") {
                            let mut current = media();
                            current["next"] = json!(true);
                            current["nextCount"] = json!(1);
                            current
                        } else if media_visible && case.starts_with("photo_") {
                            media()
                        } else if media_visible {
                            json!({"kind":"video","signature":json!({"v":2,"kind":"video","strong":["/PRIVATE_VIDEO"],"fallback":[]}).to_string(),
                            "owners":[PROFILE],"next":false,"nextCount":0})
                        } else {
                            json!({"kind":"loading","reason":if case.starts_with("carousel_") {
                            "carousel_control_not_visible"
                        } else { "native_media_unavailable" }})
                        },
                    ));
                }
                None
            });
            let mut configured = settings();
            // Allow five serialized evaluation roundtrips independently of host CPU
            // scheduling; fresh-read acceptance and the explicit expired case stay exact.
            configured.media = if expired { 0.0 } else { 0.25 };
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let result = browser.media("PrivateCode", None).await;
            if let Some(kind) = failure {
                let error = result
                    .err()
                    .unwrap_or_else(|| panic!("{case}: expected {kind:?}"));
                assert_eq!(error.kind, kind, "{case}");
                assert!(
                    error
                        .diagnostic()
                        .starts_with("Local operation media_observation failed.")
                );
                assert!(!error.diagnostic().contains("PRIVATE"));
            } else {
                let item = result.unwrap_or_else(|error| {
                    panic!(
                        "{case}: expected fresh stable media; got {:?}; observations={}; status_reads={}; preparation_dispatches={}",
                        error.kind,
                        driver.count_script(&observation),
                        driver.count_script(scripts::STATUS),
                        driver.count_script(&preparation),
                    )
                });
                if case.starts_with("carousel_") {
                    assert_eq!(item.kind, "photo");
                    assert!(item.next && item.url.is_some());
                } else if case.starts_with("photo_") {
                    assert_eq!(item.kind, "photo");
                    assert!(!item.next && item.url.is_some());
                } else {
                    assert_eq!(item.kind, "video");
                    assert!(!item.next && item.url.is_none());
                }
                assert_eq!(driver.count_script(&observation), 5);
                assert_eq!(driver.count_script(scripts::STATUS), 5);
            }
            assert_eq!(
                driver.count_script(&preparation),
                usize::from(!expired),
                "{case}"
            );
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), 0);
            assert!(driver.messages().iter().all(|message| !message.contains("PRIVATE") && !message.contains("PrivateCode")));
            assert_eq!(driver.messages().iter().filter(|message| message.as_str() ==
                "Activated the visible post video Play control; waiting for verified media.").count(),
                usize::from(acknowledgement == Some("prepared") && !expired));
            assert_eq!(driver.messages().iter().filter(|message| message.as_str() ==
                "Revealed the owned carousel Next control; verifying the current slide before advancing.").count(),
                usize::from(acknowledgement == Some("revealed") && !expired));
            assert_eq!(driver.messages().iter().filter(|message| message.as_str() ==
                "Revealed the current post photo vertically; waiting for fresh verified media.").count(),
                usize::from(acknowledgement == Some("photo_revealed") && !expired));
            let expected_diagnostic = match acknowledgement {
                Some("missing") => Some(PreparationDiagnostic::Missing),
                Some("ambiguous") => Some(PreparationDiagnostic::Ambiguous),
                Some("not_visible") => Some(PreparationDiagnostic::NotVisible),
                None => Some(PreparationDiagnostic::UnknownAcknowledgement),
                _ => None,
            }
            .filter(|_| !expired);
            let messages = driver.messages();
            let diagnostics: Vec<_> = messages
                .iter()
                .filter(|message| message.starts_with("Browser preparation outcome:"))
                .collect();
            assert_eq!(
                diagnostics.len(),
                usize::from(expected_diagnostic.is_some()),
                "{case}"
            );
            if let Some(expected) = expected_diagnostic {
                assert_eq!(diagnostics[0].as_str(), expected.message(), "{case}");
            }
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn media_timeouts_distinguish_unchanged_slides_and_closed_loading_reasons() {
        for mode in 0..3 {
            let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status("/p/PrivateCode/")))
                } else if script == observation {
                    Some(Reply::json(match mode {
                        0 => media(),
                        1 => json!({"kind":"loading","reason":"missing_post_owner"}),
                        _ => json!({"kind":"loading","reason":"PRIVATE_UNTRUSTED_VALUE"}),
                    }))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let previous = media()["signature"].as_str().unwrap().to_owned();
            assert_eq!(
                browser
                    .media(
                        "PrivateCode",
                        if mode == 0 { Some(&previous) } else { None }
                    )
                    .await
                    .err()
                    .unwrap()
                    .kind,
                Kind::Media
            );
            browser.close().await.unwrap();
            let expected = match mode {
                0 => {
                    "Browser failure: media_readiness; reason=unchanged_slide; expects_change=true."
                }
                1 => {
                    "Browser failure: media_readiness; reason=missing_post_owner; expects_change=false."
                }
                _ => {
                    "Browser failure: media_readiness; reason=unclassified_loading; expects_change=false."
                }
            };
            assert!(driver.messages().contains(&expected.to_owned()));
            assert!(
                driver
                    .messages()
                    .iter()
                    .all(|message| !message.contains("PrivateCode")
                        && !message.contains("PRIVATE_UNTRUSTED_VALUE")
                        && !message.contains("fixture-original"))
            );
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(
                driver.count_script(&scripts::prepare_media(PROFILE, "PrivateCode").unwrap()),
                0
            );
        }
    }

    #[tokio::test]
    async fn media_terminal_diagnostic_uses_only_last_closed_observation() {
        for mode in ["replace", "clear", "malformed", "unknown_stage"] {
            let observation = scripts::media(PROFILE, "PrivateCode").unwrap();
            let preparation = scripts::prepare_media(PROFILE, "PrivateCode").unwrap();
            let observed_script = observation.clone();
            let preparation_script = preparation.clone();
            let mut polls = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status("/p/PrivateCode/")))
                } else if script == preparation_script {
                    Some(Reply::text("missing"))
                } else if script == observed_script {
                    polls += 1;
                    let diagnostic = if polls == 1 {
                        Some(json!({"stage":"blocking_surface","reason":"login_required",
                            "scrollY":999,"viewportHeight":720,
                            "private":"PRIVATE_FIRST https://signed.example/?secret"}))
                    } else {
                        match mode {
                            "replace" => {
                                Some(json!({"stage":"active_scope","reason":"split_owner_row",
                                "scope":"split_media_pane","mediaCount":0,"scrollY":414,"viewportHeight":227,
                                "private":"PRIVATE_LAST https://signed.example/?secret"}))
                            }
                            "clear" => None,
                            "malformed" => Some(json!({"stage":"media_cardinality",
                                "reason":"PRIVATE_REASON https://signed.example/?secret",
                                "scope":"PRIVATE_OWNER","mediaCount":1.5,"scrollY":"414",
                                "viewportHeight":1000000001u64,"url":"https://signed.example/?secret"})),
                            _ => Some(json!({"stage":"PRIVATE_STAGE","reason":"split_owner_row",
                                "scrollY":414,"viewportHeight":227})),
                        }
                    };
                    let mut value = json!({"kind":"loading","reason":"native_media_unavailable"});
                    if let Some(diagnostic) = diagnostic {
                        value["diagnostic"] = diagnostic;
                    }
                    Some(Reply::json(value))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let error = browser.media("PrivateCode", None).await.err().unwrap();
            assert_eq!(error.kind, Kind::Media, "{mode}");
            assert_eq!(
                workflow::recoverable(&error),
                Some(("carousel", "carousel_incomplete")),
                "{mode}"
            );
            let failure = error.diagnostic();
            assert!(failure.starts_with("Local operation media_observation failed."));
            browser.close().await.unwrap();
            let messages = driver.messages();
            let terminal: Vec<_> = messages
                .iter()
                .filter(|message| message.starts_with("Browser failure: media_readiness;"))
                .collect();
            assert_eq!(terminal.len(), 1, "{mode}");
            let message = terminal[0];
            let legacy = "Browser failure: media_readiness; reason=native_media_unavailable; expects_change=false.";
            assert!(message.starts_with(legacy), "{mode}");
            assert!(message.len() <= 512, "{mode}");
            match mode {
                "replace" => assert_eq!(
                    message.as_str(),
                    format!(
                        "{legacy} diagnostic_stage=active_scope; diagnostic_reason=split_owner_row; scope=split_media_pane; media_count=0; scroll_y=414; viewport_height=227; preparation_attempted=true; profile_proven=false; association_present=false."
                    )
                ),
                "malformed" => assert_eq!(
                    message.as_str(),
                    format!(
                        "{legacy} diagnostic_stage=media_cardinality; diagnostic_reason=unclassified; preparation_attempted=true; profile_proven=false; association_present=false."
                    )
                ),
                _ => assert_eq!(message.as_str(), legacy, "{mode}"),
            }
            for message in messages.iter().chain(std::iter::once(&failure)) {
                assert!(
                    ![
                        "PRIVATE",
                        "PrivateCode",
                        "signed.example",
                        "login_required",
                        "999"
                    ]
                    .iter()
                    .any(|private| message.contains(private)),
                    "{mode}"
                );
            }
            let observed_polls = driver.count_script(&observation);
            assert!(observed_polls >= 2, "{mode}");
            assert_eq!(
                driver.count_script(scripts::STATUS),
                observed_polls,
                "{mode}"
            );
            assert_eq!(driver.count_script(&preparation), 1, "{mode}");
            assert_eq!(
                driver.count_op("evaluate"),
                observed_polls * 2 + 1,
                "{mode}"
            );
            assert_eq!(driver.count_op("navigate"), 0, "{mode}");
            assert_eq!(driver.count_op("reload"), 0, "{mode}");
            assert_eq!(driver.count_op("replace"), 0, "{mode}");
        }
    }

    #[test]
    fn normalized_routes_reject_ambiguous_path_spellings() {
        assert_eq!(
            canonical_url("https://instagram.com/Fixture_Profile", false).unwrap(),
            PROFILE_URL
        );
        assert_eq!(
            canonical_url("https://www.instagram.com/reel/Ab_2/", false).unwrap(),
            "https://www.instagram.com/p/Ab_2/"
        );
        assert_eq!(
            canonical_url("https://www.instagram.com/p/Ab_2/?display=1#slide", true).unwrap(),
            "https://www.instagram.com/p/Ab_2/"
        );
        for raw in [
            "https://www.instagram.com//fixture_profile/",
            "https://www.instagram.com/fixture_profile//",
            "https://www.instagram.com/p//Ab/",
            "https://www.instagram.com/x/../fixture_profile/",
            "https://www.instagram.com/%2e/fixture_profile/",
            "https://www.instagram.com\\fixture_profile/",
            "https://user@www.instagram.com/fixture_profile/",
            "https://www.instagram.com:444/fixture_profile/",
            "https://www.instagram.com/fixture_profile/?a=1",
            "https://www.instagram.com/fixture_profile/#a",
            " https://www.instagram.com/fixture_profile/",
            "https://www.instagram.com/p/Ab/extra/",
        ] {
            assert!(
                canonical_url(raw, false).is_err(),
                "accepted malformed fixture route"
            );
        }
    }

    #[test]
    fn observations_require_exact_post_routes_geometry_and_media_kind() {
        let mut observed = grid(0.0);
        observed["links"] = json!([PROFILE_URL]);
        observed["observations"] = json!([{"url":PROFILE_URL,"pin_state":"unknown","owner":PROFILE,"ownership":"exact_profile_grid","position":1}]);
        observed["postObservationCount"] = json!(1);
        assert!(validate_grid(&observed, PROFILE).is_err());
        observed["links"][0] = json!("https://www.instagram.com/p/Ab/");
        observed["observations"][0]["url"] = observed["links"][0].clone();
        assert!(validate_grid(&observed, PROFILE).is_ok());
        observed["observations"][0]["extra"] = json!(true);
        assert!(validate_grid(&observed, PROFILE).is_err());
        assert!(validate_grid(&json!({"kind":"grid"}), PROFILE).is_err());
        let mut invalid_geometry = grid(0.0);
        invalid_geometry["viewport"] = json!(0);
        assert!(validate_grid(&invalid_geometry, PROFILE).is_err());
        assert!(validate_media(&media(), PROFILE).is_ok());
        let mut observed = media();
        observed["kind"] = json!("video");
        assert!(validate_media(&observed, PROFILE).is_err());
        observed.as_object_mut().unwrap().remove("url");
        assert!(validate_media(&observed, PROFILE).is_err());
        observed["signature"] =
            json!(r#"{"v":2.0,"kind":"video","strong":["/video.mp4"],"fallback":[]}"#);
        assert!(validate_media(&observed, PROFILE).is_err());
    }

    #[tokio::test]
    async fn request_pacing_keeps_reads_unpaced_and_navigation_outside_request_budget() {
        let driver = Driver::new(|request| {
            if request["args"]["script"] == scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            None
        });
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_millis(140));
        configured.navigation_delay = 0.03;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.status().await.unwrap();
        assert_eq!(browser.pacing_elapsed(), Duration::ZERO);
        let started = Instant::now();
        browser.navigate(PROFILE_URL).await.unwrap();
        assert!(started.elapsed() >= Duration::from_millis(165));
        assert_eq!(driver.count_op("navigate"), 1);
        assert!(browser.pacing_elapsed() >= Duration::from_millis(140));
        assert_eq!(browser.review_pause_elapsed(), Duration::ZERO);
        browser.close().await.unwrap();
        assert!(
            driver
                .messages()
                .iter()
                .any(|event| event == "Request pacing: waiting 0.140 seconds before navigation.")
        );
    }

    #[tokio::test]
    async fn no_page_scroll_or_slide_during_a_long_wait() {
        let fixture = crate::pace::tests::Fixture::new();
        let pace = fixture.hurried();
        let driver = Driver::new(|request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            (script == scripts::STATUS).then(|| Reply::json(status("/fixture_profile/")))
        });
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::shared(pace.clone(), false);
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.navigate(PROFILE_URL).await.unwrap();
        pace.rate_limited(None, &Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        let signature = media()["signature"].as_str().unwrap().to_owned();
        for refused in [
            browser.navigate(PROFILE_URL).await.err(),
            browser.reload(PROFILE_URL).await.err(),
            browser.reset().await.err(),
            browser.scroll(&before, None).await.err(),
            browser.next("Ab", &signature).await.err(),
        ] {
            let refused = refused.unwrap();
            assert_eq!(refused.kind, Kind::PaceWait);
            assert!(refused.hold().unwrap().seconds.unwrap() > 28_000);
            assert!(workflow::recoverable(&refused).is_none());
        }
        {
            let requests = driver.requests.lock().unwrap();
            assert_eq!(requests.iter().filter(|r| scripts::counts(r)).count(), 1);
            assert!(requests.iter().all(|request| {
                !request["args"]["script"]
                    .as_str()
                    .unwrap_or("")
                    .contains("transportNext(\"")
            }));
        }
        fixture.rules().later += 28_801;
        browser.navigate(PROFILE_URL).await.unwrap();
        assert_eq!(driver.count_op("navigate"), 2);
        assert_eq!(fixture.rules().granted, 2);
        browser.close().await.unwrap();
        crate::pace::tests::unpaced();
    }

    #[tokio::test]
    async fn a_permit_that_ends_while_the_grid_is_read_is_asked_for_again() {
        let fixture = crate::pace::tests::Fixture::new();
        fixture.rules().permits = [3].into();
        let scroll_script = scripts::scroll(PROFILE).unwrap();
        let expected = scroll_script.clone();
        let mut reads = 0;
        let driver = Driver::new(move |request| {
            if request["op"] != "evaluate" {
                return None;
            }
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            if script == expected {
                return Some(Reply::text("moved"));
            }
            reads += 1;
            let mut reply = Reply::json(grid(if reads > 2 { 700.0 } else { 0.0 }));
            if reads == 1 {
                reply.delay = Duration::from_millis(3_100);
            }
            Some(reply)
        });
        let mut configured = settings();
        configured.automation = 5.0;
        configured.media = 5.0;
        configured.action_pacing = crate::pacing::ActionPacing::shared(fixture.hurried(), false);
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        let _ = browser.scroll(&before, None).await;
        assert_eq!(driver.count_script(&scroll_script), 1);
        assert_eq!(fixture.rules().granted, 2);
        browser.close().await.unwrap();
        crate::pace::tests::unpaced();
    }

    #[tokio::test]
    async fn pages_tell_how_quickly_and_how_well_instagram_answered() {
        for (http, delay, late, expected) in [
            ("200", 150, false, Some(Some(150..450))),
            ("503", 0, false, Some(None)),
            ("404", 0, false, None),
            // The pages of the old view stay readable, but there was no answer.
            ("0", 0, true, None),
            ("200", 0, true, Some(Some(500..900))),
        ] {
            let fixture = crate::pace::tests::Fixture::new();
            let pace = fixture.hurried();
            let mut asked = 0;
            let driver = Driver::answering(http, move |request| {
                (request["args"]["script"] == scripts::STATUS).then(|| {
                    asked += 1;
                    let mut value = status("/fixture_profile/");
                    if late {
                        value["hasMain"] = json!(false);
                    }
                    let mut reply = Reply::json(value);
                    if asked == 1 {
                        reply.delay = Duration::from_millis(delay);
                    }
                    reply
                })
            });
            let mut configured = settings();
            configured.action_pacing = crate::pacing::ActionPacing::shared(pace.clone(), false);
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(browser.navigate(PROFILE_URL).await.is_err(), late);
            let loads = pace.loads().await;
            match expected {
                None => assert!(loads.is_empty(), "{http}"),
                Some(None) => assert_eq!(loads, [None], "{http}"),
                Some(Some(range)) => {
                    assert_eq!(loads.len(), 1, "{http}");
                    assert!(range.contains(&loads[0].unwrap()), "{http} {loads:?}");
                }
            }
            browser.close().await.unwrap();
            crate::pace::tests::unpaced();
        }
    }

    #[tokio::test]
    async fn request_pacing_cancellation_dispatches_no_navigation_and_preserves_close() {
        let driver = Driver::new(|_| None);
        let cancellation = Cancellation::default();
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_secs(1));
        let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation.clone())
            .await
            .unwrap();
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            cancellation.cancel();
        };
        let (result, ()) = tokio::join!(browser.navigate(PROFILE_URL), cancel);
        assert_eq!(result.unwrap_err().kind, Kind::Stopped);
        assert_eq!(driver.count_op("navigate"), 0);
        browser.close().await.unwrap();
        assert_eq!(driver.count_op("close"), 1);
    }

    #[tokio::test]
    async fn request_pacing_refreshes_scroll_baseline_without_inventing_movement_or_resetting_budgets()
     {
        let scroll = scripts::scroll(PROFILE).unwrap();
        let expected = scroll.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            if script == expected {
                return Some(Reply::timeout());
            }
            if script == grid_script {
                return Some(Reply::json(grid(400.0)));
            }
            None
        });
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_millis(120));
        configured.media = 0.015;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        let mut outer = ReadinessDeadline::new(0.08, browser.budget_pauses());
        assert_eq!(
            browser.scroll(&before, None).await.err().unwrap().kind,
            Kind::PipeTimeout
        );
        assert_eq!(driver.count_script(&scroll), 1);
        assert!(!outer.expired(browser.budget_pauses()));
        tokio::time::sleep(Duration::from_millis(85)).await;
        assert!(outer.expired(browser.budget_pauses()));
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn request_pacing_longer_than_short_ownership_budget_still_requires_fresh_exact_entry() {
        let mut path = "/fixture_profile/";
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status(path)));
            }
            if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                return Some(Reply::text("ready"));
            }
            if script == scripts::grid(PROFILE).unwrap() {
                let mut value = grid(0.0);
                value["links"] = json!(["https://www.instagram.com/p/Target/"]);
                value["observations"] = json!([{"url":"https://www.instagram.com/p/Target/","owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned","position":1}]);
                value["postObservationCount"] = json!(1);
                return Some(Reply::json(value));
            }
            if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
                return Some(Reply::text("found"));
            }
            if script == scripts::verified_anchor(PROFILE, "Target").unwrap() {
                path = "/p/Target/";
                return Some(Reply::text("clicked"));
            }
            None
        });
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_millis(600));
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .short_profile_ownership_check_with_budget(
                    "Target",
                    true,
                    Duration::from_millis(500)
                )
                .await
                .unwrap(),
            ShortProfileCheck::Entered
        );
        assert_eq!(browser.proven_shortcode(), Some("Target"));
        assert!(browser.pacing_elapsed() >= Duration::from_millis(1200));
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(
            driver.count_script(&scripts::verified_anchor(PROFILE, "Target").unwrap()),
            1
        );
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn request_pacing_never_replays_unknown_worklist_navigation() {
        let driver = Driver::new(|request| {
            if request["op"] == "navigate" {
                return Some(Reply::timeout());
            }
            if request["args"]["script"] == scripts::STATUS {
                return Some(Reply::json(status("/p/Target/")));
            }
            None
        });
        let mut configured = settings();
        configured.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_millis(20));
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser
                .navigate_worklist_canonical("https://www.instagram.com/p/Target/")
                .await
                .unwrap_err()
                .kind,
            Kind::PipeTimeout
        );
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(driver.count_op("replace"), 0);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn cancellation_still_closes_the_owned_session_once() {
        let driver = Driver::new(|_| None);
        let cancellation = Cancellation::default();
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation.clone())
            .await
            .unwrap();
        cancellation.cancel();
        assert_eq!(
            browser.evaluate("1").await.err().unwrap().kind,
            Kind::Stopped
        );
        browser.close().await.unwrap();
        browser.close().await.unwrap();
        assert_eq!(driver.count_op("close"), 1);
        assert_eq!(driver.count_op("evaluate"), 0);
    }

    #[tokio::test]
    async fn unreadable_profile_readiness_recovers_with_one_guarded_replacement() {
        let mut failures = Vec::new();
        for code in ["command_timeout", "navigation_failed"] {
            let mut replaced = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(request["args"]["url"], PROFILE_URL);
                    Some(Reply::text("started"))
                } else if request["op"] == "replace" {
                    assert!(
                        request["generation"].as_u64().unwrap()
                            > request["args"]["previous_generation"].as_u64().unwrap()
                    );
                    replaced = true;
                    Some(Reply::text("replaced"))
                } else if request["args"]["script"] == scripts::STATUS {
                    Some(if replaced {
                        Reply::json(status("/fixture_profile/"))
                    } else {
                        Reply {
                            value: Err(code),
                            delay: Duration::ZERO,
                        }
                    })
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            if let Err(error) = browser.navigate(PROFILE_URL).await {
                failures.push((code, error.kind));
            } else {
                assert_eq!(driver.count_op("navigate"), 2);
                assert_eq!(driver.count_op("replace"), 1);
                assert_eq!(driver.count_op("reload"), 0);
                assert_eq!(driver.count_script(scripts::STATUS), 3);
            }
            browser.close().await.unwrap();
        }
        assert!(
            failures.is_empty(),
            "Unrecovered readiness reads: {failures:?}"
        );
    }

    #[tokio::test]
    async fn unreadable_readiness_shares_the_existing_empty_document_replacement_budget() {
        for mode in [
            "read_then_empty",
            "empty_then_read",
            "replacement_unreadable",
        ] {
            let mut replaced = false;
            let mut reloaded = false;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(request["args"]["url"], PROFILE_URL);
                } else if request["op"] == "replace" {
                    replaced = true;
                } else if request["op"] == "reload" {
                    reloaded = true;
                } else if request["args"]["script"] == scripts::STATUS {
                    if mode == "empty_then_read" && replaced {
                        return Some(Reply::json(status("/fixture_profile/")));
                    }
                    if (mode == "read_then_empty" && !replaced)
                        || (mode == "empty_then_read" && reloaded && !replaced)
                        || (mode == "replacement_unreadable" && replaced)
                    {
                        return Some(Reply {
                            value: Err("navigation_failed"),
                            delay: Duration::ZERO,
                        });
                    }
                    let mut empty = status("/fixture_profile/");
                    empty["hasMain"] = json!(false);
                    for key in [
                        "bodyChildCount",
                        "bodyNodeCount",
                        "scriptCount",
                        "styleSheetCount",
                        "resourceCount",
                        "htmlLength",
                    ] {
                        empty[key] = json!(0);
                    }
                    return Some(Reply::json(empty));
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let result = browser.navigate(PROFILE_URL).await;
            match mode {
                "read_then_empty" => assert_eq!(result.unwrap_err().kind, Kind::EmptyDocument),
                "replacement_unreadable" => {
                    assert_eq!(result.unwrap_err().kind, Kind::Navigation)
                }
                _ => result.unwrap(),
            }
            assert_eq!(driver.count_op("navigate"), 2);
            assert_eq!(driver.count_op("replace"), 1);
            assert_eq!(driver.count_op("reload"), 1);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn unreadable_readiness_preserves_uncertain_mutations_and_owner_guards() {
        for (mode, target, expected, navigations, replacements, reloads) in [
            ("unknown_navigate", PROFILE_URL, Kind::PipeTimeout, 1, 0, 0),
            (
                "unknown_replacement_navigation",
                PROFILE_URL,
                Kind::PipeTimeout,
                2,
                1,
                0,
            ),
            ("unknown_reload", PROFILE_URL, Kind::PipeTimeout, 1, 0, 1),
            ("unknown_replace", PROFILE_URL, Kind::PipeTimeout, 1, 1, 0),
            ("quarantined_replace", PROFILE_URL, Kind::Pipe, 1, 1, 0),
            ("cancelled_read", PROFILE_URL, Kind::Stopped, 1, 0, 0),
            ("protocol_read", PROFILE_URL, Kind::Protocol, 1, 0, 0),
            (
                "foreign_profile",
                "https://www.instagram.com/other_profile/",
                Kind::Navigation,
                1,
                0,
                0,
            ),
            (
                "post_route",
                "https://www.instagram.com/p/Ab/",
                Kind::Validation,
                0,
                0,
                0,
            ),
        ] {
            let cancellation = Cancellation::default();
            let trigger = cancellation.clone();
            let mut navigation_count = 0;
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    assert_eq!(request["args"]["url"], target);
                    navigation_count += 1;
                    return Some(
                        if mode == "unknown_navigate"
                            || (mode == "unknown_replacement_navigation" && navigation_count == 2)
                        {
                            Reply::timeout()
                        } else {
                            Reply::text("started")
                        },
                    );
                }
                if request["op"] == "replace" {
                    return Some(match mode {
                        "unknown_replace" => Reply::timeout(),
                        "quarantined_replace" => Reply {
                            value: Err("processing_failed"),
                            delay: Duration::ZERO,
                        },
                        _ => Reply::text("replaced"),
                    });
                }
                if request["op"] == "reload" {
                    return Some(Reply::timeout());
                }
                if request["args"]["script"] == scripts::STATUS {
                    if mode == "unknown_reload" {
                        let mut empty = status("/fixture_profile/");
                        empty["hasMain"] = json!(false);
                        for key in [
                            "bodyChildCount",
                            "bodyNodeCount",
                            "scriptCount",
                            "styleSheetCount",
                            "resourceCount",
                            "htmlLength",
                        ] {
                            empty[key] = json!(0);
                        }
                        return Some(Reply::json(empty));
                    }
                    if mode == "protocol_read" {
                        let mut invalid = status("/fixture_profile/");
                        invalid.as_object_mut().unwrap().remove("hasMain");
                        return Some(Reply::json(invalid));
                    }
                    if mode == "cancelled_read" {
                        trigger.cancel();
                    }
                    return Some(Reply {
                        value: Err(if mode == "foreign_profile" {
                            "navigation_failed"
                        } else {
                            "command_timeout"
                        }),
                        delay: Duration::ZERO,
                    });
                }
                None
            });
            let mut browser = Browser::begin(driver.pipe.clone(), settings(), cancellation)
                .await
                .unwrap();
            assert_eq!(
                browser.navigate(target).await.unwrap_err().kind,
                expected,
                "{mode}"
            );
            assert_eq!(driver.count_op("navigate"), navigations, "{mode}");
            assert_eq!(driver.count_op("replace"), replacements, "{mode}");
            assert_eq!(driver.count_op("reload"), reloads, "{mode}");
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn stable_empty_recovery_is_guarded_bounded_and_marks_session_unhealthy() {
        let driver = Driver::new(|request| {
            if request["args"]["script"] == scripts::STATUS {
                let mut value = status("/fixture_profile/");
                value["hasMain"] = json!(false);
                for key in [
                    "bodyChildCount",
                    "bodyNodeCount",
                    "scriptCount",
                    "styleSheetCount",
                    "resourceCount",
                    "htmlLength",
                ] {
                    value[key] = json!(0);
                }
                return Some(Reply::json(value));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser.navigate(PROFILE_URL).await.err().unwrap().kind,
            Kind::EmptyDocument
        );
        assert_eq!(driver.count_op("navigate"), 2);
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(driver.count_op("replace"), 1);
        let count = driver.requests.lock().unwrap().len();
        assert_eq!(
            browser.navigate(PROFILE_URL).await.err().unwrap().kind,
            Kind::EmptyDocument
        );
        assert_eq!(driver.requests.lock().unwrap().len(), count);
        browser.replace().await.unwrap();
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn configured_navigation_retry_reloads_the_verified_current_route() {
        let mut reloaded = false;
        let driver = Driver::new(move |request| {
            if request["op"] == "reload" {
                reloaded = true;
            }
            if request["args"]["script"] == scripts::STATUS {
                let mut value = status("/fixture_profile/");
                if !reloaded {
                    value["ready"] = json!("loading");
                }
                return Some(Reply::json(value));
            }
            None
        });
        let mut configured = settings();
        configured.navigation_retries = 1;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.navigate(PROFILE_URL).await.unwrap();
        assert_eq!(driver.count_op("navigate"), 1);
        assert_eq!(driver.count_op("reload"), 1);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn scroll_reconciles_movement_before_waiting_for_remaining_dwell() {
        for (unknown, late_geometry) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut moved_at = None;
            let initial_scroll = if late_geometry { 700.0 } else { 0.0 };
            let moved_scroll = if late_geometry { 0.0 } else { 700.0 };
            let samples = Arc::new(Mutex::new(Vec::new()));
            let captured_samples = samples.clone();
            let scroll_script = scripts::scroll(PROFILE).unwrap();
            let expected_scroll = scroll_script.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status("/fixture_profile/")));
                }
                if script == expected_scroll {
                    moved_at = Some(Instant::now());
                    return Some(if unknown {
                        Reply::timeout()
                    } else {
                        Reply::text("scrolled")
                    });
                }
                if script == grid_script {
                    let late = late_geometry
                        && moved_at.is_some_and(|started: Instant| {
                            started.elapsed() >= Duration::from_millis(50)
                        });
                    let scroll = if late {
                        400.0
                    } else if moved_at.is_some() {
                        moved_scroll
                    } else {
                        initial_scroll
                    };
                    captured_samples.lock().unwrap().push(scroll);
                    return Some(Reply::json(if late {
                        sized_grid(scroll, 1600.0)
                    } else {
                        grid(scroll)
                    }));
                }
                None
            });
            let mut configured = unpaced();
            configured.scroll_delay = 0.09;
            configured.media = 0.025;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let before = validate_grid(&grid(initial_scroll), PROFILE).unwrap();
            let started = Instant::now();
            let actual = browser.scroll(&before, None).await.unwrap();
            assert_eq!(actual.scroll, if late_geometry { 400.0 } else { 700.0 });
            assert_eq!(actual.height, if late_geometry { 1600.0 } else { 2000.0 });
            assert!(started.elapsed() >= Duration::from_millis(80));
            assert_eq!(driver.count_script(&scroll_script), 1);
            {
                let samples = samples.lock().unwrap();
                assert!(samples.len() >= 3);
                assert_eq!(&samples[..2], &[moved_scroll, moved_scroll]);
                assert_eq!(samples.last(), Some(&actual.scroll));
            }
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn ambiguous_scroll_without_movement_is_never_replayed() {
        let scroll_script = scripts::scroll(PROFILE).unwrap();
        let expected_scroll = scroll_script.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status("/fixture_profile/")));
            }
            if script == expected_scroll {
                return Some(Reply::timeout());
            }
            if script == grid_script {
                return Some(Reply::json(grid(0.0)));
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let before = validate_grid(&grid(0.0), PROFILE).unwrap();
        assert_eq!(
            browser.scroll(&before, None).await.err().unwrap().kind,
            Kind::PipeTimeout
        );
        assert_eq!(driver.count_script(&scroll_script), 1);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn grid_motion_dispatch_refusals_are_closed_and_preserve_errors() {
        for reset in [true, false] {
            for (reply, rejected, kind, reason) in [
                ("loading", false, Kind::Grid, Some("loading")),
                ("wrong_page", false, Kind::Validation, Some("wrong_page")),
                (
                    "PRIVATE_RAW_REPLY https://private.invalid/?token=private",
                    false,
                    Kind::Grid,
                    Some("unclassified_reply"),
                ),
                ("navigation_failed", true, Kind::Navigation, None),
            ] {
                let mutation = if reset {
                    scripts::reset(PROFILE).unwrap()
                } else {
                    scripts::scroll(PROFILE).unwrap()
                };
                let expected_mutation = mutation.clone();
                let driver = Driver::new(move |request| {
                    if request["args"]["script"] == expected_mutation {
                        Some(if rejected {
                            Reply {
                                value: Err(reply),
                                delay: Duration::ZERO,
                            }
                        } else {
                            Reply::text(reply)
                        })
                    } else {
                        None
                    }
                });
                let mut browser =
                    Browser::begin(driver.pipe.clone(), unpaced(), Cancellation::default())
                        .await
                        .unwrap();
                let error = if reset {
                    browser.reset().await.err().unwrap()
                } else {
                    let before = validate_grid(&grid(0.0), PROFILE).unwrap();
                    browser.scroll(&before, None).await.err().unwrap()
                };
                assert_eq!(error.kind, kind);
                assert!(
                    error
                        .diagnostic()
                        .starts_with("Local operation profile_grid failed.")
                );
                browser.close().await.unwrap();
                let expected = reason
                    .map(|reason| {
                        format!(
                            "Browser refusal: profile_{}; reason={reason}.",
                            if reset { "reset" } else { "scroll" },
                        )
                    })
                    .into_iter()
                    .collect::<Vec<_>>();
                assert_eq!(driver.messages(), expected);
                assert!(
                    driver
                        .messages()
                        .iter()
                        .all(|message| !message.contains("PRIVATE_RAW_REPLY")
                            && !message.contains("https://"))
                );
                assert_eq!(driver.count_script(&mutation), 1);
                assert_eq!(driver.count_op("evaluate"), 1);
                for op in ["navigate", "reload", "replace"] {
                    assert_eq!(driver.count_op(op), 0);
                }
            }
        }
    }

    #[tokio::test]
    async fn reset_progress_deadline_diagnostic_preserves_error_and_single_mutation() {
        for unknown in [false, true] {
            let mutation = scripts::reset(PROFILE).unwrap();
            let expected_mutation = mutation.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let mut grids = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == expected_mutation {
                    Some(if unknown {
                        Reply::timeout()
                    } else {
                        Reply::text("reset")
                    })
                } else if script == scripts::STATUS {
                    Some(Reply::json(status("/fixture_profile/")))
                } else if script == grid_script {
                    grids += 1;
                    Some(Reply::json(grid(if grids == 1 { 240.0 } else { 120.0 })))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let error = browser.reset().await.err().unwrap();
            assert_eq!(error.kind, Kind::Grid);
            assert!(
                error
                    .diagnostic()
                    .starts_with("Local operation profile_grid failed.")
            );
            browser.close().await.unwrap();
            assert_eq!(
                driver.messages(),
                vec![format!(
                    "Browser failure: profile_reset; reason=top_not_observed; unknown_acknowledgement={unknown}; first_y=240; first_height=2000; first_viewport=800; last_y=120; last_height=2000; last_viewport=800."
                )]
            );
            assert_eq!(driver.count_script(&mutation), 1);
            assert!(driver.count_script(&scripts::grid(PROFILE).unwrap()) >= 2);
            for op in ["navigate", "reload", "replace"] {
                assert_eq!(driver.count_op(op), 0);
            }
        }
    }

    #[tokio::test]
    async fn scroll_progress_deadline_diagnostic_preserves_error_and_single_mutation() {
        for (unknown, seek) in [(false, false), (true, true)] {
            let mutation = if seek {
                scripts::seek(PROFILE, 600.0).unwrap()
            } else {
                scripts::scroll(PROFILE).unwrap()
            };
            let expected_mutation = mutation.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == expected_mutation {
                    Some(if unknown {
                        Reply::timeout()
                    } else {
                        Reply::text("scrolled")
                    })
                } else if script == scripts::STATUS {
                    Some(Reply::json(status("/fixture_profile/")))
                } else if script == grid_script {
                    Some(Reply::json(grid(0.0)))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let before = validate_grid(&grid(0.0), PROFILE).unwrap();
            let error = if seek {
                browser
                    .seek_grid_position(&before, 600.0, GridMotion::RestorePosition)
                    .await
                    .err()
                    .unwrap()
            } else {
                browser.scroll(&before, None).await.err().unwrap()
            };
            assert_eq!(
                error.kind,
                if unknown {
                    Kind::PipeTimeout
                } else {
                    Kind::Grid
                }
            );
            assert!(
                error
                    .diagnostic()
                    .starts_with("Local operation profile_grid failed.")
            );
            browser.close().await.unwrap();
            assert_eq!(
                driver.messages(),
                vec![format!(
                    "Browser failure: profile_scroll; reason=movement_not_confirmed; unknown_acknowledgement={unknown}; offset_required={seek}; before_y=0; before_height=2000; before_viewport=800; after_y=0; after_height=2000; after_viewport=800."
                )]
            );
            assert_eq!(driver.count_script(&mutation), 1);
            for op in ["navigate", "reload", "replace"] {
                assert_eq!(driver.count_op(op), 0);
            }
        }
    }

    #[tokio::test]
    async fn manual_review_pause_does_not_consume_grid_media_or_navigation_readiness() {
        for mode in ["grid", "media", "navigate"] {
            let mut statuses = 0;
            let mut grids = 0;
            let grid_script = scripts::grid(PROFILE).unwrap();
            let media_script = scripts::media(PROFILE, "Ab").unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    statuses += 1;
                    let mut value = status("/fixture_profile/");
                    if statuses == 1 {
                        value["state"] = json!("challenge");
                    }
                    return Some(Reply::json(value));
                }
                if script == grid_script {
                    grids += 1;
                    return Some(Reply::json(if grids == 1 {
                        json!({"kind":"loading"})
                    } else {
                        grid(0.0)
                    }));
                }
                if script == media_script {
                    return Some(Reply::json(media()));
                }
                None
            });
            let mut configured = settings();
            configured.navigation = 0.3;
            configured.media = 0.3;
            configured.restriction_action = "pause".into();
            configured.restriction_pause = 0.08;
            configured.restriction_max_pauses = 1;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            match mode {
                "grid" => {
                    browser.grid().await.unwrap();
                }
                "media" => {
                    browser.media("Ab", None).await.unwrap();
                }
                _ => {
                    browser.navigate(PROFILE_URL).await.unwrap();
                }
            }
            assert!(browser.review_pause_elapsed() >= Duration::from_millis(70));
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn restored_grid_position_reuses_verified_entry_without_direct_post_navigation() {
        for restored_scroll in [0.0, 500.0] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let previous_probe = scripts::anchor(PROFILE, "Previous", false).unwrap();
            let previous_click = scripts::anchor(PROFILE, "Previous", true).unwrap();
            let next_probe = scripts::anchor(PROFILE, "Next", false).unwrap();
            let next_click = scripts::anchor(PROFILE, "Next", true).unwrap();
            let expected_click = next_click.clone();
            let history = scripts::history(PROFILE, "Previous").unwrap();
            let expected_history = history.clone();
            let seek = scripts::seek(PROFILE, 2000.0).unwrap();
            let expected_seek = seek.clone();
            let mut path = "/fixture_profile/";
            let mut scroll = 2000.0;
            let mut restored = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status(path)))
                } else if script == grid_script {
                    Some(Reply::json(sized_grid(scroll, 5000.0)))
                } else if script == previous_probe {
                    Some(Reply::text("found"))
                } else if script == previous_click {
                    path = "/p/Previous/";
                    Some(Reply::text("clicked"))
                } else if script == expected_history {
                    path = "/fixture_profile/";
                    scroll = restored_scroll;
                    Some(Reply::text("back_started"))
                } else if script == next_probe {
                    Some(Reply::text(if restored { "found" } else { "not_found" }))
                } else if script == expected_seek {
                    scroll = 2000.0;
                    restored = true;
                    Some(Reply::text("scrolled"))
                } else if script == expected_click {
                    assert!(restored, "A position hint alone never admits a click");
                    path = "/p/Next/";
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            browser.open_post("Previous").await.unwrap();
            assert_eq!(browser.grid_position.as_ref().unwrap().scroll, 2000.0);
            browser.open_post("Next").await.unwrap();
            assert_eq!(driver.count_script(&seek), 1);
            assert_eq!(driver.count_script(&next_click), 1);
            assert_eq!(driver.count_script(&history), 1);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), 0);
            assert!(driver.messages().iter().any(|message| {
                message.starts_with("Restoring profile grid position: currently loaded ")
            }));
            browser.close().await.unwrap();
            assert!(browser.grid_position.is_none());
        }
    }

    #[tokio::test]
    async fn remembered_depth_survives_a_shrunken_grid_and_progressive_regrowth() {
        let mut failures = Vec::new();
        for target_specific in [false, true] {
            let depth = if target_specific { 4800.0 } else { 6000.0 };
            let grid_script = scripts::grid(PROFILE).unwrap();
            let previous_probe = scripts::anchor(PROFILE, "Previous", false).unwrap();
            let previous_click = scripts::anchor(PROFILE, "Previous", true).unwrap();
            let next_probe = scripts::anchor(PROFILE, "Next", false).unwrap();
            let next_click = scripts::anchor(PROFILE, "Next", true).unwrap();
            let expected_click = next_click.clone();
            let history = scripts::history(PROFILE, "Previous").unwrap();
            let expected_history = history.clone();
            let up = scripts::search(PROFILE, "up").unwrap();
            let expected_up = up.clone();
            let down = scripts::search(PROFILE, "down").unwrap();
            let expected_down = down.clone();
            let seeks = [1200.0, 3000.0, depth]
                .map(|target| (scripts::seek(PROFILE, target).unwrap(), target));
            let expected_seeks = seeks.clone();
            let mut path = "/fixture_profile/";
            let mut scroll = 6000.0;
            let mut height = 8000.0;
            let mut pending_growth = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status(path)))
                } else if script == grid_script {
                    if pending_growth {
                        height = if height == 2000.0 { 3800.0 } else { 7400.0 };
                        pending_growth = false;
                    }
                    Some(Reply::json(sized_grid(scroll, height)))
                } else if script == previous_probe {
                    Some(Reply::text("found"))
                } else if script == previous_click {
                    path = "/p/Previous/";
                    Some(Reply::text("clicked"))
                } else if script == expected_history {
                    path = "/fixture_profile/";
                    scroll = 0.0;
                    height = 2000.0;
                    Some(Reply::text("back_started"))
                } else if script == next_probe {
                    if scroll == depth {
                        Some(Reply::text("found"))
                    } else {
                        pending_growth = scroll == height - 800.0 && height < 7400.0;
                        Some(Reply::text("not_found"))
                    }
                } else if let Some((_, target)) = expected_seeks
                    .iter()
                    .find(|(expected, _)| script == expected)
                {
                    assert!(
                        *target <= height - 800.0,
                        "A seek stays within loaded geometry"
                    );
                    scroll = *target;
                    Some(Reply::text("scrolled"))
                } else if script == expected_up {
                    scroll = (scroll - 600.0).max(0.0);
                    Some(Reply::text("scrolled"))
                } else if script == expected_down {
                    scroll = (scroll + 600.0).min(height - 800.0);
                    Some(Reply::text("scrolled"))
                } else if script == expected_click {
                    assert_eq!(scroll, depth, "Only a fresh exact target admits the click");
                    path = "/p/Next/";
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.max_scrolls = 3;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            browser.open_post("Previous").await.unwrap();
            assert_eq!(browser.grid_position.as_ref().unwrap().scroll, 6000.0);
            if target_specific {
                browser.remember_post_grid_position("Next", depth);
            }
            if let Err(error) = browser.open_post("Next").await {
                failures.push((target_specific, error.kind));
                browser.close().await.unwrap();
                continue;
            }
            for (seek, _) in seeks {
                assert_eq!(driver.count_script(&seek), 1);
            }
            assert_eq!(driver.count_script(&up), 0);
            assert_eq!(driver.count_script(&down), 0);
            assert_eq!(driver.count_script(&next_click), 1);
            assert_eq!(driver.count_script(&history), 1);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(browser.post_grid_positions["Next"].scroll, depth);
            browser.close().await.unwrap();
        }
        assert!(
            failures.is_empty(),
            "Failed target-specific modes: {failures:?}"
        );
    }

    #[tokio::test]
    async fn bottom_hydration_growth_reopens_search_before_deferral() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Deep", false).unwrap();
        let click = scripts::anchor(PROFILE, "Deep", true).unwrap();
        let expected_click = click.clone();
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let mut reads = 0;
        let mut grown = false;
        let mut moved = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/Deep/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                reads += 1;
                grown |= reads >= 4;
                Some(Reply::json(sized_grid(
                    if moved { 700.0 } else { 0.0 },
                    if grown { 2000.0 } else { 800.0 },
                )))
            } else if script == anchor {
                Some(Reply::text(if moved { "found" } else { "not_found" }))
            } else if script == expected_search {
                assert!(grown, "The old rendered bottom cannot admit a scroll");
                moved = true;
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert!(moved);
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Deep").await.unwrap();
        assert_eq!(driver.count_script(&search), 1);
        assert_eq!(driver.count_script(&click), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert!(
            driver.messages().iter().any(|message| {
                message.starts_with("Waiting for profile grid: currently loaded ")
            })
        );
        assert!(
            driver
                .messages()
                .iter()
                .all(|message| !message.contains("anchor_search;"))
        );
        browser.close().await.unwrap();
    }

    #[derive(Clone, Copy)]
    enum DiscoveryBottomCase {
        DelayedRows,
        FinalReadRows,
        IntermediateScrollRows,
        Stable,
        Cancelled,
        Budget,
        CountOnly,
        CoverageOnly,
    }

    async fn discovery_bottom_case(case: DiscoveryBottomCase) {
        use crate::{
            journal::Journal,
            lease::Lease,
            test_http::{Peer, Reply as HttpReply, claim},
        };
        use std::os::unix::fs::PermissionsExt;
        use uuid::Uuid;

        let job = claim(Uuid::new_v4());
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        journal
            .begin(job.campaign_id, Some(PROFILE.into()), &"a".repeat(64))
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let accepted = |code: &str, id: i64| {
            json!({"accepted":[{"shortcode":code,"post_id":id,
                "disposition":"new","frontier_member":false}],"scan_state":"accepting","duplicate":false})
        };
        let has_rows = matches!(
            case,
            DiscoveryBottomCase::DelayedRows
                | DiscoveryBottomCase::FinalReadRows
                | DiscoveryBottomCase::IntermediateScrollRows
        );
        let succeeds = has_rows
            || matches!(
                case,
                DiscoveryBottomCase::Stable
                    | DiscoveryBottomCase::CountOnly
                    | DiscoveryBottomCase::CoverageOnly
            );
        let mut replies = vec![
            HttpReply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            ),
            HttpReply::Json(200, accepted("First", 1)),
        ];
        if has_rows {
            replies.push(HttpReply::Json(200, accepted("Late", 2)));
        }
        if succeeds {
            replies.push(HttpReply::Json(
                200,
                json!({"accepted":[],"scan_state":"accepting","duplicate":false}),
            ));
            let codes = if has_rows {
                vec!["First", "Late"]
            } else {
                vec!["First"]
            };
            replies.push(HttpReply::Json(
                200,
                json!({
                    "job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                    "scope_total":codes.len(),"history_terminal_count":0,"next_after_post_id":null,
                    "coverage_closed":false,"unresolved_count":0,
                    "posts":codes.iter().enumerate().map(|(index,code)|json!({
                        "post_id":index+1,"shortcode":code,
                        "canonical_url":format!("https://www.instagram.com/p/{code}/"),
                        "discovery_position":index+1,"membership_state":"verified"})).collect::<Vec<_>>()
                }),
            ));
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let cancellation = Cancellation::default();
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal.clone(),
            cancellation.clone(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let cancel_at_read = cancellation.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let scroll_script = scripts::scroll(PROFILE).unwrap();
        let expected_scroll = scroll_script.clone();
        let mut reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == scripts::search(PROFILE, "up").unwrap() {
                Some(Reply::text("edge"))
            } else if script == expected_scroll {
                Some(Reply::text(
                    if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) && reads == 1 {
                        "scrolled"
                    } else {
                        "bottom"
                    },
                ))
            } else if script == grid_script {
                reads += 1;
                let late = match case {
                    DiscoveryBottomCase::DelayedRows => reads >= 4,
                    DiscoveryBottomCase::FinalReadRows | DiscoveryBottomCase::Budget => reads >= 3,
                    DiscoveryBottomCase::IntermediateScrollRows => (2..=3).contains(&reads),
                    _ => false,
                };
                if matches!(case, DiscoveryBottomCase::Cancelled) && reads == 3 {
                    cancel_at_read.cancel();
                }
                let mut grid = if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
                    // Both movement samples contain the newly mounted tile.
                    // The fresh post-dwell read has already lost it.
                    let mut grid = sized_grid(if reads == 1 { 0.0 } else { 680.0 }, 1480.0);
                    grid["profilePostCount"] = json!(2);
                    grid
                } else {
                    sized_grid(0.0, 800.0)
                };
                let codes = if late {
                    vec!["First", "Late"]
                } else {
                    vec!["First"]
                };
                grid["links"] = json!(
                    codes
                        .iter()
                        .map(|code| format!("https://www.instagram.com/p/{code}/"))
                        .collect::<Vec<_>>()
                );
                grid["observations"] = json!(
                    codes
                        .iter()
                        .map(|code| json!({
                    "url":format!("https://www.instagram.com/p/{code}/"),"pin_state":"unpinned",
                    "owner":PROFILE,"ownership":"exact_profile_grid"}))
                        .collect::<Vec<_>>()
                );
                grid["postObservationCount"] = json!(codes.len());
                if matches!(case, DiscoveryBottomCase::CountOnly) && reads == 3 {
                    grid["profilePostCount"] = json!(2);
                }
                if matches!(case, DiscoveryBottomCase::CoverageOnly) && reads >= 3 {
                    grid["coverageIncomplete"] = json!(true);
                }
                let mut reply = Reply::json(grid);
                if matches!(
                    case,
                    DiscoveryBottomCase::FinalReadRows | DiscoveryBottomCase::CountOnly
                ) && reads == 3
                {
                    reply.delay = Duration::from_millis(35);
                }
                Some(reply)
            } else {
                None
            }
        });
        let mut configured = unpaced();
        configured.automation = 0.2;
        configured.navigation = 0.2;
        configured.media = 0.02;
        configured.idle_checks = 1;
        if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
            configured.scroll_delay = 0.035;
        }
        configured.max_scrolls = if matches!(case, DiscoveryBottomCase::Budget) {
            2
        } else {
            10
        };
        let mut browser = Browser::begin(
            driver.pipe.clone(),
            configured,
            lease.browser_cancellation(),
        )
        .await
        .unwrap();
        let result = discovery::discover(&mut browser, &peer.client, &job, &journal, &lease).await;
        let result = if matches!(case, DiscoveryBottomCase::CoverageOnly) {
            let mut observed = result.unwrap();
            assert_eq!(
                discovery::close(
                    &mut observed,
                    &peer.client,
                    &job,
                    &journal,
                    &browser.settings,
                    &lease,
                    &driver.pipe
                )
                .await
                .unwrap_err()
                .kind,
                Kind::IncompleteWork
            );
            Ok(observed)
        } else {
            result
        };
        lease.stop().await.unwrap();
        match case {
            DiscoveryBottomCase::Cancelled => assert_eq!(result.err().unwrap().kind, Kind::Stopped),
            DiscoveryBottomCase::Budget => assert_eq!(result.err().unwrap().kind, Kind::Grid),
            DiscoveryBottomCase::CountOnly => {
                let observed = result.unwrap();
                assert!(!observed.coverage_closed);
                assert_eq!(observed.shortcodes, vec!["First"]);
                assert_eq!(browser.known_profile_post_count(), Some(2));
                // Later unknown header reads retain context; they do not
                // manufacture a new scope denominator or coverage closure.
                assert_eq!(browser.grid().await.unwrap().profile_post_count, None);
                assert_eq!(browser.known_profile_post_count(), Some(2));
            }
            _ => {
                let observed = result.unwrap();
                assert_eq!(observed.scope_total, if has_rows { 2 } else { 1 });
                assert_eq!(
                    observed.shortcodes,
                    if has_rows {
                        vec!["Late", "First"]
                    } else {
                        vec!["First"]
                    }
                );
            }
        }
        let captured = peer.finish().await;
        let final_batches = captured
            .iter()
            .filter(|record| record.body["scan"]["final_batch"] == true)
            .collect::<Vec<_>>();
        assert!(final_batches.is_empty());
        if let Some(final_batch) = final_batches.first() {
            assert_eq!(final_batch.body["scan"]["reached_end"], true);
        }
        assert!(
            driver
                .messages()
                .iter()
                .any(|message| message.starts_with("Waiting for discovery grid:"))
        );
        assert_eq!(driver.count_op("reload"), 0);
        if matches!(case, DiscoveryBottomCase::Budget) {
            assert_eq!(driver.count_script(&scroll_script), 1);
        }
        if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
            let registered: Vec<_> = captured
                .iter()
                .filter(|record| record.body["scan"]["final_batch"] == false)
                .flat_map(|record| record.body["posts"].as_array().unwrap())
                .map(|post| {
                    (
                        post["shortcode"].as_str().unwrap(),
                        post["position"].as_i64().unwrap(),
                    )
                })
                .collect();
            assert_eq!(registered, vec![("First", 1), ("Late", 2)]);
            assert_eq!(
                driver.count_script(&scroll_script),
                2,
                "new intermediate membership resets idle"
            );
        }
        if !matches!(case, DiscoveryBottomCase::Cancelled) {
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn finite_scope_bottom_growth_preserves_primary_coverage_refusal() {
        discovery_bottom_case(DiscoveryBottomCase::CoverageOnly).await;
    }

    #[tokio::test]
    async fn finite_scope_bottom_header_context_allows_early_verified_worklist() {
        discovery_bottom_case(DiscoveryBottomCase::CountOnly).await;
    }

    #[tokio::test]
    async fn discovery_bottom_wait_registers_delayed_rows_in_the_same_pass() {
        discovery_bottom_case(DiscoveryBottomCase::DelayedRows).await;
    }

    #[tokio::test]
    async fn discovery_bottom_wait_keeps_growth_from_the_final_admitted_read() {
        discovery_bottom_case(DiscoveryBottomCase::FinalReadRows).await;
    }

    #[tokio::test]
    async fn discovery_scroll_registers_a_validated_tile_missing_after_dwell() {
        discovery_bottom_case(DiscoveryBottomCase::IntermediateScrollRows).await;
    }

    #[tokio::test]
    async fn discovery_bottom_wait_confirms_stable_bottom_before_closing() {
        discovery_bottom_case(DiscoveryBottomCase::Stable).await;
    }

    #[tokio::test]
    async fn discovery_bottom_wait_cancellation_does_not_close_discovery() {
        discovery_bottom_case(DiscoveryBottomCase::Cancelled).await;
    }

    #[tokio::test]
    async fn discovery_bottom_wait_does_not_extend_the_scan_budget() {
        discovery_bottom_case(DiscoveryBottomCase::Budget).await;
    }

    #[tokio::test]
    async fn final_bottom_read_can_make_target_available_without_a_reload() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
        let click = scripts::anchor(PROFILE, "Target", true).unwrap();
        let expected_click = click.clone();
        let mut reads = 0;
        let mut appeared = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/Target/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                reads += 1;
                let mut reply = Reply::json(sized_grid(0.0, if appeared { 2000.0 } else { 800.0 }));
                if reads == 2 {
                    appeared = true;
                    reply = Reply::json(sized_grid(0.0, 2000.0));
                    reply.delay = Duration::from_millis(30);
                }
                Some(reply)
            } else if script == anchor {
                Some(Reply::text(if appeared { "found" } else { "not_found" }))
            } else if script == expected_click {
                assert!(
                    appeared,
                    "The final read must still be followed by a verified click"
                );
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.02;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Target").await.unwrap();
        assert_eq!(driver.count_script(&click), 1);
        assert_eq!(driver.count_op("reload"), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        assert!(driver.messages().iter().all(|message| {
            !message.starts_with("Waiting for profile grid: reloading the exact profile once")
        }));
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn profile_link_search_rechecks_one_verified_intermediate_offset() {
        for (mode, offset, expect_seek, expect_click) in [
            ("verified", 300.0, true, true),
            ("still_missing", 300.0, true, false),
            ("stationary_ack", 300.0, true, false),
            ("unresolved", 300.0, false, false),
            ("same_offset", 600.0, false, false),
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
            let click = scripts::anchor(PROFILE, "Target", true).unwrap();
            let down = scripts::search(PROFILE, "down").unwrap();
            let seek = scripts::seek(PROFILE, 300.0).unwrap();
            let expected_click = click.clone();
            let expected_down = down.clone();
            let expected_seek = seek.clone();
            let stationary_media = 0.05;
            let mut moves = 0;
            let mut movement_reads = 0;
            let mut missing_after_dwell = false;
            let mut sought = false;
            let mut seek_ack_at = None;
            let mut checked_after_seek = false;
            let mut clicked = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status(if clicked {
                        "/p/Target/"
                    } else {
                        "/fixture_profile/"
                    })))
                } else if script == grid_script {
                    let value = if sought && moves == 1 {
                        grid(if mode == "stationary_ack" {
                            600.0
                        } else {
                            300.0
                        })
                    } else if moves == 0 {
                        grid(0.0)
                    } else if moves == 1 {
                        movement_reads += 1;
                        if movement_reads <= 2 {
                            let mut value = grid(offset);
                            if mode == "unresolved" {
                                value["unresolvedMembers"] = json!([{
                                    "shortcode": "Target",
                                    "position": 1,
                                    "pin_state": "unpinned",
                                    "reason": "grid_membership_unresolved"
                                }]);
                            } else {
                                value["links"] = json!(["https://www.instagram.com/p/Target/"]);
                                value["observations"] = json!([{
                                    "url": "https://www.instagram.com/p/Target/",
                                    "pin_state": "unpinned",
                                    "owner": PROFILE,
                                    "ownership": "exact_profile_grid",
                                    "position": 1
                                }]);
                                value["postObservationCount"] = json!(1);
                            }
                            value
                        } else {
                            grid(600.0)
                        }
                    } else {
                        grid(900.0)
                    };
                    Some(Reply::json(value))
                } else if script == anchor {
                    if sought {
                        if mode == "stationary_ack" && moves == 1 {
                            assert!(seek_ack_at.is_some_and(|at: Instant| {
                                at.elapsed() >= Duration::from_secs_f64(stationary_media)
                            }));
                        }
                        checked_after_seek = true;
                        Some(Reply::text(if expect_click {
                            "found"
                        } else {
                            "not_found"
                        }))
                    } else {
                        missing_after_dwell |= moves == 1 && movement_reads >= 3;
                        Some(Reply::text("not_found"))
                    }
                } else if script == expected_seek {
                    assert!(expect_seek && !sought && missing_after_dwell, "{mode}");
                    sought = true;
                    seek_ack_at = Some(Instant::now());
                    Some(Reply::text("scrolled"))
                } else if script == expected_down {
                    assert!(
                        !sought || (mode == "stationary_ack" && checked_after_seek),
                        "{mode}"
                    );
                    moves += 1;
                    Some(Reply::text("scrolled"))
                } else if script == expected_click {
                    assert!(expect_click && checked_after_seek && !clicked, "{mode}");
                    clicked = true;
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.navigation = 0.5;
            configured.media = if mode == "stationary_ack" {
                stationary_media
            } else {
                0.5
            };
            configured.max_scrolls = if mode == "stationary_ack" { 3 } else { 2 };
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let result = browser.open_post("Target").await;
            if expect_click {
                result.unwrap();
                assert_eq!(browser.profile_link_shortcode(), Some("Target"), "{mode}");
            } else {
                assert_eq!(result.unwrap_err().kind, Kind::Navigation, "{mode}");
                assert_eq!(browser.profile_link_shortcode(), None, "{mode}");
            }
            assert_eq!(
                driver.count_script(&seek),
                usize::from(expect_seek),
                "{mode}"
            );
            assert_eq!(
                driver.count_script(&click),
                usize::from(expect_click),
                "{mode}"
            );
            assert_eq!(
                driver.count_script(&down),
                if expect_seek && mode != "stationary_ack" {
                    1
                } else {
                    2
                },
                "{mode}"
            );
            assert_eq!(driver.count_op("reload"), 0, "{mode}");
            assert_eq!(driver.count_op("navigate"), 0, "{mode}");
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn one_fresh_profile_load_recovers_target_missing_at_confirmed_bottom() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
        let click = scripts::anchor(PROFILE, "Target", true).unwrap();
        let expected_click = click.clone();
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let mut fresh = false;
        let mut moved = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                fresh = true;
                return Some(Reply::text("reload_scheduled"));
            }
            if script == scripts::STATUS {
                Some(Reply::json(status(if clicked {
                    "/p/Target/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                Some(Reply::json(sized_grid(
                    if moved { 700.0 } else { 0.0 },
                    if fresh { 2000.0 } else { 800.0 },
                )))
            } else if script == anchor {
                Some(Reply::text(if fresh && moved {
                    "found"
                } else {
                    "not_found"
                }))
            } else if script == expected_search {
                assert!(
                    fresh,
                    "A confirmed partial bottom must be recovered before another scroll"
                );
                moved = true;
                Some(Reply::text("scrolled"))
            } else if script == expected_click {
                assert!(
                    fresh && moved,
                    "Only freshly verified target evidence permits a click"
                );
                clicked = true;
                Some(Reply::text("clicked"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.02;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Target").await.unwrap();
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_script(&search), 1);
        assert_eq!(driver.count_script(&click), 1);
        assert!(driver.messages().iter().any(|message| {
            message.starts_with("Waiting for profile grid: reloading the exact profile once")
        }));
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn fresh_profile_recovery_shares_the_original_total_scroll_allowance() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let mut fresh = false;
        let mut scroll: f64 = 0.0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                fresh = true;
                scroll = 0.0;
                return Some(Reply::text("reload_scheduled"));
            }
            if script == scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(sized_grid(
                    scroll,
                    if fresh { 2000.0 } else { 1500.0 },
                )))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else if script == expected_search {
                scroll = (scroll + 700.0).min(if fresh { 1200.0 } else { 700.0 });
                Some(Reply::text("scrolled"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.navigation = 0.2;
        configured.media = 0.02;
        configured.max_scrolls = 2;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser.open_post("Absent").await.unwrap_err().kind,
            Kind::Navigation
        );
        browser.close().await.unwrap();
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_script(&search), 2);
        assert_eq!(driver.count_script(&click), 0);
        assert!(driver.messages().iter().any(|message| {
            message.contains("anchor_search; last=not_found; budget=max_scrolls; scrolls=2;")
        }));
    }

    #[tokio::test]
    async fn fresh_profile_recovery_never_replays_ambiguous_or_failed_reload() {
        for mode in [
            "unknown_reload",
            "wrong_page",
            "unowned_grid",
            "loading_document",
            "cancelled",
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
            let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
            let cancellation = Cancellation::default();
            let trigger = cancellation.clone();
            let mut fresh = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if request["op"] == "reload" {
                    assert_eq!(request["args"]["url"], PROFILE_URL);
                    fresh = true;
                    return Some(match mode {
                        "unknown_reload" => Reply::timeout(),
                        "wrong_page" => Reply::text("wrong_page"),
                        "cancelled" => {
                            trigger.cancel();
                            Reply::text("reload_scheduled")
                        }
                        _ => Reply::text("reload_scheduled"),
                    });
                }
                if script == scripts::STATUS {
                    let mut current = status("/fixture_profile/");
                    if fresh && mode == "loading_document" {
                        current["ready"] = json!("loading");
                    }
                    Some(Reply::json(current))
                } else if script == grid_script {
                    Some(Reply::json(if fresh && mode == "unowned_grid" {
                        json!({"kind":"wrong_page"})
                    } else {
                        sized_grid(0.0, 800.0)
                    }))
                } else if script == anchor {
                    Some(Reply::text("not_found"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.navigation = 0.1;
            configured.media = 0.02;
            configured.navigation_retries = 3;
            let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
                .await
                .unwrap();
            let expected = match mode {
                "unknown_reload" => Kind::PipeTimeout,
                "wrong_page" | "unowned_grid" => Kind::Validation,
                "cancelled" => Kind::Stopped,
                _ => Kind::Navigation,
            };
            assert_eq!(
                browser.open_post("Absent").await.unwrap_err().kind,
                expected
            );
            browser.close().await.unwrap();
            assert_eq!(driver.count_op("reload"), 1);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_script(&click), 0);
            assert_eq!(
                driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
                0
            );
        }
    }

    #[tokio::test]
    async fn missing_link_skip_requires_healthy_direct_and_reloaded_profile_proof() {
        for (eligible, owner, metadata, health, should_skip) in [
            (false, "owner_missing", None, "ready", true),
            (false, "owner_unverified", None, "ready", true),
            (false, "possible_collaborator", None, "ready", false),
            (true, "possible_collaborator", None, "ready", false),
            (
                false,
                "unavailable",
                Some("membership_unverified"),
                "ready",
                true,
            ),
            (
                true,
                "unavailable",
                Some("membership_unverified"),
                "ready",
                false,
            ),
            (
                true,
                "unavailable",
                Some("membership_refusal_missing_exact_marker"),
                "ready",
                false,
            ),
            (
                false,
                "unavailable",
                Some("membership_unavailable"),
                "ready",
                true,
            ),
            (
                true,
                "unavailable",
                Some("membership_unavailable"),
                "ready",
                true,
            ),
            (
                true,
                "unavailable",
                Some("membership_unavailable"),
                "unavailable",
                false,
            ),
            (false, "owner_missing", None, "unavailable", false),
        ] {
            let mut path = "/fixture_profile/".to_owned();
            let driver = Driver::new(move |request| {
                if request["op"] == "navigate" {
                    path = request["args"]["url"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches("https://www.instagram.com")
                        .to_owned();
                    return Some(Reply::text("started"));
                }
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut reply = status(&path);
                    reply["hasMain"] = json!(true);
                    Some(Reply::json(reply))
                } else if script == scripts::worklist_media(PROFILE, "Absent").unwrap() {
                    Some(Reply::json(
                        json!({"kind":"loading","reason":"missing_post_owner"}),
                    ))
                } else if script == scripts::ownership_skip_check(PROFILE, "Absent", false).unwrap()
                {
                    assert_eq!(path, "/p/Absent/");
                    Some(Reply::text(owner))
                } else if script == scripts::membership_check(PROFILE, "Absent").unwrap() {
                    assert_eq!(path, "/p/Absent/");
                    assert_eq!(
                        request["args"]["ownership_document"]["entry"],
                        "membership_check"
                    );
                    Some(Reply::text(
                        metadata.expect("Only unavailable ownership uses metadata"),
                    ))
                } else if script == scripts::grid(PROFILE).unwrap() {
                    assert_eq!(path, "/fixture_profile/");
                    Some(Reply::json(sized_grid(0.0, 800.0)))
                } else if script == scripts::anchor(PROFILE, "Absent", false).unwrap() {
                    Some(Reply::text("not_found"))
                } else if script == scripts::profile_ownership_health(PROFILE).unwrap() {
                    Some(Reply::text(health))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.navigation = 0.2;
            configured.media = 0.03;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let member = if eligible {
                workflow::WorklistPost::ownership_skip_fixture("Absent", PROFILE)
            } else {
                workflow::WorklistPost::fixture("Absent", PROFILE)
            };
            let error = browser.open_worklist_post(member).await.unwrap_err();
            assert_eq!(error.kind, Kind::Navigation);
            assert_eq!(error.is_settled_missing_profile_link(), health == "ready");
            assert_eq!(
                workflow::permanent_skip(&error),
                should_skip.then_some(("navigation", "navigation_failed"))
            );
            assert_eq!(driver.count_op("reload"), 1);
            assert_eq!(
                driver.count_script(&scripts::membership_check(PROFILE, "Absent").unwrap()),
                usize::from(metadata.is_some())
            );
            assert_eq!(
                driver.count_script(&scripts::anchor(PROFILE, "Absent", true).unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn worklist_grid_refusal_reacquires_only_after_an_explicit_refusal() {
        for (repeat, unknown_at_read, recovered) in [
            (false, None, false),
            (true, None, false),
            (false, Some(2), false),
            (false, Some(4), false),
            (false, None, true),
        ] {
            let mut reopened = false;
            let mut entered = false;
            let mut reads = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if request["op"] == "navigate" {
                    assert_eq!(request["args"]["url"], PROFILE_URL);
                    reopened = true;
                    return Some(Reply::text("started"));
                }
                if script == scripts::STATUS {
                    Some(Reply::json(status(if entered {
                        "/p/Absent/"
                    } else {
                        "/fixture_profile/"
                    })))
                } else if script == scripts::grid(PROFILE).unwrap() {
                    reads += 1;
                    Some(Reply::json(
                        if unknown_at_read == Some(reads) || (repeat && reads > 1) {
                            json!({"kind":"wrong_page"})
                        } else {
                            grid(if unknown_at_read == Some(4) && reads > 1 {
                                80.0
                            } else {
                                0.0
                            })
                        },
                    ))
                } else if script == scripts::anchor(PROFILE, "Absent", false).unwrap() {
                    Some(Reply::text(if recovered && reopened {
                        "found"
                    } else {
                        "not_found"
                    }))
                } else if script == scripts::anchor(PROFILE, "Absent", true).unwrap() {
                    assert!(recovered && reopened);
                    entered = true;
                    Some(Reply::text("clicked"))
                } else if script == scripts::search(PROFILE, "down").unwrap() {
                    Some(if unknown_at_read.is_some() {
                        Reply::timeout()
                    } else {
                        Reply::text("wrong_page")
                    })
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), unpaced(), Cancellation::default())
                    .await
                    .unwrap();
            let error = browser.open_worklist_profile_link("Absent", true).await;
            if recovered {
                error.unwrap();
                assert_eq!(browser.profile_link_shortcode(), Some("Absent"));
                assert_eq!(driver.count_op("navigate"), 1);
                browser.close().await.unwrap();
                continue;
            }
            let error = error.unwrap_err();
            if unknown_at_read.is_some() {
                assert_eq!(error.kind, Kind::PipeTimeout);
                assert_eq!(driver.count_op("navigate"), 0);
            } else {
                assert!(error.is_grid_route_refusal());
                assert!(error.diagnostic().contains(if repeat {
                    "reading the grid"
                } else {
                    "scrolling the grid"
                }));
                assert_eq!(driver.count_op("navigate"), 1);
            }
            assert_eq!(workflow::permanent_skip(&error), None);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn absent_anchor_at_bottom_remains_finite_and_cancellable() {
        for cancel in [false, true] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
            let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
            let cancellation = Cancellation::default();
            let trigger = cancellation.clone();
            let mut reads = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status("/fixture_profile/")))
                } else if script == grid_script {
                    reads += 1;
                    if cancel && reads >= 3 {
                        trigger.cancel();
                    }
                    Some(Reply::json(sized_grid(0.0, 800.0)))
                } else if script == anchor {
                    Some(Reply::text("not_found"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.navigation = 0.2;
            configured.media = 0.03;
            let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation)
                .await
                .unwrap();
            let result = tokio::time::timeout(Duration::from_secs(2), browser.open_post("Absent"))
                .await
                .expect("Rendered bottom waiting must remain bounded");
            assert_eq!(
                result.unwrap_err().kind,
                if cancel {
                    Kind::Stopped
                } else {
                    Kind::Navigation
                }
            );
            browser.close().await.unwrap();
            assert_eq!(driver.count_script(&click), 0);
            assert_eq!(
                driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
                0
            );
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), usize::from(!cancel));
            if !cancel {
                assert!(driver.messages().iter().any(|message| {
                    message.contains("anchor_search; last=not_found; budget=bottom; scrolls=0;")
                }));
            }
        }
    }

    #[tokio::test]
    async fn grid_seek_preserves_owner_refusal_and_ambiguous_acknowledgment_rules() {
        for mode in [
            "wrong_page",
            "unknown_stationary",
            "unknown_growth",
            "unknown_moved",
        ] {
            let seek = scripts::seek(PROFILE, 700.0).unwrap();
            let expected_seek = seek.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let mut dispatched = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status("/fixture_profile/")))
                } else if script == expected_seek {
                    dispatched = true;
                    Some(if mode == "wrong_page" {
                        Reply::text("wrong_page")
                    } else {
                        Reply::timeout()
                    })
                } else if script == grid_script {
                    Some(Reply::json(if mode == "unknown_growth" && dispatched {
                        sized_grid(0.0, 2200.0)
                    } else {
                        grid(if dispatched && mode == "unknown_moved" {
                            700.0
                        } else {
                            0.0
                        })
                    }))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let before = validate_grid(&grid(0.0), PROFILE).unwrap();
            let result = browser
                .seek_grid_position(&before, 700.0, GridMotion::RestorePosition)
                .await;
            match mode {
                "wrong_page" => assert_eq!(result.err().unwrap().kind, Kind::Validation),
                "unknown_stationary" | "unknown_growth" => {
                    assert_eq!(result.err().unwrap().kind, Kind::PipeTimeout)
                }
                _ => assert_eq!(result.unwrap().scroll, 700.0),
            }
            assert_eq!(driver.count_script(&seek), 1);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(driver.count_op("reload"), 0);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn finding_one_post_learns_a_later_target_without_another_grid_sweep() {
        fn observed_grid(scroll: f64) -> Value {
            let mut frame = sized_grid(scroll, 5000.0);
            let shortcode = if scroll == 1000.0 {
                Some("LookupB")
            } else if scroll == 2000.0 {
                Some("LookupA")
            } else {
                None
            };
            if let Some(shortcode) = shortcode {
                let url = format!("https://www.instagram.com/p/{shortcode}/");
                frame["links"] = json!([url]);
                frame["observations"] = json!([{
                    "url": url, "pin_state": "unpinned",
                    "owner": PROFILE, "ownership": "exact_profile_grid"
                }]);
                frame["postObservationCount"] = json!(1);
            }
            frame
        }
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor_a = scripts::anchor(PROFILE, "LookupA", false).unwrap();
        let anchor_b = scripts::anchor(PROFILE, "LookupB", false).unwrap();
        let click_a = scripts::anchor(PROFILE, "LookupA", true).unwrap();
        let click_b = scripts::anchor(PROFILE, "LookupB", true).unwrap();
        let expected_click_a = click_a.clone();
        let expected_click_b = click_b.clone();
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let seek_b = scripts::seek(PROFILE, 1000.0).unwrap();
        let expected_seek_b = seek_b.clone();
        let history = scripts::history(PROFILE, "LookupA").unwrap();
        let mut scroll = 0.0;
        let mut route = "/fixture_profile/";
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status(route)))
            } else if script == grid_script {
                Some(Reply::json(observed_grid(scroll)))
            } else if script == anchor_a {
                Some(Reply::text(if scroll == 2000.0 {
                    "found"
                } else {
                    "not_found"
                }))
            } else if script == anchor_b {
                Some(Reply::text(if scroll == 1000.0 {
                    "found"
                } else {
                    "not_found"
                }))
            } else if script == expected_search {
                scroll += 1000.0;
                Some(Reply::text("scrolled"))
            } else if script == expected_seek_b {
                scroll = 1000.0;
                Some(Reply::text("scrolled"))
            } else if script == expected_click_a {
                assert_eq!(scroll, 2000.0, "A coordinate is never click authority");
                route = "/p/LookupA/";
                Some(Reply::text("clicked"))
            } else if script == expected_click_b {
                assert_eq!(
                    scroll, 1000.0,
                    "The later target still requires a fresh exact hit"
                );
                route = "/p/LookupB/";
                Some(Reply::text("clicked"))
            } else if script == history {
                route = "/fixture_profile/";
                scroll = 0.0;
                Some(Reply::text("back_started"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.open_post("LookupA").await.unwrap();
        assert_eq!(driver.count_script(&search), 2);
        assert_eq!(browser.post_grid_positions["LookupB"].scroll, 1000.0);
        browser.open_post("LookupB").await.unwrap();
        assert_eq!(driver.count_script(&search), 2);
        assert_eq!(driver.count_script(&seek_b), 1);
        assert_eq!(driver.count_script(&click_a), 1);
        assert_eq!(driver.count_script(&click_b), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn only_validated_grid_returns_learn_new_post_hints() {
        for mode in [
            "valid",
            "loading",
            "wrong_owner",
            "invalid_count",
            "wrong_page",
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let mut reads = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    return Some(Reply::json(status("/fixture_profile/")));
                }
                if script != grid_script {
                    return None;
                }
                reads += 1;
                let mut frame = grid(if reads == 1 { 1200.0 } else { 0.0 });
                frame["links"] = json!(["https://www.instagram.com/p/Observed/"]);
                frame["observations"] = json!([{
                    "url": "https://www.instagram.com/p/Observed/", "pin_state": "unpinned",
                    "owner": if mode == "wrong_owner" { "foreign_profile" } else { PROFILE },
                    "ownership": "exact_profile_grid"
                }]);
                frame["postObservationCount"] = json!(if mode == "invalid_count" { 0 } else { 1 });
                if mode == "loading" {
                    frame["kind"] = json!("loading");
                    frame["reason"] = json!("missing_profile_owner");
                } else if mode == "wrong_page" {
                    frame["kind"] = json!("wrong_page");
                }
                Some(Reply::json(frame))
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            browser.remember_post_grid_position("Preserved", 700.0);
            let result = browser.grid().await;
            if mode == "valid" {
                result.unwrap();
                browser.grid().await.unwrap();
                assert_eq!(browser.post_grid_positions["Observed"].scroll, 1200.0);
            } else {
                assert_eq!(
                    result.err().unwrap().kind,
                    match mode {
                        "loading" => Kind::Grid,
                        "wrong_page" => Kind::Validation,
                        _ => Kind::Protocol,
                    }
                );
                assert!(!browser.post_grid_positions.contains_key("Observed"));
            }
            assert_eq!(browser.post_grid_positions["Preserved"].scroll, 700.0);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn discovered_post_hints_restore_each_target_before_a_fresh_click() {
        for (start, target) in [(0.0, 2400.0), (3200.0, 800.0)] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "HintTarget", false).unwrap();
            let click = scripts::anchor(PROFILE, "HintTarget", true).unwrap();
            let expected_click = click.clone();
            let seek = scripts::seek(PROFILE, target).unwrap();
            let expected_seek = seek.clone();
            let mut restored = false;
            let mut clicked = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status(if clicked {
                        "/p/HintTarget/"
                    } else {
                        "/fixture_profile/"
                    })))
                } else if script == grid_script {
                    Some(Reply::json(sized_grid(
                        if restored { target } else { start },
                        5000.0,
                    )))
                } else if script == expected_seek {
                    restored = true;
                    Some(Reply::text("scrolled"))
                } else if script == anchor {
                    Some(Reply::text(if restored { "found" } else { "not_found" }))
                } else if script == expected_click {
                    assert!(restored, "A cached coordinate cannot authorize a click");
                    clicked = true;
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            let mut discovered = validate_grid(&sized_grid(target, 5000.0), PROFILE).unwrap();
            discovered.observations.push(Observation {
                shortcode: "HintTarget".into(),
                pin_state: "unpinned".into(),
                position: 1,
                membership_state: MembershipState::Verified,
            });
            browser.remember_grid_positions(&discovered);
            // A different previous post must not replace this target's own hint.
            browser.grid_position = Some(GridPositionHint {
                generation: browser.generation,
                profile: PROFILE.into(),
                scroll: 4200.0,
            });
            browser.open_post("HintTarget").await.unwrap();
            assert_eq!(driver.count_script(&seek), 1);
            assert_eq!(driver.count_script(&click), 1);
            for direction in ["up", "down"] {
                assert_eq!(
                    driver.count_script(&scripts::search(PROFILE, direction).unwrap()),
                    0
                );
            }
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_op("navigate"), 0);
            assert_eq!(browser.proven_shortcode(), Some("HintTarget"));
            assert_eq!(browser.post_grid_positions["HintTarget"].scroll, target);
            browser.close().await.unwrap();
            assert!(browser.post_grid_positions.is_empty());
            assert!(browser.post_grid_position_order.is_empty());
        }
    }

    #[tokio::test]
    async fn stale_post_hint_clamps_then_searches_without_replaying_an_unknown_seek() {
        for unknown in [false, true] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "HintTarget", false).unwrap();
            let click = scripts::anchor(PROFILE, "HintTarget", true).unwrap();
            let expected_click = click.clone();
            let seek = scripts::seek(PROFILE, 1200.0).unwrap();
            let expected_seek = seek.clone();
            let up = scripts::search(PROFILE, "up").unwrap();
            let expected_up = up.clone();
            let mut offset = 0.0;
            let mut clicked = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status(if clicked {
                        "/p/HintTarget/"
                    } else {
                        "/fixture_profile/"
                    })))
                } else if script == grid_script {
                    Some(Reply::json(grid(offset)))
                } else if script == expected_seek {
                    if unknown {
                        Some(Reply::timeout())
                    } else {
                        offset = 1200.0;
                        Some(Reply::text("scrolled"))
                    }
                } else if script == anchor {
                    Some(Reply::text(if offset == 600.0 {
                        "found"
                    } else {
                        "not_found"
                    }))
                } else if script == expected_up {
                    assert_eq!(offset, 1200.0);
                    offset = 600.0;
                    Some(Reply::text("scrolled"))
                } else if script == expected_click {
                    assert_eq!(offset, 600.0);
                    clicked = true;
                    Some(Reply::text("clicked"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.max_scrolls = 2;
            // Allow the bounded hydration wait before exercising stale fallback.
            configured.navigation = 2.0;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            let mut discovered = validate_grid(&sized_grid(9000.0, 10000.0), PROFILE).unwrap();
            discovered.observations.push(Observation {
                shortcode: "HintTarget".into(),
                pin_state: "unpinned".into(),
                position: 1,
                membership_state: MembershipState::Verified,
            });
            browser.remember_grid_positions(&discovered);
            let result = browser.open_post("HintTarget").await;
            if unknown {
                assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
            } else {
                result.unwrap();
                assert_eq!(browser.post_grid_positions["HintTarget"].scroll, 600.0);
            }
            assert_eq!(driver.count_script(&seek), 1);
            assert_eq!(driver.count_script(&up), usize::from(!unknown));
            assert_eq!(driver.count_script(&click), usize::from(!unknown));
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_op("navigate"), 0);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn stale_depth_is_abandoned_once_across_fresh_profile_recovery() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let click = scripts::anchor(PROFILE, "Absent", true).unwrap();
        let seek = scripts::seek(PROFILE, 1200.0).unwrap();
        let expected_seek = seek.clone();
        let up = scripts::search(PROFILE, "up").unwrap();
        let expected_up = up.clone();
        let down = scripts::search(PROFILE, "down").unwrap();
        let expected_down = down.clone();
        let mut offset = 0.0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if request["op"] == "reload" {
                assert_eq!(request["args"]["url"], PROFILE_URL);
                offset = 0.0;
                Some(Reply::text("reload_scheduled"))
            } else if script == scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(grid(offset)))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else if script == expected_seek {
                offset = 1200.0;
                Some(Reply::text("scrolled"))
            } else if script == expected_up {
                offset = (offset - 600.0).max(0.0);
                Some(Reply::text("scrolled"))
            } else if script == expected_down {
                offset = (offset + 600.0).min(1200.0);
                Some(Reply::text("scrolled"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 8;
        configured.navigation = 0.2;
        configured.media = 0.02;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.grid_position = Some(GridPositionHint {
            generation: browser.generation,
            profile: PROFILE.into(),
            scroll: 9000.0,
        });
        assert_eq!(
            browser.open_post("Absent").await.unwrap_err().kind,
            Kind::Navigation
        );
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(driver.count_script(&up), 2);
        assert_eq!(driver.count_script(&down), 4);
        assert_eq!(driver.count_script(&click), 0);
        assert_eq!(driver.count_op("reload"), 1);
        assert_eq!(driver.count_op("navigate"), 0);
        browser.close().await.unwrap();
        let messages = driver.messages();
        assert!(
            messages.iter().any(|message| {
                message.contains("anchor_search; last=not_found; budget=bottom; scrolls=7;")
            }),
            "{messages:?}"
        );
    }

    #[tokio::test]
    async fn post_grid_hints_are_bounded_ephemeral_and_never_cross_owner_generation() {
        let driver = Driver::new(|_| None);
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let mut frame = grid(0.0);
        frame["links"] = json!(["https://www.instagram.com/p/FirstSeen/"]);
        frame["observations"] = json!([{
            "url": "https://www.instagram.com/p/FirstSeen/",
            "pin_state": "unpinned",
            "owner": PROFILE,
            "ownership": "exact_profile_grid",
            "position": 1
        }]);
        frame["postObservationCount"] = json!(1);
        let mut observed = validate_grid(&frame, PROFILE).unwrap();
        browser.remember_grid_positions(&observed);
        observed.scroll = 1200.0;
        browser.remember_grid_positions(&observed);
        assert_eq!(browser.post_grid_positions["FirstSeen"].scroll, 0.0);
        for index in 0..MAX_POST_GRID_HINTS {
            browser.remember_post_grid_position(&format!("Bounded{index}"), 1200.0);
        }
        assert_eq!(browser.post_grid_positions.len(), MAX_POST_GRID_HINTS);
        assert_eq!(browser.post_grid_position_order.len(), MAX_POST_GRID_HINTS);
        assert!(!browser.post_grid_positions.contains_key("FirstSeen"));
        for scroll in [f64::NAN, f64::INFINITY, -1.0, 1e12 + 1.0] {
            browser.remember_post_grid_position("Unsafe", scroll);
        }
        assert!(!browser.post_grid_positions.contains_key("Unsafe"));
        for stale_generation in [false, true] {
            browser.remember_post_grid_position("Foreign", 1200.0);
            let hint = browser.post_grid_positions.get_mut("Foreign").unwrap();
            if stale_generation {
                hint.generation += 1;
            } else {
                hint.profile = "other_profile".into();
            }
            assert_eq!(browser.grid_restoration_target("Foreign", &observed), None);
            assert!(!browser.post_grid_positions.contains_key("Foreign"));
        }
        browser.replace().await.unwrap();
        assert!(browser.post_grid_positions.is_empty());
        assert!(browser.post_grid_position_order.is_empty());
        browser.remember_post_grid_position("Current", 1200.0);
        browser.close().await.unwrap();
        assert!(browser.post_grid_positions.is_empty());
        assert!(browser.post_grid_position_order.is_empty());
    }

    #[tokio::test]
    async fn grid_position_hint_cannot_cross_profile_or_generation() {
        for foreign_profile in [false, true] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    Some(Reply::json(status("/fixture_profile/")))
                } else if script == grid_script {
                    Some(Reply::json(grid(0.0)))
                } else if script == anchor {
                    Some(Reply::text("not_found"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            configured.max_scrolls = 0;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            browser.grid_position = Some(GridPositionHint {
                generation: browser.generation + u64::from(!foreign_profile),
                profile: if foreign_profile {
                    "other_profile"
                } else {
                    PROFILE
                }
                .into(),
                scroll: 700.0,
            });
            assert_eq!(
                browser.open_post("Absent").await.unwrap_err().kind,
                Kind::Navigation
            );
            assert!(browser.grid_position.is_none());
            assert_eq!(
                driver.count_script(&scripts::seek(PROFILE, 700.0).unwrap()),
                0
            );
            browser.close().await.unwrap();
        }
        let driver = Driver::new(|_| None);
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.grid_position = Some(GridPositionHint {
            generation: browser.generation,
            profile: PROFILE.into(),
            scroll: 700.0,
        });
        browser.replace().await.unwrap();
        assert!(browser.grid_position.is_none());
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn grid_seek_and_regular_moves_share_one_total_scroll_limit() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "Absent", false).unwrap();
        let seek = scripts::seek(PROFILE, 1200.0).unwrap();
        let expected_seek = seek.clone();
        let mut moved = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status("/fixture_profile/")))
            } else if script == grid_script {
                Some(Reply::json(grid(if moved { 1200.0 } else { 0.0 })))
            } else if script == anchor {
                Some(Reply::text("not_found"))
            } else if script == expected_seek {
                moved = true;
                Some(Reply::text("scrolled"))
            } else {
                None
            }
        });
        let mut configured = settings();
        configured.max_scrolls = 1;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.grid_position = Some(GridPositionHint {
            generation: browser.generation,
            profile: PROFILE.into(),
            scroll: 1200.0,
        });
        assert_eq!(
            browser.open_post("Absent").await.unwrap_err().kind,
            Kind::Navigation
        );
        browser.close().await.unwrap();
        assert_eq!(driver.count_script(&seek), 1);
        assert_eq!(
            driver.count_script(&scripts::search(PROFILE, "up").unwrap()),
            0
        );
        assert_eq!(
            driver.count_script(&scripts::search(PROFILE, "down").unwrap()),
            0
        );
        assert!(driver.messages().iter().any(|message| {
            message.contains("anchor_search; last=not_found; budget=max_scrolls; scrolls=1;")
        }));
    }

    #[tokio::test]
    async fn progressing_anchor_search_renews_readiness_beyond_original_deadline() {
        let (driver, search, click) = deep_anchor_search_driver(3, false);
        let mut configured = settings();
        configured.navigation = 0.03;
        configured.scroll_delay = 0.07;
        configured.max_scrolls = 3;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let started = Instant::now();
        browser.open_post("Deep").await.unwrap();
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert_eq!(driver.count_script(&search), 3);
        assert_eq!(driver.count_script(&click), 1);
        assert_eq!(browser.proven_shortcode(), Some("Deep"));
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn progressing_anchor_search_respects_total_scroll_limit() {
        let (driver, search, click) = deep_anchor_search_driver(3, false);
        let mut configured = settings();
        configured.navigation = 0.03;
        configured.scroll_delay = 0.07;
        configured.max_scrolls = 2;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            browser.open_post("Deep").await.unwrap_err().kind,
            Kind::Navigation
        );
        browser.close().await.unwrap();
        assert_eq!(driver.count_script(&search), 2);
        assert_eq!(driver.count_script(&click), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert!(driver.messages().contains(&"Browser failure: anchor_search; last=not_found; budget=max_scrolls; scrolls=2; direction=down; reversed=true; start_y=0; start_height=5000; end_y=1000; end_height=5000.".to_owned()));
    }

    #[tokio::test]
    async fn anchor_loading_after_progress_does_not_renew_readiness() {
        let (driver, search, click) = deep_anchor_search_driver(3, true);
        let mut configured = settings();
        configured.navigation = 0.03;
        configured.scroll_delay = 0.07;
        configured.max_scrolls = 3;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(2), browser.open_post("Deep"))
            .await
            .expect("Loading must exhaust the renewed readiness budget");
        assert_eq!(result.unwrap_err().kind, Kind::Navigation);
        browser.close().await.unwrap();
        assert_eq!(driver.count_script(&search), 1);
        assert_eq!(driver.count_script(&click), 0);
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
        assert!(driver.messages().contains(&"Browser failure: anchor_search; last=loading; budget=deadline; scrolls=1; direction=down; reversed=true; start_y=0; start_height=5000; end_y=500; end_height=5000.".to_owned()));
    }

    fn deep_anchor_search_driver(
        target_step: usize,
        loading_after_progress: bool,
    ) -> (Driver, String, String) {
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let anchor = scripts::anchor(PROFILE, "Deep", false).unwrap();
        let click = scripts::anchor(PROFILE, "Deep", true).unwrap();
        let expected_click = click.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut steps = 0;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status(if clicked {
                    "/p/Deep/"
                } else {
                    "/fixture_profile/"
                })));
            }
            if script == grid_script {
                return Some(Reply::json(
                    json!({"kind":"grid","links":[],"observations":[],
                    "postObservationCount":0,"profilePostCount":null,"height":5000,
                    "scrollY":steps * 500,"viewport":800,"maxScroll":4200,"bottom":false}),
                ));
            }
            if script == anchor {
                return Some(Reply::text(if loading_after_progress && steps > 0 {
                    "loading"
                } else if steps >= target_step {
                    "found"
                } else {
                    "not_found"
                }));
            }
            if script == expected_search {
                steps += 1;
                return Some(Reply::text("scrolled"));
            }
            if script == expected_click {
                assert!(
                    steps >= target_step,
                    "Only the discovered target can be clicked"
                );
                clicked = true;
                return Some(Reply::text("clicked"));
            }
            None
        });
        (driver, search, click)
    }

    #[tokio::test]
    async fn final_anchor_probe_runs_after_the_last_admitted_search_scroll() {
        let search = scripts::search(PROFILE, "down").unwrap();
        let expected_search = search.clone();
        let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
        let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
        let expected_click = click.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut moved = false;
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status(if clicked {
                    "/p/Ab/"
                } else {
                    "/fixture_profile/"
                })));
            }
            if script == grid_script {
                return Some(Reply::json(grid(if moved { 700.0 } else { 0.0 })));
            }
            if script == anchor {
                return Some(Reply::text(if moved { "found" } else { "not_found" }));
            }
            if script == expected_search {
                moved = true;
                return Some(Reply::text("scrolled"));
            }
            if script == expected_click {
                clicked = true;
                return Some(Reply::text("clicked"));
            }
            None
        });
        let mut configured = settings();
        configured.max_scrolls = 1;
        configured.navigation = 0.03;
        configured.scroll_delay = 0.07;
        let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        browser.open_post("Ab").await.unwrap();
        assert_eq!(driver.count_script(&search), 1);
        assert_eq!(driver.count_script(&click), 1);
        browser.close().await.unwrap();
    }

    #[test]
    fn collaborator_resolver_diagnostics_are_closed_and_do_not_change_authority() {
        let refusal = json!({"kind":"missing"});
        let mut reply = refusal.clone();
        reply["diagnostics"] = json!({"stage":"participants_refused","popup":1});
        let (authority, facts) = collaborator_resolver_reply(&reply.to_string()).unwrap();
        assert_eq!(authority, refusal);
        assert_eq!(
            facts,
            Some(
                json!({"phase":"publication","resolver_stage":"participants_refused",
                "resolver_popup_code":1})
            )
        );
        assert_eq!(
            parse_association_tuple(&reply.to_string(), PROFILE, "Fixture")
                .err()
                .unwrap()
                .kind,
            Kind::Protocol
        );

        for invalid in [
            json!({"stage":"private_label","popup":1}),
            json!({"stage":"resolved","popup":1}),
            json!({"stage":"participants_refused","popup":3}),
            json!({"stage":"participants_refused","popup":"1"}),
            json!({"stage":"participants_refused","popup":1,"private":"ignored"}),
        ] {
            let mut reply = refusal.clone();
            reply["diagnostics"] = invalid;
            let (authority, facts) = collaborator_resolver_reply(&reply.to_string()).unwrap();
            assert_eq!(authority, refusal);
            assert!(facts.is_none());
        }

        reply["extra"] = json!(true);
        let (authority, facts) = collaborator_resolver_reply(&reply.to_string()).unwrap();
        assert!(facts.is_none());
        assert_eq!(
            parse_association_value(&authority, PROFILE, "Fixture")
                .err()
                .unwrap()
                .kind,
            Kind::Protocol
        );
    }

    #[tokio::test]
    async fn collaborator_summary_requires_one_acknowledged_exact_visit_and_fresh_publication() {
        const CODE: &str = "CollaboratorFixture";
        const POST_PATH: &str = "/p/CollaboratorFixture/";
        const PROFILE_PATH: &str = "/fixture_profile/";
        const PUBLISHED: &str = "2026-10-01T01:00:00.000Z";
        let captured = json!({"kind":"association","association":{"v":1,
            "profile":PROFILE,"shortcode":CODE,"original_author":"original_author",
            "published_at_utc":PUBLISHED}});
        let tuple = parse_association_tuple(&captured.to_string(), PROFILE, CODE)
            .unwrap()
            .unwrap();
        let verified_publication =
            scripts::publication_with_association(PROFILE, CODE, true, Some(&tuple)).unwrap();
        let resolve = scripts::resolve_collaborators(PROFILE, CODE, None).unwrap();
        let bounded_resolve = scripts::resolve_collaborators(PROFILE, CODE, Some(1)).unwrap();
        let bounded_prefix = bounded_resolve.strip_suffix("1));").unwrap();
        assert!(resolve.ends_with(
            "transportResolveCollaborators(\"CollaboratorFixture\",\"fixture_profile\",'managed',muselensBrowserOperationDeadlineUnixMs);"
        ));
        assert!(bounded_prefix.ends_with("Math.min(muselensBrowserOperationDeadlineUnixMs,"));
        assert!(scripts::resolve_collaborators(PROFILE, CODE, Some(0)).is_err());
        assert!(scripts::resolve_collaborators(PROFILE, CODE, Some(u64::MAX)).is_err());
        for (case, expected_error, resolves, verified_reads) in [
            ("success", None, 1, 1),
            ("managed_success", None, 1, 1),
            ("malformed_diagnostic_success", None, 1, 1),
            ("transient_wrong_owner", None, 1, 1),
            ("expired_wrong_owner", Some(Kind::Validation), 0, 0),
            ("expired_resolver_status", Some(Kind::Validation), 0, 0),
            ("expired_resolver_result", Some(Kind::Validation), 1, 0),
            ("wrong_owner_route_drift", Some(Kind::Validation), 0, 0),
            ("unacknowledged_wrong_owner", Some(Kind::Validation), 0, 0),
            ("wrong_instant", Some(Kind::Validation), 1, 1),
            ("repeated_summary", Some(Kind::Validation), 1, 1),
            ("missing", Some(Kind::Validation), 1, 0),
            ("managed_missing", Some(Kind::Validation), 1, 0),
            ("wrong_page", Some(Kind::Validation), 1, 0),
            ("wrong_tuple", Some(Kind::Validation), 1, 0),
            ("unknown_resolver", Some(Kind::PipeTimeout), 1, 0),
            ("unknown_link", Some(Kind::Validation), 0, 0),
            ("route_drift", Some(Kind::Validation), 0, 0),
            ("malformed_summary", Some(Kind::Protocol), 0, 0),
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, CODE, false).unwrap();
            let click = scripts::anchor(PROFILE, CODE, true).unwrap();
            let click_script = click.clone();
            let initial_publication =
                scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap();
            let strict_publication = scripts::publication(PROFILE, CODE).unwrap();
            let verified_script = verified_publication.clone();
            let resolve_script = resolve.clone();
            let driver_bounded_prefix = bounded_prefix.to_owned();
            let captured = captured.clone();
            let mut path = PROFILE_PATH;
            let mut publication_reads = 0;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut reply = Reply::json(status(path));
                    if case == "expired_resolver_status" && publication_reads == 2 {
                        reply.delay = Duration::from_millis(75);
                    }
                    Some(reply)
                } else if script == grid_script {
                    Some(Reply::json(grid(0.0)))
                } else if script == anchor {
                    Some(Reply::text("found"))
                } else if script == click_script {
                    path = POST_PATH;
                    Some(
                        if matches!(case, "unknown_link" | "unacknowledged_wrong_owner") {
                            Reply::timeout()
                        } else {
                            Reply::text("clicked")
                        },
                    )
                } else if script == initial_publication || script == strict_publication {
                    publication_reads += 1;
                    if case == "wrong_owner_route_drift" {
                        path = PROFILE_PATH;
                    }
                    if matches!(
                        case,
                        "wrong_owner_route_drift" | "unacknowledged_wrong_owner"
                    ) || (matches!(
                        case,
                        "transient_wrong_owner"
                            | "expired_wrong_owner"
                            | "expired_resolver_status"
                            | "expired_resolver_result"
                    ) && publication_reads == 1)
                    {
                        return Some(Reply::json(json!({"kind":"wrong_owner"})));
                    }
                    if case == "route_drift" {
                        path = PROFILE_PATH;
                    }
                    Some(Reply::json(if case == "malformed_summary" {
                        json!({"kind":"collaborator_summary","unexpected":true})
                    } else {
                        json!({"kind":"collaborator_summary"})
                    }))
                } else if script == resolve_script || script.starts_with(&driver_bounded_prefix) {
                    assert_eq!(path, POST_PATH);
                    let uses_readiness_cutoff =
                        matches!(case, "transient_wrong_owner" | "expired_resolver_result");
                    assert_eq!(
                        script.starts_with(&driver_bounded_prefix),
                        uses_readiness_cutoff
                    );
                    if uses_readiness_cutoff {
                        let cutoff: u64 = script
                            .strip_prefix(&driver_bounded_prefix)
                            .and_then(|suffix| suffix.strip_suffix("));"))
                            .unwrap()
                            .parse()
                            .unwrap();
                        assert!((1_000_000_000_000..=9_007_199_254_740_991).contains(&cutoff));
                    }
                    Some(match case {
                        "missing" => Reply::json(json!({"kind":"missing"})),
                        "managed_missing" => Reply::json(json!({"kind":"missing",
                            "diagnostics":{"stage":"participants_refused","popup":1}})),
                        "wrong_page" => Reply::json(json!({"kind":"wrong_page"})),
                        "managed_success" | "malformed_diagnostic_success" => {
                            let mut reply = captured.clone();
                            reply["diagnostics"] = if case == "managed_success" {
                                json!({"stage":"resolved","popup":1})
                            } else {
                                json!({"stage":"resolved","popup":"invalid","private":"ignored"})
                            };
                            Reply::json(reply)
                        }
                        "wrong_tuple" => {
                            let mut wrong = captured.clone();
                            wrong["association"]["shortcode"] = json!("ForeignPost");
                            Reply::json(wrong)
                        }
                        "unknown_resolver" => Reply::timeout(),
                        "expired_resolver_result" => {
                            let mut reply = Reply::json(captured.clone());
                            reply.delay = Duration::from_millis(110);
                            reply
                        }
                        _ => Reply::json(captured.clone()),
                    })
                } else if script == verified_script {
                    Some(Reply::json(if case == "repeated_summary" {
                        json!({"kind":"collaborator_summary"})
                    } else {
                        json!({"kind":"publication","owners":[PROFILE],"candidates":[{
                            "source":"permalink_time","timestamp":if case == "wrong_instant" {
                                "2026-10-02T01:00:00.000Z"
                            } else { PUBLISHED }
                        }]})
                    }))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            browser.open_post(CODE).await.unwrap();
            if case == "expired_wrong_owner" {
                browser.settings.media = 0.02;
                browser.settings.poll = 0.08;
            } else if case == "expired_resolver_status" {
                browser.settings.media = 0.05;
            } else if case == "expired_resolver_result" {
                browser.settings.media = 0.08;
                browser.settings.automation = 0.3;
            }
            let result = browser.publication(CODE).await;
            if let Some(kind) = expected_error {
                assert_eq!(result.unwrap_err().kind, kind, "{case}");
                assert!(browser.post_association(CODE).is_none(), "{case}");
            } else {
                assert_eq!(result.unwrap(), "2026-10-01T01:00:00.000000Z");
                assert_eq!(
                    browser.post_association(CODE).unwrap().published_at_utc,
                    PUBLISHED
                );
            }
            if case == "unknown_resolver" {
                assert_eq!(
                    browser.publication(CODE).await.unwrap_err().kind,
                    Kind::Validation
                );
            }
            let plain_reads = driver.count_script(&scripts::publication(PROFILE, CODE).unwrap())
                + driver.count_script(
                    &scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap(),
                );
            match case {
                "transient_wrong_owner" | "expired_resolver_status" | "expired_resolver_result" => {
                    assert_eq!(plain_reads, 2, "{case}");
                }
                "wrong_owner_route_drift"
                | "unacknowledged_wrong_owner"
                | "expired_wrong_owner" => {
                    assert_eq!(plain_reads, 1, "{case}");
                }
                _ => {}
            }
            let resolver_reads = driver
                .requests
                .lock()
                .unwrap()
                .iter()
                .filter(|request| {
                    request["args"]["script"].as_str().is_some_and(|script| {
                        script == resolve || script.starts_with(bounded_prefix)
                    })
                })
                .count();
            assert_eq!(resolver_reads, resolves, "{case}");
            assert_eq!(
                driver.count_script(&verified_publication),
                verified_reads,
                "{case}"
            );
            assert_eq!(driver.count_script(&click), 1, "{case}");
            assert_eq!(
                driver.count_script(&scripts::association(PROFILE, CODE).unwrap()),
                0,
                "{case}"
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn publication_reentry_requires_acknowledged_exact_profile_return_and_stops_after_one() {
        const CODE: &str = "PublicationFixture";
        const POST_PATH: &str = "/p/PublicationFixture/";
        const PROFILE_PATH: &str = "/fixture_profile/";
        const FOREIGN_PATH: &str = "/foreign_profile/";
        for (case, expected_kind, expected_clicks, expected_publication_reads) in [
            ("status_return", None, 2, 1),
            ("script_return", None, 2, 2),
            ("repeat_return", Some(Kind::Publication), 2, 0),
            ("foreign_route", Some(Kind::Validation), 1, 0),
            ("foreign_after_reply", Some(Kind::Validation), 1, 1),
            ("malformed_wrong_page", Some(Kind::Protocol), 1, 1),
            ("route_drift", Some(Kind::Validation), 1, 0),
            ("foreign_owner", Some(Kind::Validation), 1, 1),
            ("legacy_owner", Some(Kind::Validation), 1, 1),
            ("unknown_click", Some(Kind::Validation), 1, 0),
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, CODE, false).unwrap();
            let click = scripts::anchor(PROFILE, CODE, true).unwrap();
            let click_script = click.clone();
            let publication = scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap();
            let publication_script = publication.clone();
            let association = scripts::association(PROFILE, CODE).unwrap();
            let mut path = PROFILE_PATH;
            let mut clicks = 0;
            let mut post_reads = 0;
            let mut malformed_reply_sent = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    assert!(
                        !malformed_reply_sent,
                        "A malformed reply must refuse before a fresh status read"
                    );
                    if path == POST_PATH {
                        post_reads += 1;
                        if post_reads == 3 {
                            match (case, clicks) {
                                ("status_return" | "route_drift" | "unknown_click", 1)
                                | ("repeat_return", _) => path = PROFILE_PATH,
                                ("foreign_route", 1) => path = FOREIGN_PATH,
                                _ => {}
                            }
                            if case == "route_drift" {
                                path = FOREIGN_PATH;
                                return Some(Reply::json(status(PROFILE_PATH)));
                            }
                        }
                    }
                    Some(Reply::json(status(path)))
                } else if script == grid_script {
                    assert_eq!(path, PROFILE_PATH);
                    Some(Reply::json(grid(0.0)))
                } else if script == anchor {
                    assert_eq!(path, PROFILE_PATH);
                    Some(Reply::text("found"))
                } else if script == click_script {
                    assert_eq!(path, PROFILE_PATH);
                    clicks += 1;
                    post_reads = 0;
                    path = POST_PATH;
                    Some(if case == "unknown_click" {
                        Reply::timeout()
                    } else {
                        Reply::text("clicked")
                    })
                } else if script == publication_script {
                    assert_eq!(path, POST_PATH);
                    Some(Reply::json(match (case, clicks) {
                        ("script_return", 1) => {
                            path = PROFILE_PATH;
                            json!({"kind":"wrong_page"})
                        }
                        ("foreign_after_reply", 1) => {
                            path = FOREIGN_PATH;
                            json!({"kind":"wrong_page"})
                        }
                        ("malformed_wrong_page", 1) => {
                            path = PROFILE_PATH;
                            malformed_reply_sent = true;
                            json!({"kind":"wrong_page","unexpected":true})
                        }
                        ("foreign_owner", _) => json!({"kind":"wrong_owner"}),
                        ("legacy_owner", _) => {
                            json!({"kind":"publication","owners":["foreign_profile"],
                            "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})
                        }
                        _ => json!({"kind":"publication","owners":[PROFILE],
                            "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]}),
                    }))
                } else if script == association {
                    assert_eq!(path, POST_PATH);
                    Some(Reply::json(json!({"kind":"missing"})))
                } else {
                    None
                }
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            browser.open_post(CODE).await.unwrap();
            let publication_result = browser.publication(CODE).await;
            if let Some(kind) = expected_kind {
                let error = publication_result.unwrap_err();
                assert_eq!(error.kind, kind, "{case}");
                assert_eq!(
                    workflow::recoverable(&error),
                    (kind == Kind::Publication)
                        .then_some(("publication", "publication_unavailable")),
                    "{case}"
                );
            } else {
                assert_eq!(
                    publication_result.unwrap(),
                    "2026-10-01T01:00:00.000000Z",
                    "{case}"
                );
            }
            assert_eq!(driver.count_script(&click), expected_clicks, "{case}");
            let publication_reads = driver.count_script(&publication);
            if case == "foreign_owner" {
                assert!(publication_reads > expected_publication_reads, "{case}");
            } else {
                assert_eq!(publication_reads, expected_publication_reads, "{case}");
            }
            assert_eq!(driver.count_op("navigate"), 0, "{case}");
            assert_eq!(driver.count_op("reload"), 0, "{case}");
            assert_eq!(driver.count_op("replace"), 0, "{case}");
            assert_eq!(
                driver.count_script(&scripts::history(PROFILE, CODE).unwrap()),
                0,
                "{case}"
            );
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn coauthor_dispatch_requires_exact_managed_profile_post_and_generation() {
        let code = "SharedFixture";
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, code, false).unwrap();
        let click = scripts::anchor(PROFILE, code, true).unwrap();
        let strict_media = scripts::media(PROFILE, code).unwrap();
        let owned_media = scripts::media_with_coauthors(PROFILE, code, true).unwrap();
        let owned_preparation = scripts::prepare_media_with_coauthors(PROFILE, code, true).unwrap();
        let strict_publication = scripts::publication(PROFILE, code).unwrap();
        let owned_publication = scripts::publication_with_coauthors(PROFILE, code, true).unwrap();
        let capture_association = scripts::association(PROFILE, code).unwrap();
        let video = json!({"kind":"video","signature":json!({"v":2,"kind":"video","strong":["/fixture-video"],"fallback":[]}).to_string(),
            "owners":[PROFILE],"next":false,"nextCount":0});
        let signature = video["signature"].as_str().unwrap().to_owned();
        let strict_next = scripts::next(PROFILE, code, &signature).unwrap();
        let owned_next = scripts::next_with_coauthors(PROFILE, code, &signature, true).unwrap();
        let expected_media = owned_media.clone();
        let expected_preparation = owned_preparation.clone();
        let expected_publication = owned_publication.clone();
        let expected_next = owned_next.clone();
        let mut on_post = false;
        let mut prepared = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                Some(Reply::json(status(if on_post {
                    "/p/SharedFixture/"
                } else {
                    "/fixture_profile/"
                })))
            } else if script == grid_script {
                let mut observed = grid(0.0);
                observed["links"] = json!(["https://www.instagram.com/p/SharedFixture/"]);
                observed["observations"] = json!([{"url":"https://www.instagram.com/p/SharedFixture/",
                    "owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned"}]);
                observed["postObservationCount"] = json!(1);
                Some(Reply::json(observed))
            } else if script == anchor {
                Some(Reply::text("found"))
            } else if script == click {
                on_post = true;
                Some(Reply::text("clicked"))
            } else if script == expected_preparation {
                prepared = true;
                Some(Reply::text("prepared"))
            } else if script == expected_media {
                Some(Reply::json(if prepared {
                    video.clone()
                } else {
                    json!({"kind":"loading","reason":"native_media_unavailable"})
                }))
            } else if script == strict_media {
                Some(Reply::json(video.clone()))
            } else if script == expected_publication || script == strict_publication {
                Some(Reply::json(json!({"kind":"publication","owners":[PROFILE],
                    "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]})))
            } else if script == capture_association {
                Some(Reply::json(json!({"kind":"missing"})))
            } else if script == expected_next || script == strict_next {
                Some(Reply::text("missing"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.open_post(code).await.unwrap();
        assert_eq!(browser.proven_shortcode(), Some(code));
        assert_ne!(browser.proven_shortcode(), Some("ForeignPost"));
        browser.generation += 1;
        assert_eq!(browser.proven_shortcode(), None);
        browser.generation -= 1;
        browser.settings.profile = "foreign_profile".to_owned();
        assert_eq!(browser.proven_shortcode(), None);
        browser.settings.profile = PROFILE.to_owned();
        browser.publication(code).await.unwrap();
        assert_eq!(browser.media(code, None).await.unwrap().kind, "video");
        assert_eq!(browser.next(code, &signature).await.unwrap(), "missing");
        assert_eq!(driver.count_script(&owned_publication), 1);
        assert_eq!(driver.count_script(&owned_preparation), 1);
        assert_eq!(driver.count_script(&owned_media), 3);
        assert_eq!(driver.count_script(&owned_next), 1);
        browser.replace().await.unwrap();
        assert_eq!(browser.proven_shortcode(), None);
        // An ordinary sole-owner read still works without managed provenance;
        // it simply does not carry the separate coauthor opt-in capability.
        browser.publication(code).await.unwrap();
        assert_eq!(browser.media(code, None).await.unwrap().kind, "video");
        assert_eq!(browser.next(code, &signature).await.unwrap(), "missing");
        assert_eq!(
            driver.count_script(&scripts::publication(PROFILE, code).unwrap()),
            1
        );
        assert_eq!(
            driver.count_script(&scripts::media(PROFILE, code).unwrap()),
            2
        );
        assert_eq!(
            driver.count_script(&scripts::next(PROFILE, code, &signature).unwrap()),
            1
        );
        browser.close().await.unwrap();
        assert_eq!(browser.proven_shortcode(), None);
        assert!(browser.provenance.is_none());
        assert_eq!(
            driver.count_script(&scripts::anchor(PROFILE, code, true).unwrap()),
            1
        );
    }

    #[test]
    fn captured_association_requires_exact_bounded_fields_and_independent_instant() {
        let published = "2026-10-01T10:00:00.000000+09:00";
        let captured = json!({"kind":"association","association":{"v":1,
            "profile":PROFILE,"shortcode":"SharedFixture","original_author":"original_author",
            "published_at_utc":"2026-10-01T01:00:00.000Z"}});
        assert!(
            parse_post_association(&captured.to_string(), PROFILE, "SharedFixture", published)
                .unwrap()
                .is_some()
        );
        assert!(
            parse_post_association(r#"{"kind":"missing"}"#, PROFILE, "SharedFixture", published)
                .unwrap()
                .is_none()
        );
        for (key, value, expected) in [
            ("v", json!(2), Kind::Protocol),
            ("profile", json!("foreign_profile"), Kind::Validation),
            ("shortcode", json!("DifferentPost"), Kind::Validation),
            ("original_author", json!(PROFILE), Kind::Protocol),
            ("original_author", json!("Not Canonical"), Kind::Protocol),
            (
                "published_at_utc",
                json!("2026-10-01T01:00:01.000Z"),
                Kind::Validation,
            ),
            (
                "published_at_utc",
                json!("2026-10-01T01:00:00Z"),
                Kind::Protocol,
            ),
            (
                "published_at_utc",
                json!("2026-10-01T01:00:00.000+00:00"),
                Kind::Protocol,
            ),
            ("extra", json!(true), Kind::Protocol),
        ] {
            let mut invalid = captured.clone();
            invalid["association"][key] = value;
            let error =
                parse_post_association(&invalid.to_string(), PROFILE, "SharedFixture", published)
                    .err()
                    .unwrap();
            assert_eq!(error.kind, expected);
            assert!(!error.diagnostic().contains("SharedFixture"));
            assert!(!error.diagnostic().contains("original_author"));
        }
        for invalid in [
            r#"{"kind":"missing","association":null}"#.to_owned(),
            r#"{"kind":"association","association":{"v":1,"v":1}}"#.to_owned(),
            captured.to_string().replace("\"v\":1", "\"v\":1.0"),
            "x".repeat(1025),
        ] {
            assert_eq!(
                parse_post_association(&invalid, PROFILE, "SharedFixture", published)
                    .err()
                    .unwrap()
                    .kind,
                Kind::Protocol
            );
        }
        assert_eq!(
            parse_post_association(
                r#"{"kind":"wrong_page"}"#,
                PROFILE,
                "SharedFixture",
                published
            )
            .err()
            .unwrap()
            .kind,
            Kind::Validation
        );
    }

    #[tokio::test]
    async fn captured_association_is_bound_to_one_click_and_only_canonical_restart_preserves_it() {
        const CODE: &str = "SharedFixture";
        let captured = json!({"kind":"association","association":{"v":1,
            "profile":PROFILE,"shortcode":CODE,"original_author":"original_author",
            "published_at_utc":"2026-10-01T01:00:00.000Z"}});
        let association =
            parse_post_association(&captured.to_string(), PROFILE, CODE, "2026-10-01T01:00:00Z")
                .unwrap()
                .unwrap();
        let publication = scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap();
        let corroborated_publication =
            scripts::publication_with_association(PROFILE, CODE, true, Some(&association)).unwrap();
        let media =
            scripts::media_with_association(PROFILE, CODE, true, Some(&association)).unwrap();
        let preparation =
            scripts::prepare_media_with_association(PROFILE, CODE, true, Some(&association))
                .unwrap();
        let signature =
            json!({"v":2,"kind":"video","strong":["/fixture-video"],"fallback":[]}).to_string();
        let next =
            scripts::next_with_association(PROFILE, CODE, &signature, true, Some(&association))
                .unwrap();
        let capture_script = scripts::association(PROFILE, CODE).unwrap();
        for invalidation in [
            "reload",
            "navigate",
            "replace",
            "close",
            "new_visit",
            "unknown_reload",
            "route_change",
        ] {
            let expected_publication = publication.clone();
            let expected_corroboration = corroborated_publication.clone();
            let expected_media = media.clone();
            let expected_preparation = preparation.clone();
            let expected_next = next.clone();
            let expected_capture = capture_script.clone();
            let capture = captured.clone();
            let video_signature = signature.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let anchor = scripts::anchor(PROFILE, CODE, false).unwrap();
            let click = scripts::anchor(PROFILE, CODE, true).unwrap();
            let history = scripts::history(PROFILE, CODE).unwrap();
            let mut on_post = false;
            let mut reloaded = false;
            let mut prepared = false;
            let mut reloads = 0;
            let changed_route = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let native_changed_route = changed_route.clone();
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if request["op"] == "reload" {
                    reloads += 1;
                    assert_eq!(
                        request["args"]["url"],
                        format!("https://www.instagram.com/p/{CODE}/")
                    );
                    reloaded = true;
                    return Some(if invalidation == "unknown_reload" && reloads == 2 {
                        Reply::timeout()
                    } else {
                        Reply::text("reload_scheduled")
                    });
                }
                if request["op"] == "navigate" {
                    on_post = false;
                    return Some(Reply::text("started"));
                }
                if script == scripts::STATUS {
                    Some(Reply::json(status(
                        if native_changed_route.load(std::sync::atomic::Ordering::SeqCst) {
                            "/p/AnotherPost/"
                        } else if on_post {
                            "/p/SharedFixture/"
                        } else {
                            "/fixture_profile/"
                        },
                    )))
                } else if script == grid_script {
                    let mut observed = grid(0.0);
                    observed["links"] = json!([format!("https://www.instagram.com/p/{CODE}/")]);
                    observed["observations"] = json!([{"url":format!("https://www.instagram.com/p/{CODE}/"),"owner":PROFILE,"ownership":"exact_profile_grid","pin_state":"unpinned"}]);
                    observed["postObservationCount"] = json!(1);
                    Some(Reply::json(observed))
                } else if script == anchor {
                    Some(Reply::text("found"))
                } else if script == click {
                    on_post = true;
                    Some(Reply::text("clicked"))
                } else if script == history {
                    on_post = false;
                    Some(Reply::text("back_started"))
                } else if script == expected_publication || script == expected_corroboration {
                    Some(Reply::json(
                        json!({"kind":"publication","owners":[PROFILE],"candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]}),
                    ))
                } else if script == expected_capture {
                    assert!(
                        !reloaded,
                        "Only the fresh profile-click view can establish association"
                    );
                    Some(Reply::json(capture.clone()))
                } else if script == expected_media {
                    assert!(reloaded);
                    Some(Reply::json(if prepared {
                        json!({"kind":"video","signature":video_signature,"owners":[PROFILE],"next":false,"nextCount":0})
                    } else {
                        json!({"kind":"loading","reason":"native_media_unavailable"})
                    }))
                } else if script == expected_preparation {
                    prepared = true;
                    Some(Reply::text("prepared"))
                } else if script == expected_next {
                    Some(Reply::text("missing"))
                } else {
                    None
                }
            });
            let mut configured = settings();
            // Preparing the media takes several exchanges on a busy test machine.
            configured.media = 0.5;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            browser.open_post(CODE).await.unwrap();
            assert!(
                browser.post_association(CODE).is_none(),
                "Bare entry provenance is not a foreign-owner capability"
            );
            browser.publication(CODE).await.unwrap();
            assert!(browser.post_association(CODE).is_some());
            assert!(browser.post_association("OtherPost").is_none());
            browser.generation += 1;
            assert!(browser.post_association(CODE).is_none());
            browser.generation -= 1;
            browser.settings.profile = "other_profile".to_owned();
            assert!(browser.post_association(CODE).is_none());
            browser.settings.profile = PROFILE.to_owned();
            browser.restart_post_from_first(CODE).await.unwrap();
            assert!(browser.post_association(CODE).is_some());
            browser.publication(CODE).await.unwrap();
            assert_eq!(browser.media(CODE, None).await.unwrap().kind, "video");
            assert_eq!(browser.next(CODE, &signature).await.unwrap(), "missing");
            assert_eq!(driver.count_script(&capture_script), 1);
            assert_eq!(driver.count_script(&corroborated_publication), 1);
            assert_eq!(
                driver.count_script(&media),
                3,
                "Preparation acknowledgement requires two fresh reads"
            );
            assert_eq!(driver.count_script(&preparation), 1);
            assert_eq!(driver.count_script(&next), 1);
            match invalidation {
                "reload" => browser
                    .reload(&format!("https://www.instagram.com/p/{CODE}/"))
                    .await
                    .unwrap(),
                "navigate" => browser.navigate(PROFILE_URL).await.unwrap(),
                "replace" => browser.replace().await.unwrap(),
                "close" => browser.close().await.unwrap(),
                "new_visit" => browser.open_post(CODE).await.unwrap(),
                "unknown_reload" => assert_eq!(
                    browser
                        .restart_post_from_first(CODE)
                        .await
                        .unwrap_err()
                        .kind,
                    Kind::PipeTimeout
                ),
                "route_change" => {
                    changed_route.store(true, std::sync::atomic::Ordering::SeqCst);
                    browser.status().await.unwrap();
                }
                _ => unreachable!(),
            }
            assert!(
                browser.post_association(CODE).is_none(),
                "An association cannot survive an ordinary visit/invalidation or unknown reload"
            );
            if invalidation == "new_visit" {
                assert_eq!(browser.proven_shortcode(), Some(CODE));
            }
            assert_eq!(driver.count_script(&capture_script), 1);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn initial_post_restart_requires_admitted_post_provenance() {
        let driver = Driver::new(|_| None);
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        let error = browser.restart_post_from_first("Ab").await.unwrap_err();
        assert_eq!(error.kind, Kind::Validation);
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation post_navigation failed.")
        );
        assert_eq!(driver.count_op("reload"), 0);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn ambiguous_click_and_reset_acknowledgements_use_read_only_reconciliation() {
        let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
        let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
        let expected_click = click.clone();
        let reset = scripts::reset(PROFILE).unwrap();
        let expected_reset = reset.clone();
        let grid_script = scripts::grid(PROFILE).unwrap();
        let mut clicked = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == scripts::STATUS {
                return Some(Reply::json(status(if clicked {
                    "/p/Ab/"
                } else {
                    "/fixture_profile/"
                })));
            }
            if script == grid_script {
                return Some(Reply::json(grid(0.0)));
            }
            if script == anchor {
                return Some(Reply::text("found"));
            }
            if script == expected_click {
                clicked = true;
                return Some(Reply::timeout());
            }
            if script == expected_reset {
                return Some(Reply::timeout());
            }
            None
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.reset().await.unwrap();
        browser.open_post("Ab").await.unwrap();
        assert_eq!(driver.count_script(&click), 1);
        assert_eq!(driver.count_script(&reset), 1);
        browser.close().await.unwrap();
    }

    #[tokio::test]
    async fn ambiguous_click_preserves_fatal_readiness_failures() {
        for (state, expected) in [
            ("login", Kind::Login),
            ("challenge", Kind::Restriction),
            ("rate_limited", Kind::RateLimited),
            ("invalid", Kind::Protocol),
        ] {
            let anchor = scripts::anchor(PROFILE, "Ab", false).unwrap();
            let click = scripts::anchor(PROFILE, "Ab", true).unwrap();
            let expected_click = click.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let mut clicked = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if script == scripts::STATUS {
                    let mut observed = status(if clicked {
                        "/p/Ab/"
                    } else {
                        "/fixture_profile/"
                    });
                    if clicked {
                        observed["state"] = json!(state);
                    }
                    return Some(Reply::json(observed));
                }
                if script == grid_script {
                    return Some(Reply::json(grid(0.0)));
                }
                if script == anchor {
                    return Some(Reply::text("found"));
                }
                if script == expected_click {
                    clicked = true;
                    return Some(Reply::timeout());
                }
                None
            });
            let mut browser =
                Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
                    .await
                    .unwrap();
            assert_eq!(browser.open_post("Ab").await.err().unwrap().kind, expected);
            assert_eq!(driver.count_script(&click), 1);
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn restored_modal_grid_recovery_loads_only_the_exact_profile_once() {
        for (hidden_main, ambiguous_history) in [(false, false), (true, false), (true, true)] {
            let history = scripts::history(PROFILE, "Previous").unwrap();
            let expected_history = history.clone();
            let anchor = scripts::anchor(PROFILE, "Next", false).unwrap();
            let click = scripts::anchor(PROFILE, "Next", true).unwrap();
            let expected_click = click.clone();
            let grid_script = scripts::grid(PROFILE).unwrap();
            let search = scripts::search(PROFILE, "down").unwrap();
            let expected_search = search.clone();
            let mut path = "/p/Previous/";
            let mut fresh_profile = false;
            let mut moved = false;
            let driver = Driver::new(move |request| {
                let script = request["args"]["script"].as_str().unwrap_or("");
                if request["op"] == "navigate" {
                    assert_eq!(request["args"]["url"], PROFILE_URL);
                    fresh_profile = true;
                    path = "/fixture_profile/";
                    return Some(Reply::text("started"));
                }
                if script == scripts::STATUS {
                    let mut value = status(path);
                    if hidden_main && !fresh_profile {
                        value["hasMain"] = json!(false);
                    }
                    return Some(Reply::json(value));
                }
                if script == expected_history {
                    path = "/fixture_profile/";
                    return Some(if ambiguous_history {
                        Reply::timeout()
                    } else {
                        Reply::text("back_started")
                    });
                }
                if script == grid_script {
                    return Some(Reply::json(if fresh_profile {
                        grid(if moved { 700.0 } else { 0.0 })
                    } else {
                        json!({"kind":"loading","reason":"missing_profile_owner"})
                    }));
                }
                if script == anchor {
                    assert!(fresh_profile, "A stale modal cannot admit a grid click");
                    return Some(Reply::text(if moved { "found" } else { "below" }));
                }
                if script == expected_search {
                    moved = true;
                    return Some(Reply::text("scrolled"));
                }
                if script == expected_click {
                    path = "/p/Next/";
                    return Some(Reply::text("clicked"));
                }
                None
            });
            let mut configured = settings();
            configured.navigation_retries = 1;
            configured.max_scrolls = 1;
            configured.scroll_delay = 0.07;
            let mut browser =
                Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
                    .await
                    .unwrap();
            browser.provenance = Some(PostProvenance {
                shortcode: "Previous".to_owned(),
                profile: PROFILE.to_owned(),
                generation: browser.generation,
                entry: PostEntry::ProfileLink,
                profile_click_acknowledged: true,
                association_capture_pending: false,
                association: None,
            });
            let result = browser.open_post("Next").await;
            assert_eq!(driver.count_script(&history), 1);
            if ambiguous_history {
                assert_eq!(result.unwrap_err().kind, Kind::PipeTimeout);
                assert_eq!(driver.count_op("navigate"), 0);
                assert_eq!(driver.count_script(&search), 0);
                assert_eq!(driver.count_script(&click), 0);
            } else {
                result.unwrap();
                assert_eq!(driver.count_op("navigate"), 1);
                assert_eq!(driver.count_script(&search), 1);
                assert_eq!(driver.count_script(&click), 1);
            }
            browser.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn grid_recovery_is_bounded_and_preserves_cancellation_and_owner_failures() {
        for (kind, expected_navigations) in [
            (Kind::Grid, 1),
            (Kind::Validation, 0),
            (Kind::Login, 0),
            (Kind::Stopped, 0),
        ] {
            let grid_script = scripts::grid(PROFILE).unwrap();
            let cancellation = Cancellation::default();
            let driver = Driver::new(move |request| {
                if request["args"]["script"] == scripts::STATUS {
                    let mut observed = status("/fixture_profile/");
                    if kind == Kind::Login {
                        observed["state"] = json!("login");
                    }
                    return Some(Reply::json(observed));
                }
                if request["args"]["script"] == grid_script {
                    return Some(Reply::json(if kind == Kind::Validation {
                        json!({"kind":"wrong_page"})
                    } else {
                        json!({"kind":"loading","reason":"missing_visible_main"})
                    }));
                }
                None
            });
            let mut configured = settings();
            configured.navigation_retries = 1;
            let mut browser = Browser::begin(driver.pipe.clone(), configured, cancellation.clone())
                .await
                .unwrap();
            if kind == Kind::Stopped {
                cancellation.cancel();
            }
            assert_eq!(
                browser
                    .reacquire_profile_grid(None)
                    .await
                    .err()
                    .unwrap()
                    .kind,
                kind
            );
            assert_eq!(driver.count_op("navigate"), expected_navigations);
            browser.close().await.unwrap();
        }
        assert_eq!(
            grid_loading_reason(&json!({"reason":"private user-controlled data"})),
            "unclassified_readiness"
        );
    }
}
