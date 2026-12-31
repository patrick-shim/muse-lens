//! What a failure tells, without telling what the page said.
use super::*;

#[tokio::test]
async fn failed_diagnostic_pipe_keeps_the_original_operational_errors() {
    for failure in [Kind::Navigation, Kind::Media, Kind::Validation] {
        crate::waiting::wake::testing::count_turns();
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let control = native.try_clone().unwrap();
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let task = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut line = String::new();
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                let request: Value = serde_json::from_str(&line).unwrap();
                let (result, last) = match request["op"].as_str().unwrap() {
                    "begin" => ("ready".to_owned(), false),
                    "evaluate" if request["args"]["script"] == *scripts::STATUS => {
                        let mut observation = status("/p/PrivateCode/");
                        observation["hasMain"] = json!(failure != Kind::Navigation);
                        observation["hasArticle"] = json!(false);
                        (observation.to_string(), failure == Kind::Navigation)
                    }
                    "evaluate" => (
                        if failure == Kind::Validation {
                            json!({"kind":"wrong_page"})
                        } else {
                            json!({"kind":"loading","reason":"missing_post_owner"})
                        }
                        .to_string(),
                        true,
                    ),
                    _ => panic!("Failure observation must not mutate the browser"),
                };
                if last {
                    // Refuse further writes before delivering the final valid observation.
                    control.shutdown(std::net::Shutdown::Read).unwrap();
                }
                let mut response = serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":result})).unwrap();
                response.push(b'\n');
                reader.get_mut().write_all(&response).await.unwrap();
                if last {
                    break;
                }
            }
        });
        let mut configured = settings();
        configured.navigation = 0.0;
        configured.media = 0.0;
        let mut browser = Browser::begin(pipe.clone(), configured, Cancellation::default())
            .await
            .unwrap();
        let error = match failure {
            Kind::Media => browser.media("PrivateCode", None).await.err().unwrap(),
            Kind::Validation => browser.grid().await.err().unwrap(),
            _ => browser
                .ready("https://www.instagram.com/p/PrivateCode/")
                .await
                .unwrap_err(),
        };
        task.await.unwrap();
        assert_eq!(error.kind, failure);
        assert_eq!(
            pipe.event("fixture diagnostic", false)
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
    }
}

