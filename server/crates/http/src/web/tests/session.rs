//! Who gets in, and how often one may try.
use super::*;

#[tokio::test]
async fn the_first_address_and_a_session_that_holds_lead_to_the_screens() {
    use tower::ServiceExt;
    let app = router(WebState {
        templates: Arc::new(templates().unwrap()),
        max_json_bytes: 4096,
        sign_in: Arc::new(sign_in(Arc::new(SessionProbe::of("test")), "test")),
        addresses: Addresses {
            home: "https://example.invalid".into(),
            outside: None,
            all_outside: false,
        },
    });
    for (method, path, session, status, leads) in [
        ("GET", "/", false, 303, Some("/app")),
        ("GET", "/login", true, 303, Some("/app")),
        (
            "GET",
            "/login?next=/app/gallery",
            true,
            303,
            Some("/app/gallery"),
        ),
        ("GET", "/login", false, 200, None),
        ("POST", "/logout", false, 303, Some("/login")),
        // The pages of before.
        ("GET", "/jobs", false, 303, Some("/app/collections")),
        (
            "GET",
            "/configuration",
            true,
            303,
            Some("/app/settings?view=range"),
        ),
        ("POST", "/profiles/delete", true, 404, None),
    ] {
        let mut request = Request::builder().method(method).uri(path);
        if session {
            request = request.header(header::COOKIE, format!("{SESSION_COOKIE}=fixture"));
        }
        let request = request.body(axum::body::Body::empty()).unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status().as_u16(), status, "{method} {path}");
        let location = reply.headers().get(header::LOCATION);
        assert_eq!(location.map(|to| to.to_str().unwrap()), leads, "{path}");
    }
}

#[test]
fn signing_in_leads_back_only_to_a_screen_of_this_program() {
    assert_eq!(return_to(Some("/app/profiles")), Some("/app/profiles"));
    assert_eq!(return_to(Some("/app/gallery")), Some("/app/gallery"));
    assert_eq!(return_to(Some("/app/cleanup")), Some("/app/cleanup"));
    let shown = "/app/gallery?view=all&folder=%EB%8D%B0%EB%AA%A8+1&photo=12";
    assert_eq!(return_to(Some(shown)), Some(shown));
    for other in [
        None,
        Some("/"),
        Some("//evil.invalid"),
        Some("https://evil.invalid/app"),
        Some("/app/../jobs"),
        Some("/jobs?next=/app"),
        Some("/app/gallery?q=a\r\nSet-Cookie: b"),
        Some("/app/gallery?q=\"><script>"),
    ] {
        assert_eq!(return_to(other), None, "{other:?}");
    }
}

#[test]
fn secure_session_cookie_is_host_only_and_expires_explicitly() {
    let mut r = StatusCode::OK.into_response();
    set_cookie(
        &mut r,
        SESSION_COOKIE,
        "synthetic-token",
        "/",
        2_592_000,
        true,
    )
    .expect("cookie");
    let h = r.headers()[header::SET_COOKIE].to_str().expect("header");
    for required in [
        "HttpOnly",
        "SameSite=Strict",
        "Secure",
        "Path=/",
        "Max-Age=2592000",
    ] {
        assert!(h.contains(required));
    }
    assert!(!h.contains("Domain="));
}
