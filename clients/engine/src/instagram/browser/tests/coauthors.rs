//! Posts of several people.
use super::*;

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
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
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
        let initial_publication = scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap();
        let strict_publication = scripts::publication(PROFILE, CODE).unwrap();
        let verified_script = verified_publication.clone();
        let resolve_script = resolve.clone();
        let driver_bounded_prefix = bounded_prefix.to_owned();
        let captured = captured.clone();
        let mut path = PROFILE_PATH;
        let mut publication_reads = 0;
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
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
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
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
            + driver
                .count_script(&scripts::publication_with_coauthors(PROFILE, CODE, true).unwrap());
        match case {
            "transient_wrong_owner" | "expired_resolver_status" | "expired_resolver_result" => {
                assert_eq!(plain_reads, 2, "{case}");
            }
            "wrong_owner_route_drift" | "unacknowledged_wrong_owner" | "expired_wrong_owner" => {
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
                request["args"]["script"]
                    .as_str()
                    .is_some_and(|script| script == resolve || script.starts_with(bounded_prefix))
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
            } else if script == association {
                assert_eq!(path, POST_PATH);
                Some(Reply::json(json!({"kind":"missing"})))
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
async fn coauthor_dispatch_requires_exact_managed_profile_post_and_generation() {
    let code = "SharedFixture";
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, code, false).unwrap();
    let click = scripts::anchor(PROFILE, code, true).unwrap();
    let strict_media = scripts::media(PROFILE, code).unwrap();
    let owned_media = scripts::media_with_association(PROFILE, code, true, None).unwrap();
    let owned_preparation =
        scripts::prepare_media_with_association(PROFILE, code, true, None).unwrap();
    let strict_publication = scripts::publication(PROFILE, code).unwrap();
    let owned_publication = scripts::publication_with_coauthors(PROFILE, code, true).unwrap();
    let capture_association = scripts::association(PROFILE, code).unwrap();
    let video = json!({"kind":"video","signature":json!({"v":2,"kind":"video","strong":["/fixture-video"],"fallback":[]}).to_string(),
        "owners":[PROFILE],"next":false,"nextCount":0});
    let signature = video["signature"].as_str().unwrap().to_owned();
    let strict_next = scripts::next(PROFILE, code, &signature).unwrap();
    let owned_next = scripts::next_with_association(PROFILE, code, &signature, true, None).unwrap();
    let expected_media = owned_media.clone();
    let expected_preparation = owned_preparation.clone();
    let expected_publication = owned_publication.clone();
    let expected_next = owned_next.clone();
    let mut on_post = false;
    let mut prepared = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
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
