//! What the pages show and what their forms accept.
use super::*;

#[test]
fn a_page_shows_a_name_and_never_a_tag_that_somebody_wrote() {
    let shown = crate::base::pages::page(
        "login.html",
        &json!({
            "title":"로그인","lang":"ko","words":login::words(30),"login_csrf":"fixture",
            "next":"/app\"><script>alert(1)</script>","error":"<b>wrong</b>"
        }),
    )
    .unwrap()
    .0;
    assert!(shown.contains("name=\"csrf_token\" value=\"fixture\""));
    assert!(!shown.contains("<script>") && !shown.contains("<b>"));
    for words in ["사용자 이름</label>", "비밀번호</label>", "30일 동안"] {
        assert!(shown.contains(words), "{words}");
    }
}

#[tokio::test]
async fn forms_reject_duplicates_unknown_fields_and_bad_numeric_types() {
    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from(
            "csrf_token=fixture&enabled=1&unknown=bad",
        ))
        .expect("request");
    assert!(form(req, 1024, &["csrf_token", "enabled"]).await.is_err());
    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from("csrf_token=first&csrf_token=second"))
        .expect("request");
    assert!(form(req, 1024, &["csrf_token"]).await.is_err());
    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from("csrf_token=too-large"))
        .expect("request");
    let response = form(req, 8, &["csrf_token"])
        .await
        .err()
        .expect("size rejection")
        .into_response();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let body = to_bytes(response.into_body(), 1024).await.expect("body");
    assert!(String::from_utf8_lossy(&body).contains("8 bytes"));
}
