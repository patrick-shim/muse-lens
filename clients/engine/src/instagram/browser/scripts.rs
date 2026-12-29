//! Trusted code-native browser scripts; every interpolated value is a JSON literal.
use crate::base::{
    address,
    error::{Error, Kind, Result},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;
/// What the page is: a script without anything of a profile in it.
pub static STATUS: LazyLock<String> =
    LazyLock::new(|| addressed(include_str!("../../../assets/page_status_script.js")));
const GRID: &str = include_str!("../../../assets/profile_grid_script_template.js");
const ANCHOR: &str = include_str!("../../../assets/profile_post_anchor_script_template.js");
const SEARCH: &str = include_str!("../../../assets/profile_search_scroll_script_template.js");
const SEEK: &str = include_str!("../../../assets/profile_search_seek_script_template.js");
const RESET: &str = include_str!("../../../assets/profile_grid_reset_script_template.js");
const HISTORY: &str = include_str!("../../../assets/profile_history_back_script_template.js");
const SCROLL: &str = include_str!("../../../assets/profile_scroll_script_template.js");
const STANDING: &str = include_str!("../../../assets/profile_standing_script_template.js");
const ROUTE: &str = include_str!("../../../assets/profile_route_guard_helper.js");
const MEMBERSHIP: &str = include_str!("../../../assets/profile_post_membership_helper.js");
const PROBE: &str = crate::base::host_files::BROWSER_PROBE;
/// HTTP status of the open document, or 0 when there was no answer.
pub(super) const DOCUMENT_STATUS: &str =
    "String(performance.getEntriesByType('navigation')[0]?.responseStatus ?? 0)";
/// Code identity of the exact probe prefixed to managed browser operations.
pub fn embedded_probe_sha256() -> String {
    hex::encode(Sha256::digest(PROBE.as_bytes()))
}
fn literal(v: &str) -> String {
    json!(v).to_string()
}
/// A request to the app that opens a page or scrolls, told by its text alone.
#[cfg(all(test, unix))]
pub(crate) fn counts(request: &serde_json::Value) -> bool {
    match request["op"].as_str() {
        Some("navigate" | "reload") => true,
        Some("evaluate") => request["args"]["script"].as_str().is_some_and(|script| {
            !script.starts_with(PROBE)
                && [
                    "const shouldClick = true",
                    "window.scrollTo(",
                    "history.back()",
                ]
                .iter()
                .any(|action| script.contains(action))
        }),
        _ => false,
    }
}
/// The scripts leave the addresses of Instagram open, so that one place names them.
fn addressed(script: &str) -> String {
    script
        .replace("__INSTAGRAM_HOSTS__", &json!(address::HOSTS).to_string())
        .replace("__INSTAGRAM_ORIGIN__", &literal(address::ORIGIN))
}
pub fn build(template: &str, profile: &str, shortcode: Option<&str>) -> Result<String> {
    if muselens_core::names::profiles::normalize_username(profile)? != profile {
        return Err(Error::new(Kind::Protocol));
    }
    if shortcode.is_some_and(|s| {
        s.is_empty()
            || s.len() > 64
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    let mut script = template
        .replace("__PROFILE__", &literal(profile))
        .replace("__OWNER__", &literal(profile))
        .replace("__PROFILE_ROUTE_GUARD_HELPER__", ROUTE)
        .replace("__PROFILE_POST_MEMBERSHIP_HELPER__", MEMBERSHIP);
    script = addressed(&script);
    if let Some(s) = shortcode {
        script = script.replace("__SHORTCODE__", &literal(s));
    }
    Ok(script)
}
pub fn grid(p: &str) -> Result<String> {
    Ok(build(GRID, p, None)?.replacen(
        "const diagnosticMembership = false;",
        "const diagnosticMembership = true;",
        1,
    ))
}
pub(super) fn standing(p: &str) -> Result<String> {
    build(STANDING, p, None)
}
pub fn anchor(p: &str, s: &str, click: bool) -> Result<String> {
    Ok(
        build(ANCHOR, p, Some(s))?
            .replace("__SHOULD_CLICK__", if click { "true" } else { "false" }),
    )
}
pub(super) fn verified_anchor(p: &str, s: &str) -> Result<String> {
    let probe = anchor(p, s, true)?;
    let admission = "exactShortcode(anchor) === expectedShortcode";
    if probe.matches(admission).count() != 1 {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(probe.replacen(
        admission,
        "exactShortcode(anchor) === expectedShortcode && !anchor.closest('header,nav,aside,footer,article,[role=\"navigation\"],[role=\"dialog\"]')",
        1,
    ))
}
pub fn search(p: &str, direction: &str) -> Result<String> {
    if !matches!(direction, "up" | "down") {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(build(SEARCH, p, None)?
        .replace("__DIRECTION__", &literal(direction))
        .replace("__VIEWPORT_FRACTION__", "0.85"))
}
pub fn seek(p: &str, target_y: f64) -> Result<String> {
    if !target_y.is_finite() || !(0.0..=1e12).contains(&target_y) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(build(SEEK, p, None)?.replace("__TARGET_Y__", &json!(target_y).to_string()))
}
pub fn reset(p: &str) -> Result<String> {
    build(RESET, p, None)
}
pub fn history(p: &str, s: &str) -> Result<String> {
    build(HISTORY, p, Some(s))
}
pub fn publication(p: &str, s: &str) -> Result<String> {
    publication_with_coauthors(p, s, false)
}
pub fn publication_with_coauthors(p: &str, s: &str, allow_coauthors: bool) -> Result<String> {
    publication_with_association(p, s, allow_coauthors, None)
}
pub(super) fn publication_with_association(
    p: &str,
    s: &str,
    allow_coauthors: bool,
    association: Option<&super::PostAssociation>,
) -> Result<String> {
    build("", p, Some(s))?;
    let proof = association_literal(p, s, allow_coauthors, association)?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportPublication({},{},{allow_coauthors},{proof});",
        literal(s),
        literal(p),
    ))
}
fn association_literal(
    p: &str,
    s: &str,
    allow_coauthors: bool,
    association: Option<&super::PostAssociation>,
) -> Result<String> {
    let Some(association) = association else {
        return Ok("null".to_owned());
    };
    if !allow_coauthors {
        return Err(Error::new(Kind::Protocol));
    }
    association.validate(p, s)?;
    serde_json::to_string(association).map_err(crate::base::error::protocol)
}
pub(super) fn association(p: &str, s: &str) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportAssociation({},{},true);",
        literal(s),
        literal(p)
    ))
}
pub(super) fn resolve_collaborators(
    p: &str,
    s: &str,
    readiness_cutoff_unix_ms: Option<u64>,
) -> Result<String> {
    build("", p, Some(s))?;
    let host_deadline = "muselensBrowserOperationDeadlineUnixMs";
    let deadline = match readiness_cutoff_unix_ms {
        Some(cutoff) if (1..=9_007_199_254_740_991).contains(&cutoff) => {
            format!("Math.min({host_deadline},{cutoff})")
        }
        Some(_) => return Err(Error::new(Kind::Protocol)),
        None => host_deadline.to_owned(),
    };
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportResolveCollaborators({},{},'managed',{deadline});",
        literal(s),
        literal(p)
    ))
}
pub fn scroll(p: &str) -> Result<String> {
    Ok(build(SCROLL, p, None)?.replace("__VIEWPORT_FRACTION__", "0.85"))
}
pub fn media(p: &str, s: &str) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportMedia({},{},false,null,true);",
        literal(s),
        literal(p)
    ))
}
pub(super) fn profile_ownership_health(p: &str) -> Result<String> {
    build("", p, None)?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportProfileOwnershipHealth({});",
        literal(p)
    ))
}
pub(super) fn ownership_skip_check(p: &str, s: &str, profile_link: bool) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportOwnershipSkipCheck({},{},{profile_link},true);",
        literal(s),
        literal(p)
    ))
}
pub(crate) fn membership_check(p: &str, s: &str) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportMembershipCheck({},{},muselensMembershipResponseStatus);",
        literal(s),
        literal(p)
    ))
}
pub(crate) fn worklist_media(p: &str, s: &str) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportWorklistMedia({},{});",
        literal(s),
        literal(p)
    ))
}
pub(super) fn media_with_association(
    p: &str,
    s: &str,
    allow_coauthors: bool,
    association: Option<&super::PostAssociation>,
) -> Result<String> {
    let proof = association_literal(p, s, allow_coauthors, association)?;
    if !allow_coauthors {
        return media(p, s);
    }
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportMedia({},{},true,{proof},true);",
        literal(s),
        literal(p)
    ))
}
pub fn prepare_media(p: &str, s: &str) -> Result<String> {
    build("", p, Some(s))?;
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportPrepareMedia({},{});",
        literal(s),
        literal(p)
    ))
}
pub(super) fn prepare_media_with_association(
    p: &str,
    s: &str,
    allow_coauthors: bool,
    association: Option<&super::PostAssociation>,
) -> Result<String> {
    let proof = association_literal(p, s, allow_coauthors, association)?;
    if !allow_coauthors {
        return prepare_media(p, s);
    }
    build("", p, Some(s))?;
    let suffix = if association.is_some() {
        format!(",{proof}")
    } else {
        String::new()
    };
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportPrepareMedia({},{},true{suffix});",
        literal(s),
        literal(p)
    ))
}
pub fn next(p: &str, s: &str, signature: &str) -> Result<String> {
    build("", p, Some(s))?;
    if signature.is_empty() || signature.len() > 65536 {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportNext({},{},{});",
        literal(s),
        literal(p),
        literal(signature)
    ))
}
pub(super) fn next_with_association(
    p: &str,
    s: &str,
    signature: &str,
    allow_coauthors: bool,
    association: Option<&super::PostAssociation>,
) -> Result<String> {
    let proof = association_literal(p, s, allow_coauthors, association)?;
    if !allow_coauthors {
        return next(p, s, signature);
    }
    build("", p, Some(s))?;
    if signature.is_empty() || signature.len() > 65536 {
        return Err(Error::new(Kind::Protocol));
    }
    let suffix = if association.is_some() {
        format!(",{proof}")
    } else {
        String::new()
    };
    Ok(format!(
        "{PROBE}\nwindow.InstagramProbe.transportNext({},{},{},true{suffix});",
        literal(s),
        literal(p),
        literal(signature)
    ))
}
#[cfg(test)]
mod tests;
