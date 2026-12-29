//! Looking again whether the page still shows the same photo.
use super::*;

pub(super) async fn revalidate(
    browser: &mut Browser,
    shortcode: &str,
    expected: &Media,
) -> Result<Media> {
    revalidate_slide(browser, shortcode, expected, false).await
}
pub(super) async fn revalidate_slide(
    browser: &mut Browser,
    shortcode: &str,
    expected: &Media,
    next_may_appear: bool,
) -> Result<Media> {
    let actual = match browser.media(shortcode, None).await {
        Ok(actual) => actual,
        Err(error) => {
            browser.pipe.trace("carousel","fail","warning",json!({"shortcode":shortcode}),json!({"phase":"carousel_revalidation","reason":"carousel_revalidation","kind":crate::base::trace::kind(error.kind)}),None);
            let _ = browser
                .pipe
                .event(
                    "Post browser failure: carousel_revalidation_readiness.",
                    true,
                )
                .await;
            return Err(error);
        }
    };
    let mut facts =
        super::super::signature::signature_diagnostics(&expected.signature, &actual.signature);
    facts.extend([
        ("phase".into(), json!("carousel_revalidation")),
        ("kind".into(), json!(actual.kind)),
        ("next".into(), json!(actual.next)),
        (
            "signature_equal".into(),
            json!(super::super::signature::equivalent(
                &actual.signature,
                &expected.signature
            )),
        ),
        (
            "raw_signature_equal".into(),
            json!(actual.signature == expected.signature),
        ),
    ]);
    browser.pipe.trace(
        "carousel",
        "observe",
        "info",
        json!({"shortcode":shortcode}),
        Value::Object(facts),
        None,
    );
    let next_matches = actual.next == expected.next || (next_may_appear && actual.next);
    let same_identity = super::super::signature::equivalent(&actual.signature, &expected.signature);
    if actual.kind != expected.kind || !next_matches || !same_identity {
        let reason = if actual.kind != expected.kind {
            "kind_changed"
        } else if !next_matches {
            "next_control_changed"
        } else {
            "identity_changed"
        };
        browser.pipe.trace(
            "carousel",
            "fail",
            "warning",
            json!({"shortcode":shortcode}),
            json!({"phase":"carousel_revalidation","reason":reason}),
            None,
        );
        let _ = browser
            .pipe
            .event(
                &format!("Post browser failure: carousel_revalidation; reason={reason}."),
                true,
            )
            .await;
        return Err(Error::new(Kind::Media).at_local_operation(LocalOperation::MediaObservation));
    }
    Ok(actual)
}
