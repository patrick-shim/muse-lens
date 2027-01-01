//! When a post was published, and what the page has to prove for that.
use super::*;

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
        ("foreign_owner", Some(Kind::Publication), 1, 1),
        ("legacy_owner", Some(Kind::Validation), 1, 1),
        ("unknown_click", Some(Kind::Validation), 1, 0),
    ] {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, CODE, false).unwrap();
        let click = scripts::anchor(PROFILE, CODE, true).unwrap();
        let click_script = click.clone();
        let publication = scripts::publication(PROFILE, CODE, true).unwrap();
        let publication_script = publication.clone();
        let check = scripts::ownership_check(PROFILE, CODE).unwrap();
        let mut path = PROFILE_PATH;
        let mut clicks = 0;
        let mut post_reads = 0;
        let mut malformed_reply_sent = false;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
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
            } else if script == check {
                assert_eq!(path, POST_PATH);
                Some(Reply::text("unavailable"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        browser.open_post(CODE).await.unwrap();
        let publication_result = browser.publication(CODE).await;
        if let Some(kind) = expected_kind {
            let error = publication_result.unwrap_err();
            assert_eq!(error.kind, kind, "{case}");
            assert_eq!(
                workflow::recoverable(&error),
                (kind == Kind::Publication).then_some(("publication", "publication_unavailable")),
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
async fn a_visit_counts_for_one_profile_one_post_and_one_page() {
    const CODE: &str = "Fixture";
    let mut on_post = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status(if on_post {
                "/p/Fixture/"
            } else {
                "/fixture_profile/"
            })))
        } else if script == scripts::grid(PROFILE).unwrap() {
            Some(Reply::json(grid(0.0)))
        } else if script == scripts::anchor(PROFILE, CODE, false).unwrap() {
            Some(Reply::text("found"))
        } else if script == scripts::anchor(PROFILE, CODE, true).unwrap() {
            on_post = true;
            Some(Reply::text("clicked"))
        } else {
            [true, false]
                .iter()
                .any(|link| script == scripts::publication(PROFILE, CODE, *link).unwrap())
                .then(|| {
                    Reply::json(json!({"kind":"publication","owners":[PROFILE],
                        "candidates":[{"source":"permalink_time","timestamp":"2026-10-01T01:00:00Z"}]}))
                })
        }
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    browser.open_post(CODE).await.unwrap();
    assert_eq!(browser.proven_shortcode(), Some(CODE));
    browser.generation += 1;
    assert_eq!(browser.proven_shortcode(), None);
    browser.generation -= 1;
    browser.settings.profile = "foreign_profile".to_owned();
    assert_eq!(browser.proven_shortcode(), None);
    browser.settings.profile = PROFILE.to_owned();
    browser.publication(CODE).await.unwrap();
    browser.replace().await.unwrap();
    assert_eq!(browser.proven_shortcode(), None);
    // The head of the page counts again, as nothing came through a link any more.
    browser.publication(CODE).await.unwrap();
    for link in [true, false] {
        let script = scripts::publication(PROFILE, CODE, link).unwrap();
        assert_eq!(driver.count_script(&script), 1);
    }
    browser.close().await.unwrap();
    assert!(browser.provenance.is_none());
}