#[tokio::test]
async fn immediate_refusals_identify_the_exact_guard_without_exposing_replies() {
    let cases = [
        (
            Kind::Protocol,
            "Browser refusal: status; reason=invalid_fields.",
        ),
        (
            Kind::Validation,
            "Browser refusal: profile_grid; reason=wrong_page.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: profile_grid; reason=invalid_observation.",
        ),
        (
            Kind::Validation,
            "Browser refusal: anchor_probe; reason=not_visible.",
        ),
        (
            Kind::Validation,
            "Browser refusal: anchor_click; reason=ambiguous.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: history_return; reason=unclassified_reply.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: anchor_probe; reason=unclassified_reply.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: anchor_click; reason=unclassified_reply.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: status; reason=invalid_json.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: profile_grid; reason=invalid_json.",
        ),
        (
            Kind::Protocol,
            "Browser refusal: profile_grid; reason=unclassified_reply.",
        ),
    ];
    for (case, (kind, message)) in cases.into_iter().enumerate() {
        let grid_script = scripts::grid(PROFILE).unwrap();
        let anchor = scripts::anchor(PROFILE, "PrivateCode", false).unwrap();
        let expected_anchor = anchor.clone();
        let click = scripts::anchor(PROFILE, "PrivateCode", true).unwrap();
        let expected_click = click.clone();
        let history = scripts::history(PROFILE, "PrivatePrevious").unwrap();
        let driver = Driver::new(move |request| {
            let script = request["args"]["script"].as_str().unwrap_or("");
            if script == *scripts::STATUS {
                if case == 8 {
                    return Some(Reply::text("PRIVATE_CONTROLLED_REPLY"));
                }
                let mut value = status(if case == 5 {
                    "/p/PrivatePrevious/"
                } else {
                    "/fixture_profile/"
                });
                if case == 0 {
                    value.as_object_mut().unwrap().remove("hasMain");
                }
                Some(Reply::json(value))
            } else if script == grid_script {
                Some(match case {
                    1 => Reply::json(json!({"kind":"wrong_page"})),
                    2 => Reply::json(json!({"kind":"grid"})),
                    9 => Reply::text("PRIVATE_CONTROLLED_REPLY"),
                    10 => Reply::json(json!({"kind":"PRIVATE_CONTROLLED_REPLY"})),
                    _ => Reply::json(grid(0.0)),
                })
            } else if script == expected_anchor {
                Some(Reply::text(match case {
                    3 => "not_visible",
                    6 => "PRIVATE_CONTROLLED_REPLY",
                    _ => "found",
                }))
            } else if script == expected_click {
                Some(Reply::text(if case == 4 {
                    "ambiguous"
                } else {
                    "PRIVATE_CONTROLLED_REPLY"
                }))
            } else if script == history {
                Some(Reply::text("PRIVATE_CONTROLLED_REPLY"))
            } else {
                None
            }
        });
        let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
            .await
            .unwrap();
        if case == 5 {
            browser.provenance = Some(PostProvenance {
                shortcode: "PrivatePrevious".to_owned(),
                profile: PROFILE.to_owned(),
                generation: browser.generation,
                entry: PostEntry::ProfileLink,
                profile_click_acknowledged: true,
                association_capture_pending: false,
                association: None,
            });
        }
        let error = browser.open_post("PrivateCode").await.unwrap_err();
        assert_eq!(error.kind, kind);
        let operation = if matches!(case, 1 | 2 | 9 | 10) {
            "profile_grid"
        } else {
            "post_navigation"
        };
        assert!(
            error
                .diagnostic()
                .starts_with(&format!("Local operation {operation} failed."))
        );
        assert!(!error.retryable() && !error.definite());
        for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!output.contains("PRIVATE_CONTROLLED_REPLY"));
            assert!(!output.contains("PrivateCode"));
            assert!(!output.contains("PrivatePrevious"));
        }
        browser.close().await.unwrap();
        assert!(driver.messages().contains(&message.to_owned()));
        assert!(driver.messages().iter().all(|message| {
            !message.contains("PRIVATE_CONTROLLED_REPLY")
                && !message.contains("PrivateCode")
                && !message.contains("PrivatePrevious")
        }));
        assert_eq!(
            driver.count_script(&click),
            usize::from(matches!(case, 4 | 7))
        );
        assert_eq!(
            driver.count_script(&anchor),
            usize::from(matches!(case, 3 | 4 | 6 | 7))
        );
        assert_eq!(driver.count_op("navigate"), 0);
        assert_eq!(driver.count_op("reload"), 0);
    }
}

#[tokio::test]
async fn navigation_timeout_reports_validated_predicates_without_changing_the_failure() {
    let driver = Driver::new(|request| {
        if request["args"]["script"] == *scripts::STATUS {
            let mut value = status("/p/PrivateCode/");
            value["hasMain"] = json!(false);
            value["hasArticle"] = json!(false);
            Some(Reply::json(value))
        } else {
            None
        }
    });
    let mut browser = Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser
            .ready("https://www.instagram.com/p/PrivateCode/")
            .await
            .unwrap_err()
            .kind,
        Kind::Navigation
    );
    browser.close().await.unwrap();
    assert!(driver.messages().contains(&"Browser failure: navigation_readiness; target=post; route_matches=true; document_loading=false; has_main=false; has_article=false.".to_owned()));
    assert!(
        driver
            .messages()
            .iter()
            .all(|message| !message.contains("PrivateCode") && !message.contains("https:"))
    );
    assert_eq!(driver.count_op("navigate"), 0);
    assert_eq!(driver.count_op("reload"), 0);
}

