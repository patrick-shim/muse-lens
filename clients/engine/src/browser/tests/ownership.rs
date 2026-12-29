//! The short check of who owns a post, and the full search that may follow.
use super::*;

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
            if script == *scripts::STATUS {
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
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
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
            if script == *scripts::STATUS {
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
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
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
            if script == *scripts::STATUS {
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
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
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
