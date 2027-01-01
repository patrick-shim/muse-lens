//! Whose an open post is, and what follows from it.
use super::*;

const TARGET: &str = "https://www.instagram.com/p/Target/";

/// The page of a post whose photo proves nobody. `word` is what it says of the author.
fn page(media: Value, word: &'static str) -> Driver {
    let mut path = "/fixture_profile/".to_owned();
    Driver::new(move |request| {
        if request["op"] == "navigate" {
            let url = request["args"]["url"].as_str().unwrap();
            path = url
                .trim_start_matches("https://www.instagram.com")
                .to_owned();
            return Some(Reply::text("started"));
        }
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status(&path)))
        } else if script == scripts::worklist_media(PROFILE, "Target").unwrap() {
            Some(Reply::json(media.clone()))
        } else if script == scripts::ownership_check(PROFILE, "Target").unwrap() {
            assert_eq!(path, "/p/Target/");
            assert_eq!(request["args"]["ownership_document"]["url"], TARGET);
            Some(Reply::text(word))
        } else if script == scripts::membership_check(PROFILE, "Target").unwrap() {
            Some(Reply::text("membership_unverified"))
        } else if script == scripts::grid(PROFILE).unwrap() {
            Some(Reply::json(grid(0.0)))
        } else if script == scripts::anchor(PROFILE, "Target", false).unwrap() {
            Some(Reply::text("found"))
        } else if script == scripts::anchor(PROFILE, "Target", true).unwrap() {
            path = "/p/Target/".to_owned();
            Some(Reply::text("clicked"))
        } else if script == scripts::publication(PROFILE, "Target", true).unwrap() {
            Some(Reply::json(json!({"kind":"wrong_owner"})))
        } else {
            None
        }
    })
}
async fn opened(driver: &Driver) -> Browser {
    Browser::begin(driver.pipe.clone(), settings(), Cancellation::default())
        .await
        .unwrap()
}
fn target() -> workflow::WorklistPost<'static> {
    workflow::WorklistPost::fixture("Target", PROFILE)
}

#[tokio::test]
async fn a_post_of_somebody_else_is_left_without_a_look_into_the_list() {
    for media in [
        json!({"kind":"loading","reason":"missing_post_owner"}),
        json!({"kind":"loading","reason":"native_media_unavailable",
            "diagnostic":{"stage":"active_scope","reason":"owner_conflict"}}),
        owned_worklist_media("somebody_else"),
    ] {
        for (word, named) in [("other_author", false), ("co_author", true)] {
            let driver = page(media.clone(), word);
            let mut browser = opened(&driver).await;
            let error = browser.open_worklist_post(target()).await.unwrap_err();
            assert!(error.is_other_author(), "{word}");
            assert_eq!(error.names_the_profile(), named);
            assert_eq!(browser.proven_shortcode(), None);
            assert!(!browser.needed_the_list("Target"));
            assert_eq!(driver.count_op("navigate"), 1);
            assert_eq!(driver.count_op("reload"), 0);
            assert_eq!(driver.count_script(&scripts::grid(PROFILE).unwrap()), 0);
            browser.close().await.unwrap();
        }
    }
}

#[tokio::test]
async fn a_post_whose_author_is_not_read_is_looked_for_in_the_list_as_before() {
    for word in [
        "unavailable",
        "owned",
        "wrong_page",
        "ownership_document_unavailable",
    ] {
        let driver = page(
            json!({"kind":"loading","reason":"missing_post_owner"}),
            word,
        );
        let mut browser = opened(&driver).await;
        let entry = browser.open_worklist_post(target()).await.unwrap();
        assert_eq!(entry, PostEntry::ProfileLink, "{word}");
        // The page that the link opened names another author and proves nothing either.
        let error = browser.publication("Target").await.unwrap_err();
        assert!(error.kind == Kind::Publication && !error.is_other_author());
        assert!(workflow::recoverable(&error).is_some());
        assert!(
            driver.count_script(&scripts::ownership_check(PROFILE, "Target").unwrap()) > 2,
            "the page is read until its time is over"
        );
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn a_post_that_the_list_led_to_may_be_of_somebody_else_as_well() {
    let driver = page(Value::Null, "other_author");
    let mut browser = opened(&driver).await;
    browser.open_post("Target").await.unwrap();
    let error = browser.publication("Target").await.unwrap_err();
    assert!(error.is_other_author());
    let check = scripts::ownership_check(PROFILE, "Target").unwrap();
    assert_eq!(driver.count_script(&check), 1);
    let requests = driver.requests.lock().unwrap().clone();
    let asked = requests.iter().find(|r| r["args"]["script"] == check);
    assert_eq!(
        asked.unwrap()["args"]["ownership_document"],
        json!({"url":TARGET,"profile":PROFILE,"entry":"profile_link"})
    );
    browser.close().await.unwrap();
}

#[tokio::test]
async fn a_page_that_asks_for_something_is_no_word_about_the_author() {
    for (word, kind) in [
        ("login", Kind::Login),
        ("challenge", Kind::Restriction),
        ("restricted", Kind::Restriction),
        ("unclear", Kind::RateLimited),
        ("owner_unverified", Kind::Protocol),
    ] {
        let driver = page(owned_worklist_media("somebody_else"), word);
        let mut browser = opened(&driver).await;
        let error = browser.open_worklist_post(target()).await.unwrap_err();
        assert!(error.kind == kind && !error.is_other_author(), "{word}");
        assert_eq!(driver.count_op("navigate"), 1);
        browser.close().await.unwrap();
    }
}
