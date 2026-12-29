//! The signature of a slide: which pictures and films it shows, so that one is known again.
use crate::base::strict_json;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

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
}
