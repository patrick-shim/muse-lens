//! Trusted code-native browser scripts; every interpolated value is a JSON literal.
use crate::{
    browser::address,
    error::{Error, Kind, Result},
    strict_json,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::LazyLock};
/// What the page is: a script without anything of a profile in it.
pub static STATUS: LazyLock<String> =
    LazyLock::new(|| addressed(include_str!("../../assets/page_status_script.js")));
const GRID: &str = include_str!("../../assets/profile_grid_script_template.js");
const ANCHOR: &str = include_str!("../../assets/profile_post_anchor_script_template.js");
const SEARCH: &str = include_str!("../../assets/profile_search_scroll_script_template.js");
const SEEK: &str = include_str!("../../assets/profile_search_seek_script_template.js");
const RESET: &str = include_str!("../../assets/profile_grid_reset_script_template.js");
const HISTORY: &str = include_str!("../../assets/profile_history_back_script_template.js");
const SCROLL: &str = include_str!("../../assets/profile_scroll_script_template.js");
const STANDING: &str = include_str!("../../assets/profile_standing_script_template.js");
const ROUTE: &str = include_str!("../../assets/profile_route_guard_helper.js");
const MEMBERSHIP: &str = include_str!("../../assets/profile_post_membership_helper.js");
const PROBE: &str = crate::host_files::BROWSER_PROBE;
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
pub(crate) fn counts(request: &Value) -> bool {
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
    if muselens_core::profiles::normalize_username(profile)? != profile {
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
    serde_json::to_string(association).map_err(crate::error::protocol)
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
type Signature = (String, BTreeSet<String>, BTreeSet<String>);
fn parse_signature(s: &str) -> Option<Signature> {
    let v = strict_json::parse(s.as_bytes(), 65536).ok()?;
    if v.as_object()?.len() != 4
        || v["v"].as_u64() != Some(2)
        || !matches!(v["kind"].as_str()?, "photo" | "video")
    {
        return None;
    }
    let tokens = |key: &str| -> Option<BTreeSet<String>> {
        v[key]
            .as_array()?
            .iter()
            .map(|i| i.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
            .collect()
    };
    let strong = tokens("strong")?;
    let fallback = tokens("fallback")?;
    if strong.is_empty() && fallback.is_empty() {
        return None;
    }
    Some((v["kind"].as_str()?.to_owned(), strong, fallback))
}
/// Auxiliary closed facts only: no token, URL, digest or parse failure is exported.
pub(super) fn signature_diagnostics(expected: &str, actual: &str) -> Map<String, Value> {
    let expected = parse_signature(expected);
    let actual = parse_signature(actual);
    let mut facts = Map::new();
    for (prefix, signature) in [("expected", &expected), ("actual", &actual)] {
        let (class, strong_count, fallback_count, blob_count) = match signature {
            Some((_, strong, fallback)) => (
                if strong.is_empty() {
                    "fallback_only"
                } else if fallback.is_empty() {
                    "strong_only"
                } else {
                    "mixed"
                },
                strong.len(),
                fallback.len(),
                strong
                    .union(fallback)
                    .filter(|token| token.starts_with("blob:"))
                    .count(),
            ),
            None => ("invalid", 0, 0, 0),
        };
        facts.insert(
            format!("{prefix}_signature_valid"),
            json!(signature.is_some()),
        );
        facts.insert(format!("{prefix}_source_class"), json!(class));
        facts.insert(format!("{prefix}_strong_count"), json!(strong_count));
        facts.insert(format!("{prefix}_fallback_count"), json!(fallback_count));
        facts.insert(format!("{prefix}_blob_count"), json!(blob_count));
    }
    let (strong_matches, fallback_matches, identity_matches) = match (&expected, &actual) {
        (Some((_, a, af)), Some((_, b, bf))) => {
            let left: BTreeSet<_> = a.union(af).collect();
            let right: BTreeSet<_> = b.union(bf).collect();
            (
                a.intersection(b).count(),
                af.intersection(bf).count(),
                left.intersection(&right).count(),
            )
        }
        _ => (0, 0, 0),
    };
    facts.insert("strong_match_count".into(), json!(strong_matches));
    facts.insert("fallback_match_count".into(), json!(fallback_matches));
    facts.insert("identity_match_count".into(), json!(identity_matches));
    facts
}
pub fn equivalent(left: &str, right: &str) -> bool {
    let (Some((kind, a, af)), Some((other, b, bf))) =
        (parse_signature(left), parse_signature(right))
    else {
        return false;
    };
    if kind != other {
        return false;
    }
    if !a.is_empty() && !b.is_empty() {
        !a.is_disjoint(&b)
    } else {
        !a.union(&af)
            .cloned()
            .collect::<BTreeSet<_>>()
            .is_disjoint(&b.union(&bf).cloned().collect())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_probe_identity_matches_the_managed_script_prefix() {
        for script in [
            publication("test", "Ab").unwrap(),
            publication_with_coauthors("test", "Ab", true).unwrap(),
            media("test", "Ab").unwrap(),
            worklist_media("test", "Ab").unwrap(),
            ownership_skip_check("test", "Ab", false).unwrap(),
            membership_check("test", "Ab").unwrap(),
            profile_ownership_health("test").unwrap(),
            prepare_media("test", "Ab").unwrap(),
            next("test", "Ab", "fixture-signature").unwrap(),
        ] {
            assert!(script.starts_with(PROBE));
            assert_eq!(
                embedded_probe_sha256(),
                hex::encode(Sha256::digest(&script.as_bytes()[..PROBE.len()]))
            );
        }
    }
    #[test]
    fn coauthor_script_opt_in_preserves_strict_defaults_and_resolves_shared_membership() {
        let signature = "fixture-signature";
        assert_eq!(
            media_with_association("test", "Ab", false, None).unwrap(),
            media("test", "Ab").unwrap()
        );
        assert!(
            worklist_media("test", "Ab")
                .unwrap()
                .ends_with("transportWorklistMedia(\"Ab\",\"test\");")
        );
        assert!(worklist_media("foreign/profile", "Ab").is_err());
        assert!(worklist_media("test", "Ab/Foreign").is_err());
        assert_eq!(
            prepare_media_with_association("test", "Ab", false, None).unwrap(),
            prepare_media("test", "Ab").unwrap()
        );
        assert_eq!(
            next_with_association("test", "Ab", signature, false, None).unwrap(),
            next("test", "Ab", signature).unwrap()
        );
        assert_eq!(
            publication_with_coauthors("test", "Ab", false).unwrap(),
            publication("test", "Ab").unwrap()
        );
        assert!(
            media_with_association("test", "Ab", true, None)
                .unwrap()
                .ends_with("transportMedia(\"Ab\",\"test\",true,null,true);")
        );
        assert!(
            prepare_media_with_association("test", "Ab", true, None)
                .unwrap()
                .ends_with("transportPrepareMedia(\"Ab\",\"test\",true);")
        );
        assert!(
            next_with_association("test", "Ab", signature, true, None)
                .unwrap()
                .ends_with("transportNext(\"Ab\",\"test\",\"fixture-signature\",true);")
        );
        let publication = publication_with_coauthors("test", "Ab", true).unwrap();
        assert!(publication.starts_with(PROBE));
        assert!(publication.ends_with("transportPublication(\"Ab\",\"test\",true,null);"));
        assert!(
            publication_with_coauthors("test", "Ab", false)
                .unwrap()
                .ends_with("transportPublication(\"Ab\",\"test\",false,null);")
        );
        assert!(!STATUS.contains("__"));
        for script in [grid("test").unwrap(), anchor("test", "Ab", true).unwrap()] {
            assert!(script.contains(&addressed(MEMBERSHIP)));
            assert!(!script.contains("__INSTAGRAM_"));
            assert!(!script.contains("__PROFILE_POST_MEMBERSHIP_HELPER__"));
        }
        for allow in [false, true] {
            assert!(media_with_association("foreign/profile", "Ab", allow, None).is_err());
            assert!(publication_with_coauthors("test", "Ab/Foreign", allow).is_err());
            assert!(prepare_media_with_association("test", "", allow, None).is_err());
            assert!(next_with_association("test", "Ab", "", allow, None).is_err());
        }
    }
    #[test]
    fn captured_association_templates_are_explicit_bounded_and_default_strict() {
        let raw = json!({"kind":"association","association":{"v":1,"profile":"test",
            "shortcode":"Ab","original_author":"original_author",
            "published_at_utc":"2026-10-01T01:00:00.000Z"}})
        .to_string();
        let proof =
            super::super::parse_post_association(&raw, "test", "Ab", "2026-10-01T01:00:00Z")
                .unwrap()
                .unwrap();
        let literal = serde_json::to_string(&proof).unwrap();
        assert!(
            association("test", "Ab")
                .unwrap()
                .ends_with("transportAssociation(\"Ab\",\"test\",true);")
        );
        assert!(
            media_with_association("test", "Ab", true, Some(&proof))
                .unwrap()
                .ends_with(&format!(
                    "transportMedia(\"Ab\",\"test\",true,{literal},true);"
                ))
        );
        assert!(
            prepare_media_with_association("test", "Ab", true, Some(&proof))
                .unwrap()
                .ends_with(&format!(
                    "transportPrepareMedia(\"Ab\",\"test\",true,{literal});"
                ))
        );
        assert!(
            next_with_association("test", "Ab", "signature", true, Some(&proof))
                .unwrap()
                .ends_with(&format!(
                    "transportNext(\"Ab\",\"test\",\"signature\",true,{literal});"
                ))
        );
        let publication_script =
            publication_with_association("test", "Ab", true, Some(&proof)).unwrap();
        assert!(publication_script.ends_with(&format!(
            "transportPublication(\"Ab\",\"test\",true,{literal});"
        )));
        assert!(
            publication_with_coauthors("test", "Ab", true)
                .unwrap()
                .ends_with("transportPublication(\"Ab\",\"test\",true,null);")
        );
        assert!(
            publication("test", "Ab")
                .unwrap()
                .ends_with("transportPublication(\"Ab\",\"test\",false,null);")
        );
        for (p, s, allow, expected) in [
            ("foreign", "Ab", true, Kind::Validation),
            ("test", "Other", true, Kind::Validation),
            ("test", "Ab", false, Kind::Protocol),
        ] {
            for result in [
                publication_with_association(p, s, allow, Some(&proof)),
                media_with_association(p, s, allow, Some(&proof)),
                prepare_media_with_association(p, s, allow, Some(&proof)),
                next_with_association(p, s, "signature", allow, Some(&proof)),
            ] {
                assert_eq!(result.err().unwrap().kind, expected);
            }
        }
    }
    #[test]
    fn signature_diagnostics_are_closed_private_counts_without_equivalence_authority() {
        let expected = json!({"v":2,"kind":"video",
            "strong":["blob:PRIVATE_BLOB","/PRIVATE_HTTP_A"],
            "fallback":["PRIVATE_POSTER","blob:PRIVATE_BLOB","PRIVATE_POSTER"]})
        .to_string();
        let actual = json!({"v":2,"kind":"video","strong":["/PRIVATE_HTTP_B"],
            "fallback":["PRIVATE_POSTER","blob:PRIVATE_BLOB"]})
        .to_string();
        let facts = signature_diagnostics(&expected, &actual);
        let keys: BTreeSet<_> = facts.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                "expected_signature_valid",
                "actual_signature_valid",
                "expected_source_class",
                "actual_source_class",
                "expected_strong_count",
                "actual_strong_count",
                "expected_fallback_count",
                "actual_fallback_count",
                "expected_blob_count",
                "actual_blob_count",
                "strong_match_count",
                "fallback_match_count",
                "identity_match_count",
            ])
        );
        assert_eq!(facts["expected_signature_valid"], true);
        assert_eq!(facts["actual_signature_valid"], true);
        assert_eq!(facts["expected_source_class"], "mixed");
        assert_eq!(facts["actual_source_class"], "mixed");
        assert_eq!(facts["expected_strong_count"], 2);
        assert_eq!(facts["actual_strong_count"], 1);
        assert_eq!(facts["expected_fallback_count"], 2);
        assert_eq!(facts["actual_fallback_count"], 2);
        assert_eq!(facts["expected_blob_count"], 1);
        assert_eq!(facts["actual_blob_count"], 1);
        assert_eq!(facts["strong_match_count"], 0);
        assert_eq!(facts["fallback_match_count"], 2);
        assert_eq!(facts["identity_match_count"], 2);
        assert!(!equivalent(&expected, &actual));
        let serialized = serde_json::to_string(&facts).unwrap();
        assert!(!serialized.contains("PRIVATE") && !serialized.contains("blob:"));

        let old = json!({"v":2,"kind":"video","strong":[],
            "fallback":["blob:PRIVATE_OLD","PRIVATE_POSTER"]})
        .to_string();
        let new = json!({"v":2,"kind":"video","strong":[],
            "fallback":["blob:PRIVATE_NEW","PRIVATE_POSTER"]})
        .to_string();
        let renewed = signature_diagnostics(&old, &new);
        assert_eq!(renewed["expected_source_class"], "fallback_only");
        assert_eq!(renewed["actual_source_class"], "fallback_only");
        assert_eq!(renewed["expected_blob_count"], 1);
        assert_eq!(renewed["actual_blob_count"], 1);
        assert_eq!(renewed["strong_match_count"], 0);
        assert_eq!(renewed["fallback_match_count"], 1);
        assert_eq!(renewed["identity_match_count"], 1);
        assert!(equivalent(&old, &new));
        let strong = r#"{"v":2,"kind":"photo","strong":["PRIVATE_PHOTO"],"fallback":[]}"#;
        assert_eq!(
            signature_diagnostics(strong, strong)["actual_source_class"],
            "strong_only"
        );
    }
    #[test]
    fn signature_diagnostics_preserve_strict_parse_bounds_and_invalid_refusal() {
        let valid = r#"{"v":2,"kind":"video","strong":[],"fallback":["PRIVATE_POSTER"]}"#;
        let oversized = json!({"v":2,"kind":"video","strong":[],
            "fallback":["PRIVATE".repeat(10000)]})
        .to_string();
        for invalid in [
            "old",
            r#"{"v":2.0,"kind":"video","strong":[],"fallback":["PRIVATE"]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":[]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":[""]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":[1]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":["PRIVATE"],"extra":true}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":["a"],"fallback":["b"]}"#,
            oversized.as_str(),
        ] {
            let facts = signature_diagnostics(valid, invalid);
            assert_eq!(facts["expected_signature_valid"], true);
            assert_eq!(facts["actual_signature_valid"], false);
            assert_eq!(facts["actual_source_class"], "invalid");
            for field in [
                "actual_strong_count",
                "actual_fallback_count",
                "actual_blob_count",
                "strong_match_count",
                "fallback_match_count",
                "identity_match_count",
            ] {
                assert_eq!(facts[field], 0);
            }
            let output = serde_json::to_string(&facts).unwrap();
            assert!(output.len() < 1024 && !output.contains("PRIVATE"));
            assert!(!equivalent(valid, invalid));
            assert!(!equivalent(invalid, valid));
        }
    }
    #[test]
    fn signatures_use_identity_not_strings() {
        assert!(!equivalent("old", "old"));
        assert!(!equivalent(
            r#"{"v":2.0,"kind":"photo","strong":["/a"],"fallback":[]}"#,
            r#"{"v":2.0,"kind":"photo","strong":["/a"],"fallback":[]}"#
        ));
        assert!(equivalent(
            r#"{"v":2,"kind":"photo","strong":["/a"],"fallback":[]}"#,
            r#"{"v":2,"kind":"photo","strong":["/a","/b"],"fallback":[]}"#
        ));
        assert!(!equivalent(
            r#"{"v":2,"kind":"photo","strong":["/a"],"fallback":[]}"#,
            r#"{"v":2,"kind":"photo","strong":["/b"],"fallback":[]}"#
        ));
        assert!(equivalent(
            r#"{"v":2,"kind":"video","strong":[],"fallback":["blob:old","/poster"]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":["blob:new","/poster"]}"#
        ));
        assert!(!equivalent(
            r#"{"v":2,"kind":"video","strong":["/a"],"fallback":["/poster"]}"#,
            r#"{"v":2,"kind":"video","strong":["/b"],"fallback":["/poster"]}"#
        ));
        assert!(!equivalent(
            r#"{"v":2,"kind":"video","strong":[],"fallback":["blob:old"]}"#,
            r#"{"v":2,"kind":"video","strong":[],"fallback":["blob:new"]}"#
        ));
        assert!(!equivalent(
            r#"{"v":2,"kind":"photo","strong":["/a"],"fallback":[]}"#,
            r#"{"v":2,"kind":"video","strong":["/a"],"fallback":[]}"#
        ));
    }
    #[test]
    fn seek_rejects_nonfinite_and_unbounded_positions_before_dispatch() {
        for target in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 1e12 + 1.0] {
            assert!(seek("test", target).is_err());
        }
        assert!(seek("test", 0.0).is_ok());
        assert!(seek("test", 1e12).is_ok());
    }
    #[test]
    fn templates_resolve_all_placeholders() {
        let unresolved = regex::Regex::new("__[A-Z_]+__").unwrap();
        for script in [
            grid("test").unwrap(),
            anchor("test", "Ab", true).unwrap(),
            search("test", "up").unwrap(),
            seek("test", 4000.0).unwrap(),
            reset("test").unwrap(),
            history("test", "Ab").unwrap(),
            publication("test", "Ab").unwrap(),
            scroll("test").unwrap(),
            prepare_media("test", "Ab").unwrap(),
            publication_with_coauthors("test", "Ab", true).unwrap(),
            media_with_association("test", "Ab", true, None).unwrap(),
            prepare_media_with_association("test", "Ab", true, None).unwrap(),
            next_with_association("test", "Ab", "fixture-signature", true, None).unwrap(),
            association("test", "Ab").unwrap(),
        ] {
            assert!(!unresolved.is_match(&script));
        }
        for (profile, shortcode) in [
            ("test", "Ab');privateMutation();//"),
            ("test", ""),
            ("test", "Ab/Other"),
            ("Test", "Ab"),
            ("test/foreign", "Ab"),
        ] {
            assert!(prepare_media(profile, shortcode).is_err());
        }
    }
}
