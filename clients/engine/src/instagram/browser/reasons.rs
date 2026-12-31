//! What the scripts say of a page that is not as expected, in the few words that may be logged.
use super::*;

pub(super) const RESOLVER_REFUSAL_STAGES: &[&str] = &[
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
pub(super) fn grid_loading_reason(value: &Value) -> &'static str {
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
pub(super) fn grid_dispatch_reason(value: &str) -> &'static str {
    match value {
        "loading" => "loading",
        "wrong_page" => "wrong_page",
        _ => "unclassified_reply",
    }
}
pub(super) fn grid_diagnostic_number(value: f64) -> String {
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
pub(super) const MAX_GRID_MEMBERSHIP_CANDIDATES: usize = 32;
pub(super) fn membership_diagnostics(value: &Value) -> BTreeMap<&'static str, u64> {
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
pub(super) fn membership_candidate(value: &Value) -> Option<(String, Value)> {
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
pub(super) fn media_loading_reason(value: &Value) -> &'static str {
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
pub(super) const MEDIA_FAILURE_REASONS: &[&str] = &[
    "unclassified",
    "challenge",
    "login_required",
    "restricted",
    "unclear_notice",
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
/// Why a post does not tell when it was published, and what exactly is missing of its owner.
pub(super) fn publication_loading(value: &Value) -> (Option<&'static str>, Option<&'static str>) {
    const REASONS: &[&str] = &[
        "missing_post_owner",
        "association_invalid",
        "owner_conflict",
        "missing_publication_timestamp",
        "publication_inspection_limit",
        "publication_dom_inspection_error",
    ];
    const DETAILS: &[&str] = &[
        "header_owner_missing",
        "association_missing",
        "association_not_ready",
        "author_pair_header",
        "author_pair_place",
        "author_pair_more_names",
        "author_pair_picture_links",
        "author_pair_other_links",
        "author_pair_names",
        "author_pair_row",
        "author_pair_pictures",
        "author_pair_publication",
        "author_pair_changed",
    ];
    let known = |name: &str, words: &[&'static str]| {
        let word = value[name].as_str()?;
        words.iter().copied().find(|known| *known == word)
    };
    let reason = known("reason", REASONS);
    let detail = known("detail", DETAILS).or_else(|| known("detail", MEDIA_FAILURE_REASONS));
    (reason, detail)
}
/// What the header of a shared post looks like when its two names prove nothing. Words that are not
/// known are left out.
pub(super) fn author_pair_shape(value: &Value) -> impl Iterator<Item = &'static str> {
    let said = value["shape"].as_array().map_or(&[][..], Vec::as_slice);
    AUTHOR_PAIR_SHAPES
        .iter()
        .copied()
        .filter(|known| said.iter().any(|word| word == known))
}
pub(super) const AUTHOR_PAIR_SHAPES: &[&str] = &[
    "pair_links_fewer",
    "pair_links_two",
    "pair_links_three",
    "pair_links_more",
    "pair_has_audio",
    "pair_has_place",
    "pair_has_post",
    "pair_has_tag",
    "pair_has_outside",
    "pair_has_other",
    "pair_name_twice",
    "pair_without_profile",
    "pair_row_none",
    "pair_row_two_parts",
    "pair_row_three_parts",
    "pair_row_more_parts",
    "pair_row_other_tags",
    "pair_row_loose_text",
    "pair_row_word",
    "pair_row_other_word",
    "pair_row_no_word",
    "pair_row_more_links",
    "pair_row_pictures",
    "pair_row_button",
    "pair_row_more_text",
    "pair_row_low",
    "pair_row_tall",
    "pair_row_wide",
    "pair_row_indented",
    "pair_row_wider_than_names",
    "pair_row_names_apart",
    "pair_row_names_uneven",
];
/// What the row with the author looks like when it proves nobody.
pub(super) const AUTHOR_ROW_SHAPES: &[&str] = &[
    "author_row_not_read",
    "author_row_two_names",
    "author_row_name_and_count",
    "author_row_sponsored",
    "author_row_several_names",
    "author_row_tall",
    "author_row_pictures",
    "author_row_place",
    "author_row_other_form",
    "permalink_of_profile",
    "permalink_of_another",
];
/// Independent entry uses these refusals to admit either preparation or a
/// profile fallback, so malformed optional diagnostics cannot be ignored here.
pub(super) fn validate_independent_refusal(value: &Value) -> Result<()> {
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
                "stage"
                    | "reason"
                    | "scope"
                    | "mediaCount"
                    | "scrollY"
                    | "viewportHeight"
                    | "shape"
            )
        })
        || diagnostic.get("shape").is_some_and(|v| {
            v.as_array().is_none_or(|words| {
                words.len() > 2
                    || words.iter().any(|word| {
                        !word
                            .as_str()
                            .is_some_and(|word| AUTHOR_ROW_SHAPES.contains(&word))
                    })
            })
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
pub(super) fn independent_owner_unavailable(value: &Value) -> bool {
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
/// Nothing on the page names the author, as on one that is still being filled. A post of several
/// authors, or one that contradicts itself, names them and does not change by waiting.
pub(super) fn author_not_shown_yet(value: &Value) -> bool {
    matches!(
        value["diagnostic"]["reason"].as_str(),
        Some("scope_owner_missing" | "scope_owner_header" | "split_timed_owner_missing")
    )
}
pub(super) fn independent_owner_rejection(value: &Value) -> Option<Error> {
    if value["kind"] != "loading" || value["reason"] != "native_media_unavailable" {
        return None;
    }
    let kind = match value["diagnostic"]["reason"].as_str() {
        Some("login_required") => Kind::Login,
        Some("challenge" | "restricted") => Kind::Restriction,
        Some("unclear_notice") => return Some(Error::unclear_notice()),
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
        ) => Kind::Validation,
        _ => return None,
    };
    Some(Error::new(kind))
}
pub(super) fn media_failure_diagnostic(value: &Value) -> Option<String> {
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
pub(super) fn anchor_refusal_reason(value: &str) -> &'static str {
    match value {
        "wrong_page" => "wrong_page",
        "ambiguous" => "ambiguous",
        "not_visible" => "not_visible",
        _ => "unclassified",
    }
}