#[tokio::test]
async fn exhausted_anchor_search_reports_the_closed_state_and_budget_without_clicking() {
    let anchor = scripts::anchor(PROFILE, "PrivateCode", false).unwrap();
    let expected_anchor = anchor.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == grid_script {
            Some(Reply::json(grid(0.0)))
        } else if script == expected_anchor {
            Some(Reply::text("below"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.max_scrolls = 0;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        browser.open_post("PrivateCode").await.unwrap_err().kind,
        Kind::Navigation
    );
    browser.close().await.unwrap();
    assert!(
        driver.messages().contains(
            &"Browser failure: anchor_search; last=below; budget=max_scrolls; scrolls=0; direction=up; reversed=false; start_y=0; start_height=2000; end_y=0; end_height=2000."
                .to_owned()
        )
    );
    assert_eq!(driver.count_script(&anchor), 1);
    assert_eq!(
        driver.count_script(&scripts::anchor(PROFILE, "PrivateCode", true).unwrap()),
        0
    );
    assert_eq!(driver.count_op("navigate"), 0);
}

#[test]
fn a_post_without_its_owner_tells_what_is_missing_in_known_words() {
    let told = |detail: &str| {
        publication_loading(
            &json!({"kind":"loading","reason":"missing_post_owner","detail":detail}),
        )
    };
    let script = include_str!("../../../../../shared/Browser/probe/81-publication.js");
    let words = |call: &str| -> Vec<&str> {
        let start = format!("{call}(\"");
        let calls = script.split(start.as_str()).skip(1);
        calls.filter_map(|rest| rest.split('"').next()).collect()
    };
    let mut details = words("noOwner");
    details.extend(["dialog_obscured", "unclear_notice"]);
    assert!(details.len() > 4);
    for detail in details {
        assert_eq!(told(detail), (Some("missing_post_owner"), Some(detail)));
        assert_eq!(crate::base::trace::reason(detail), detail);
    }
    let author = include_str!("../../../../../shared/Browser/probe/20-author.js");
    let steps = author.split("refused(").skip(1).flat_map(|rest| {
        let call = rest.split(");").next().unwrap_or_default();
        call.split('"').skip(1).step_by(2)
    });
    // Within a call the choice asks for pictures, which is no step.
    let steps = steps.filter(|step| *step != "img").chain(["changed"]);
    let mut told_steps = std::collections::BTreeSet::new();
    for step in steps {
        let step = format!("author_pair_{step}");
        let value = json!({"kind":"loading","reason":"owner_conflict","detail":step});
        assert_eq!(
            publication_loading(&value),
            (Some("owner_conflict"), Some(step.as_str()))
        );
        assert_eq!(crate::base::trace::reason(&step), step);
        told_steps.insert(step);
    }
    assert_eq!(told_steps.len(), 10);
    // The words for the look of the header: the log knows all that the page can say.
    let shape = author.split("function authorPairShape").nth(1).unwrap();
    for word in AUTHOR_PAIR_SHAPES {
        assert_eq!(crate::base::trace::reason(word), *word);
        let short = word.trim_start_matches("pair_");
        let built = short.starts_with("links_") || short.ends_with("_parts");
        assert!(built || shape.contains(&format!("\"{short}\"")), "{word}");
    }
    let value = json!({"shape":["pair_row_word","PRIVATE words","pair_links_two",7]});
    assert_eq!(
        author_pair_shape(&value).collect::<Vec<_>>(),
        ["pair_links_two", "pair_row_word"]
    );
    assert_eq!(author_pair_shape(&json!({"shape":"PRIVATE"})).count(), 0);
    // What the page says never gets through.
    assert_eq!(told("PRIVATE words"), (Some("missing_post_owner"), None));
    for reason in words("loading") {
        let value = json!({"kind":"loading","reason":reason});
        assert_eq!(publication_loading(&value), (Some(reason), None));
        assert_eq!(crate::base::trace::reason(reason), reason);
    }
}
