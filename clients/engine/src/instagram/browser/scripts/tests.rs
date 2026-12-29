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
    let proof = super::super::parse_post_association(&raw, "test", "Ab", "2026-10-01T01:00:00Z")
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
