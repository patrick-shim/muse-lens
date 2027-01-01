use super::*;
#[test]
fn embedded_probe_identity_matches_the_managed_script_prefix() {
    for script in [
        publication("test", "Ab", true).unwrap(),
        media("test", "Ab").unwrap(),
        worklist_media("test", "Ab").unwrap(),
        ownership_check("test", "Ab").unwrap(),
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
fn a_script_names_one_post_of_one_profile_and_nothing_else() {
    for (script, end) in [
        (
            worklist_media("test", "Ab"),
            "transportWorklistMedia(\"Ab\",\"test\");",
        ),
        (media("test", "Ab"), "transportMedia(\"Ab\",\"test\",true);"),
        (
            prepare_media("test", "Ab"),
            "transportPrepareMedia(\"Ab\",\"test\");",
        ),
        (
            next("test", "Ab", "signature"),
            "transportNext(\"Ab\",\"test\",\"signature\");",
        ),
        (
            ownership_check("test", "Ab"),
            "transportOwnershipCheck(\"Ab\",\"test\");",
        ),
        (
            publication("test", "Ab", true),
            "transportPublication(\"Ab\",\"test\",true);",
        ),
    ] {
        assert!(script.unwrap().ends_with(end), "{end}");
    }
    assert!(!STATUS.contains("__"));
    for script in [grid("test").unwrap(), anchor("test", "Ab", true).unwrap()] {
        assert!(script.contains(&addressed(MEMBERSHIP)));
        assert!(!script.contains("__INSTAGRAM_"));
        assert!(!script.contains("__PROFILE_POST_MEMBERSHIP_HELPER__"));
    }
    for (p, s) in [
        ("foreign/profile", "Ab"),
        ("test", "Ab/Foreign"),
        ("test", ""),
    ] {
        for script in [
            worklist_media(p, s),
            media(p, s),
            prepare_media(p, s),
            next(p, s, "signature"),
            ownership_check(p, s),
            publication(p, s, false),
        ] {
            assert!(script.is_err());
        }
    }
    assert!(next("test", "Ab", "").is_err());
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
        publication("test", "Ab", false).unwrap(),
        scroll("test").unwrap(),
        prepare_media("test", "Ab").unwrap(),
        media("test", "Ab").unwrap(),
        next("test", "Ab", "fixture-signature").unwrap(),
        ownership_check("test", "Ab").unwrap(),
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
