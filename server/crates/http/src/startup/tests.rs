use super::*;

#[tokio::test]
async fn a_changed_waiting_page_keeps_the_limit_on_sign_in_attempts() {
    use axum::{body::Body, http::header};
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let secret = |name: &str, value: &str| {
        let path = directory.path().join(name);
        std::fs::write(&path, value).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path.to_string_lossy().into_owned()
    };
    let settings = ProfileProcessSettings::from_map(&BTreeMap::from([
        ("MUSELENS_POSTGRES_HOST".into(), "postgres".into()),
        ("MUSELENS_POSTGRES_DATABASE".into(), "muselens_test".into()),
        (
            "MUSELENS_BASE_URL".into(),
            "http://192.168.0.10:8081".into(),
        ),
        (
            "MUSELENS_ADMIN_PUBLIC_URL".into(),
            "https://photos.example.com".into(),
        ),
        ("MUSELENS_ADMIN_USERNAME".into(), "admin".into()),
        (
            "MUSELENS_DATABASE_DSN_FILE".into(),
            "/nonexistent/muselens-test-dsn".into(),
        ),
        (
            "MUSELENS_ADMIN_PASSWORD_FILE".into(),
            secret("password", "fixture-admin-secret"),
        ),
        (
            "MUSELENS_SESSION_SECRET_FILE".into(),
            secret("session", &"s".repeat(32)),
        ),
        ("MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT".into(), "2".into()),
    ]))
    .unwrap();
    let outside =
        boundary::authority(&url::Url::parse(&settings.admin_public_url).unwrap()).unwrap();
    let setup =
        database_setup(&settings, Arc::new(AdminPassword::read(&settings).unwrap())).unwrap();
    let post = |router: axum::Router| {
        let outside = outside.clone();
        let origin = settings.admin_public_url.clone();
        async move {
            let page = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/storage/database")
                        .header(header::HOST, &outside)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let cookie = page.headers()[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned();
            let token = cookie.split_once('=').unwrap().1;
            router
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/storage/database")
                        .header(header::HOST, &outside)
                        .header(header::ORIGIN, origin)
                        .header(header::COOKIE, &cookie)
                        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                        .body(Body::from(format!(
                            "csrf_token={token}&action=authorize&username=x&password=wrong"
                        )))
                        .unwrap(),
                )
                .await
                .unwrap()
                .status()
        }
    };
    let first = waiting_administration(
        &settings,
        setup.clone(),
        &Error::unavailable("First reason."),
    )
    .unwrap();
    post(first.clone()).await;
    post(first).await;
    let second =
        waiting_administration(&settings, setup, &Error::unavailable("Second reason.")).unwrap();
    assert_eq!(post(second).await, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn unavailable_administration_exposes_only_safe_recovery_gets() {
    use axum::{
        body::{Body, to_bytes},
        http::Method,
    };
    let router =
        unavailable_administration_routes(&Error::unavailable("The database is <unreachable>."));
    for (method, path, status) in [
        (Method::GET, "/login", StatusCode::SERVICE_UNAVAILABLE),
        (Method::GET, "/readyz", StatusCode::SERVICE_UNAVAILABLE),
        (Method::GET, "/healthz", StatusCode::SERVICE_UNAVAILABLE),
        (Method::POST, "/login", StatusCode::METHOD_NOT_ALLOWED),
        (Method::POST, "/profiles", StatusCode::METHOD_NOT_ALLOWED),
        (
            Method::POST,
            "/unknown/private-value",
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (Method::DELETE, "/storage", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        let body = String::from_utf8(
            to_bytes(response.into_body(), 65536)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!body.contains("private-value"));
        if path == "/login" && status == StatusCode::SERVICE_UNAVAILABLE {
            assert!(body.contains("&lt;unreachable&gt;"));
            assert!(body.contains("href=\"/storage/database\""));
            assert!(!body.contains("<form"));
        }
    }
}

async fn answer(router: &axum::Router, path: &str) -> (StatusCode, String) {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .body(axum::body::Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .expect("body");
    (status, String::from_utf8(body.to_vec()).expect("text"))
}

#[tokio::test]
async fn a_late_dependency_leads_to_ready_without_a_restart() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // 0: database down, 1: database up but the schema differs, 2: ready.
    let state = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&state);
    let service = recovering(
        move || {
            let state = seen.load(Ordering::SeqCst);
            async move {
                match state {
                    0 => Err(Error::unavailable("The database is unreachable.")),
                    1 => Err(Error::conflict("The database schema differs.")),
                    _ => Ok(axum::Router::new().route("/readyz", get(|| async { "ready" }))),
                }
            }
        },
        |reason| Ok(unavailable_administration_routes(reason)),
        Backoff::new(Duration::from_millis(5), Duration::from_millis(20)),
    )
    .await
    .expect("service");
    let (status, body) = answer(&service.router, "/readyz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("The database is unreachable."));
    for (next, expected) in [(1, "The database schema differs."), (2, "ready")] {
        state.store(next, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(5), async {
            while !answer(&service.router, "/readyz")
                .await
                .1
                .contains(expected)
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("recovered");
    }
    assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
    // Once composed, the application is kept and nothing composes again.
    state.store(0, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
    service.recovery.expect("recovery task").abort();
}

#[tokio::test]
async fn an_available_dependency_needs_no_recovery() {
    let service = recovering(
        || async { Ok(axum::Router::new().route("/readyz", get(|| async { "ready" }))) },
        |reason| Ok(unavailable_administration_routes(reason)),
        Backoff::new(Duration::from_secs(1), Duration::from_secs(1)),
    )
    .await
    .expect("service");
    assert!(service.recovery.is_none());
    assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
}

async fn health_response_for(
    origin: &str,
    expected_authority: &str,
    fragments: Vec<&'static [u8]>,
) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("owned listener");
    let port = listener.local_addr().expect("owned address").port();
    let expected = format!("Host: {expected_authority}\r\n");
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("owned request");
        stream.set_nodelay(true).expect("owned socket");
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            assert!(request.len() < 4096);
            request.push(stream.read_u8().await.expect("health request byte"));
        }
        assert!(request.starts_with(b"GET /readyz HTTP/1.1\r\n"));
        assert!(
            request
                .windows(expected.len())
                .any(|part| part == expected.as_bytes())
        );
        for fragment in fragments {
            stream.write_all(fragment).await.expect("owned response");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let result = healthcheck("127.0.0.1", port, origin).await;
    server.await.expect("health server joined");
    result
}
async fn health_response(fragments: Vec<&'static [u8]>) -> Result<()> {
    health_response_for(
        "http://fixture.invalid:8081",
        "fixture.invalid:8081",
        fragments,
    )
    .await
}

#[tokio::test]
async fn health_reads_a_complete_status_across_transport_fragments() {
    assert!(
        health_response(vec![b"HTTP/1.", b"1 2", b"00 OK\r", b"\n"])
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn incomplete_overlong_and_unsuccessful_health_responses_fail() {
    for fragments in [
        vec![&b"HTTP/1.1 200"[..]],
        vec![&b"HTTP/1.1 503 Unavailable\r\n"[..]],
        vec![&b"HTTP/1.1 200 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n"[..]],
    ] {
        assert!(health_response(fragments).await.is_err());
    }
}

#[tokio::test]
async fn healthcheck_writes_a_bracketed_ipv6_authority() {
    assert!(
        health_response_for(
            "http://[::1]:8081",
            "[::1]:8081",
            vec![b"HTTP/1.1 200 OK\r\n"],
        )
        .await
        .is_ok()
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_process_inputs_fail_boundedly_only_when_relevant() {
    use std::os::unix::ffi::OsStringExt;

    let unrelated = OsString::from_vec(b"UNRELATED_\xff".to_vec());
    let environment = muselens_environment([
        (unrelated, OsString::from("ignored")),
        (OsString::from("MUSELENS_LOG_LEVEL"), OsString::from("info")),
    ])
    .expect("unrelated non-UTF8 environment name is ignored");
    assert_eq!(
        environment.get("MUSELENS_LOG_LEVEL").map(String::as_str),
        Some("info")
    );

    let invalid_name = OsString::from_vec(b"MUSELENS_\xff".to_vec());
    assert!(muselens_environment([(invalid_name, OsString::from("value"))]).is_err());
    let invalid_value = OsString::from_vec(b"value\xff".to_vec());
    assert!(
        muselens_environment([(OsString::from("MUSELENS_LOG_LEVEL"), invalid_value,)]).is_err()
    );
    assert!(command_arguments([OsString::from_vec(b"--healthcheck\xff".to_vec())]).is_err());
}
