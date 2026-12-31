//! Instagram shows something else than what was asked for.
use super::*;
use muselens_core::base::situations::Situation;

const CODE: &str = "Ab";

fn refusal(code: &'static str) -> Reply {
    Reply {
        value: Err(code),
        delay: Duration::ZERO,
    }
}
/// The page stands at `path` as soon as an address was opened.
fn at(path: &'static str, refused: bool) -> Driver {
    let mut opened = false;
    Driver::new(move |request| {
        if request["op"] == "navigate" {
            opened = true;
            return refused.then(|| refusal("post_route_refused"));
        }
        (request["args"]["script"] == *scripts::STATUS).then(|| {
            // What the owner left there is no answer of Instagram.
            Reply::json(status(if opened { path } else { "/explore/people/" }))
        })
    })
}
async fn browser(driver: &Driver) -> Browser {
    Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_page_that_nobody_has_named_ends_the_requests_at_once() {
    for path in [
        "/some/new/step/",
        "/auth_platform/codeentry/",
        "/accounts/suspended/",
    ] {
        let driver = at(path, false);
        let mut browser = browser(&driver).await;
        let started = Instant::now();
        let error = browser.navigate(PROFILE_URL).await.unwrap_err();
        assert_eq!(error.kind, Kind::Restriction, "{path}");
        assert_eq!(error.situation(), Situation::CheckScreen);
        assert!(started.elapsed().as_secs_f64() < settings().navigation);
        assert_eq!(driver.count_op("navigate"), 1, "{path}");

        // The same in place of a post, whose other address the app itself refuses.
        let driver = at(path, true);
        let mut browser = self::browser(&driver).await;
        let post = address::post(CODE);
        let error = browser
            .navigate_worklist_canonical(&post)
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Restriction, "{path}");
        assert_eq!(driver.count_op("navigate"), 1, "{path}");
        // Nothing is asked for while it stands there.
        let error = browser
            .navigate_worklist_canonical(&post)
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Restriction, "{path}");
        assert_eq!(driver.count_op("navigate"), 1, "{path}");
    }
}

#[tokio::test]
async fn the_front_page_in_place_of_a_profile_is_asked_past_once() {
    for (path, opened) in [("/", 2), ("/accounts/onetap/", 2), ("/another_profile/", 1)] {
        let driver = at(path, false);
        let mut browser = browser(&driver).await;
        let error = browser.navigate(PROFILE_URL).await.unwrap_err();
        assert_eq!(error.kind, Kind::Restriction, "{path}");
        assert_eq!(driver.count_op("navigate"), opened, "{path}");
    }
}

#[tokio::test]
async fn a_check_at_an_address_like_that_of_a_profile_is_no_profile() {
    let at = |content: bool, refused: bool| {
        Driver::new(move |request| {
            if request["op"] == "navigate" {
                return refused.then(|| refusal("post_route_refused"));
            }
            (request["args"]["script"] == *scripts::STATUS).then(|| {
                let mut page = status("/another_step/");
                page["hasMain"] = json!(content);
                page["asksAlone"] = json!(!content);
                Reply::json(page)
            })
        })
    };
    let driver = at(false, false);
    let mut browser = browser(&driver).await;
    let error = browser.navigate(PROFILE_URL).await.unwrap_err();
    assert_eq!(error.situation(), Situation::CheckScreen);
    assert_eq!(driver.count_op("navigate"), 1);

    for refused in [true, false] {
        let driver = at(false, refused);
        let mut browser = self::browser(&driver).await;
        let error = browser
            .navigate_worklist_canonical(&address::post(CODE))
            .await
            .unwrap_err();
        assert_eq!(error.situation(), Situation::CheckScreen);
        assert_eq!(driver.count_op("navigate"), 1);
    }

    // A post that is gone leads to a profile now and then, which may be gone as well or slow to
    // be drawn. Then only that post is looked for.
    let driver = at(true, true);
    let mut browser = self::browser(&driver).await;
    let error = browser
        .navigate_worklist_canonical(&address::post(CODE))
        .await
        .unwrap_err();
    assert!(error.is_post_route_refused());
}

#[tokio::test]
async fn a_slow_page_or_one_that_was_passed_through_is_no_check() {
    let mut looks = 0;
    let driver = Driver::new(move |request| {
        (request["args"]["script"] == *scripts::STATUS).then(|| {
            looks += 1;
            let mut page = status(if looks == 3 {
                "/some/new/step/"
            } else {
                "/fixture_profile/"
            });
            if looks < 3 {
                page["ready"] = json!("loading");
                page["hasMain"] = json!(false);
            }
            Reply::json(page)
        })
    });
    let mut browser = browser(&driver).await;
    browser.navigate(PROFILE_URL).await.unwrap();
    assert_eq!(driver.count_op("navigate"), 1);

    // A post that shows nothing at its own address is only that post.
    let driver = Driver::new(|request| {
        (request["args"]["script"] == *scripts::STATUS).then(|| {
            let mut page = status("/p/Ab/");
            page["hasMain"] = json!(false);
            Reply::json(page)
        })
    });
    let mut browser = self::browser(&driver).await;
    let error = browser
        .navigate_worklist_canonical(&address::post(CODE))
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Navigation);
}

#[tokio::test]
async fn a_check_of_another_site_is_one_of_the_account() {
    let driver =
        Driver::new(|request| (request["op"] == "navigate").then(|| refusal("other_site")));
    let mut browser = browser(&driver).await;
    let error = browser.navigate(PROFILE_URL).await.unwrap_err();
    assert_eq!(error.kind, Kind::Restriction);
    assert_eq!(driver.count_op("navigate"), 1);
}

#[tokio::test]
async fn a_list_that_gave_way_to_a_check_says_so() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            let mut page = status("/challenge/action/");
            page["state"] = json!("challenge");
            return Some(Reply::json(page));
        }
        (script == grid_script).then(|| Reply::json(json!({"kind":"wrong_page"})))
    });
    let mut browser = browser(&driver).await;
    assert_eq!(browser.grid().await.err().unwrap().kind, Kind::Restriction);
}

#[tokio::test]
async fn a_page_in_a_language_that_is_not_read_ends_the_requests_at_once() {
    let driver = Driver::new(|request| {
        (request["args"]["script"] == *scripts::STATUS).then(|| {
            let mut page = status("/fixture_profile/");
            page["state"] = json!("language");
            page["reason"] = json!("page_language");
            Reply::json(page)
        })
    });
    let mut browser = browser(&driver).await;
    let error = browser.navigate(PROFILE_URL).await.unwrap_err();
    assert_eq!(error.kind, Kind::PageLanguage);
    assert_eq!(error.situation(), Situation::PageLanguage);
    assert_eq!(driver.count_op("navigate"), 1);
}
