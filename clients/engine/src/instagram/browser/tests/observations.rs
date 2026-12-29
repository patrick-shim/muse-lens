//! What an answer of the page must look like to be believed.
use super::*;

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
    observed["width"] = json!(3024);
    observed["offer"] = json!({"listed":[640,1080],"data":[3024],"original":3024,"natural":1080,"place":470,"sizes":"470px","page":1025,"sharp":200});
    let told = validate_media(&observed, PROFILE).unwrap().offered();
    assert!(!told.1 && told.0.starts_with("widths in the list: 640 1080; in the page data: 3024 (0 files, []); original: 3024; taken: 3024;"), "{told:?}");
    // The largest one here, but the owner of the photo sent a larger one.
    observed["width"] = json!(1080);
    observed["offer"]["from"] = json!(["document", "drawn"]);
    observed["offer"]["dpr"] = json!("1");
    let told = validate_media(&observed, PROFILE).unwrap().offered();
    assert!(
        told.1 && told.0.contains("[Document, Drawn]") && told.0.contains("dpr=1 wd="),
        "{told:?}"
    );
    assert!(!told.0.contains("stores asked") && !told.0.contains("in other files"));
    // The page has more, but nothing that may be taken.
    observed["offer"]["from"] = json!(["document", "drawn", "stored"]);
    observed["offer"]["stores"] = json!(1);
    observed["offer"]["renamed"] = json!([3024]);
    observed["offer"]["widthless"] = json!(2);
    let told = validate_media(&observed, PROFILE).unwrap().offered();
    assert!(
        told.1
            && told
                .0
                .ends_with("; stores asked: 1; in other files: 3024; without a width: 2"),
        "{told:?}"
    );
    let mut long = observed.clone();
    for list in ["listed", "data", "renamed"] {
        long["offer"][list] = json!((10_000..10_032).collect::<Vec<u32>>());
    }
    assert!(validate_media(&long, PROFILE).unwrap().offered().0.len() <= 480);
    // Nobody knows whether there is a larger one.
    observed["width"] = json!(0);
    observed["offer"]["why"] = json!("other_photo");
    let told = validate_media(&observed, PROFILE).unwrap().offered();
    assert!(told.1 && told.0.contains("OtherPhoto"), "{told:?}");
    observed["offer"]["why"] = json!("https://private.example/");
    assert!(validate_media(&observed, PROFILE).is_err());
    for (width, known) in [(json!(1440), Some(1440)), (json!(0), None)] {
        let mut observed = media();
        observed["width"] = width;
        assert_eq!(validate_media(&observed, PROFILE).unwrap().width, known);
    }
    for width in [json!("1440"), json!(-1), Value::Null] {
        let mut observed = media();
        observed["width"] = width;
        assert!(validate_media(&observed, PROFILE).is_err());
    }
    let mut observed = media();
    observed["kind"] = json!("video");
    assert!(validate_media(&observed, PROFILE).is_err());
    observed.as_object_mut().unwrap().remove("url");
    assert!(validate_media(&observed, PROFILE).is_err());
    observed["signature"] =
        json!(r#"{"v":2.0,"kind":"video","strong":["/video.mp4"],"fallback":[]}"#);
    assert!(validate_media(&observed, PROFILE).is_err());
}
