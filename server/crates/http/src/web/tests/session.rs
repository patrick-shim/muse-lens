//! Who gets in, and how often one may try.
use super::*;

#[tokio::test]
async fn compact_routes_require_admin() {
    use muselens_postgres as pg;
    use tower::ServiceExt;
    let pool = sqlx::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
    pool.close().await;
    let profiles = Arc::new(pg::profiles::directory::ProfileRepository::new(
        pool.clone(),
    ));
    let state = WebState {
        photos: Arc::new(CatalogProbe),
        profiles,
        configurations: Arc::new(pg::profiles::configurations::ConfigurationRepository::new(
            pool.clone(),
        )),
        agents: Arc::new(pg::computers::agents::AgentAdministrationRepository::new(
            pool.clone(),
        )),
        archives: Arc::new(pg::archive::archives::ArchiveRegistryRepository::new(
            pool.clone(),
        )),
        administration: Arc::new(
            pg::screens::administration::AdministrationReadRepository::new(pool.clone()),
        ),
        jobs: Arc::new(pg::collection::jobs::JobAdministrationRepository::new(pool)),
        templates: Arc::new(templates().unwrap()),
        max_json_bytes: 4096,
        sign_in: Arc::new(sign_in(Arc::new(SessionProbe::of("test")), "test")),
        addresses: Addresses {
            home: "https://example.invalid".into(),
            outside: None,
        },
    };
    let app = router(state);
    for (method, path, expected) in [
        ("GET", "/photos", StatusCode::SEE_OTHER),
        ("POST", "/profiles/1/archive", StatusCode::SEE_OTHER),
        ("GET", "/jobs", StatusCode::SEE_OTHER),
        ("POST", "/jobs/queue-cancel/confirm", StatusCode::SEE_OTHER),
        (
            "POST",
            "/jobs/00000000-0000-4000-8000-000000000001/cancel",
            StatusCode::SEE_OTHER,
        ),
        ("POST", "/jobs/queue-cancel", StatusCode::SEE_OTHER),
        ("GET", "/configuration", StatusCode::SEE_OTHER),
        ("POST", "/configuration", StatusCode::SEE_OTHER),
        ("POST", "/configuration/1/activate", StatusCode::SEE_OTHER),
        ("GET", "/clients", StatusCode::SEE_OTHER),
        ("POST", "/clients/enrollment", StatusCode::SEE_OTHER),
        (
            "POST",
            "/clients/00000000-0000-4000-8000-000000000001/revoke",
            StatusCode::SEE_OTHER,
        ),
        ("GET", "/storage", StatusCode::SEE_OTHER),
        ("POST", "/storage", StatusCode::SEE_OTHER),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(req).await.unwrap().status(), expected);
    }
    for (uri, ids) in [
        ("/photos", (2..=51).rev().collect::<Vec<_>>()),
        ("/photos?before=2", vec![1]),
    ] {
        let req = Request::builder()
            .uri(uri)
            .header(header::COOKIE, format!("{SESSION_COOKIE}=fixture"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        let actual = html
            .split("<bdi>사진-")
            .skip(1)
            .map(|s| {
                s.split_once(".jpg</bdi>")
                    .unwrap()
                    .0
                    .parse::<i64>()
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, ids);
        assert_eq!(html.contains("href=\"/photos?before=2\""), uri == "/photos");
    }
    // A program gets the same facts as data, without the token of the forms.
    let req = Request::builder()
        .uri("/photos?before=2")
        .header(header::COOKIE, format!("{SESSION_COOKIE}=fixture"))
        .header(header::ACCEPT, "application/json")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let facts: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(facts["page"]["photos"][0]["file_id"], 1);
    assert_eq!(facts.get("csrf"), None);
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
