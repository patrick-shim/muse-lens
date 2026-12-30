use super::*;
use axum::{body::Body, http::Request, routing::get};
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;
struct Probe(AtomicUsize);
#[async_trait::async_trait]
impl Readiness for Probe {
    async fn ready(&self) -> muselens_core::Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
fn policy(max_json_bytes: usize, max_upload_bytes: u64) -> Ingress {
    Ingress::new(
        "http://192.168.0.10:8081",
        None,
        max_json_bytes,
        max_upload_bytes,
        Duration::from_secs(1),
        Duration::from_secs(2),
    )
    .expect("policy")
}
#[tokio::test]
async fn ipv6_origins_use_bracketed_http_authorities() {
    let ingress = Ingress::new(
        "http://[::1]:8081",
        Some("https://[2001:db8::1]:8443"),
        1024,
        2048,
        Duration::from_secs(1),
        Duration::from_secs(2),
    )
    .expect("IPv6 ingress policy");
    assert!(ingress.authorities.contains("[::1]:8081"));
    assert!(ingress.authorities.contains("[2001:db8::1]:8443"));

    let probe = Arc::new(Probe(AtomicUsize::new(0)));
    let app = protect(health_routes(probe.clone()), ingress);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .header("host", "[::1]:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(probe.0.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn refusals_of_pages_are_data_for_a_program_and_pages_for_a_browser() {
    let refuse = || async { HttpError::protocol(StatusCode::CONFLICT, "changed", "Changed <b>") };
    let app = protect(
        Router::new().route("/jobs", get(refuse)),
        policy(1024, 2048),
    );
    for (accept, data) in [("application/json", true), ("text/html,*/*", false)] {
        let request = Request::builder()
            .uri("/jobs")
            .header("host", "192.168.0.10:8081")
            .header("accept", accept)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value = serde_json::from_slice::<serde_json::Value>(&body).ok();
        assert_eq!(value.is_some(), data, "{accept}");
        if let Some(value) = value {
            assert_eq!(value["code"], "changed");
            assert_eq!(value["retryable"], false);
        }
    }
}
#[tokio::test]
async fn host_guard_precedes_database_and_applies_to_health() {
    let probe = Arc::new(Probe(AtomicUsize::new(0)));
    let app = protect(health_routes(probe.clone()), policy(1024, 2048));
    let r = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .header("host", "attacker.invalid")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(r.status(), StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(r.headers()["referrer-policy"], "same-origin");
    assert_eq!(probe.0.load(Ordering::SeqCst), 0);
    let r = app
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .header("host", "192.168.0.10:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(probe.0.load(Ordering::SeqCst), 1);
    assert_eq!(r.headers()["cache-control"], "no-store");
    assert_eq!(r.headers()["x-frame-options"], "DENY");
    assert_eq!(r.headers()["referrer-policy"], "same-origin");
}
#[tokio::test]
async fn streamed_structured_limit_is_enforced_without_content_length() {
    let app = protect(
        Router::new().route(
            "/api/v1/test",
            axum::routing::post(|| async { "unexpected" }),
        ),
        policy(16, 2048),
    );
    let r = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/test")
                .header("host", "192.168.0.10:8081")
                .body(Body::from("x".repeat(17)))
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let request_id = r.headers()["x-request-id"].to_str().expect("request id");
    assert!(Uuid::parse_str(request_id).is_ok());
    let body = to_bytes(r.into_body(), 1024).await.expect("body");
    let text = String::from_utf8_lossy(&body);
    assert!(!text.contains("unexpected"));
    assert!(text.contains("16 bytes"));
}
#[tokio::test]
async fn malformed_path_rejections_do_not_echo_controlled_values() {
    let app = protect(
        Router::new().route(
            "/api/v1/test/{id}",
            get(|axum::extract::Path(_): axum::extract::Path<uuid::Uuid>| async { "ok" }),
        ),
        policy(1024, 2048),
    );
    let r = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/test/synthetic-private-marker")
                .header("host", "192.168.0.10:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let body = to_bytes(r.into_body(), 1024).await.expect("body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["code"], "invalid_request");
    assert!(!String::from_utf8_lossy(&body).contains("synthetic-private-marker"));
}
#[tokio::test]
async fn api_fallbacks_are_json_and_preserve_method_allowance() {
    let app = protect(
        Router::new()
            .route(
                "/api/v1/test",
                axum::routing::post(|| async { StatusCode::NO_CONTENT }),
            )
            .route(
                "/api/v1/bad-request",
                get(|| async { StatusCode::BAD_REQUEST }),
            )
            .route(
                "/api/v1/unprocessable",
                get(|| async { StatusCode::UNPROCESSABLE_ENTITY }),
            ),
        policy(1024, 2048),
    );
    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/synthetic-private-marker")
                .header("host", "192.168.0.10:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(missing.headers()[header::CONTENT_TYPE], "application/json");
    assert!(Uuid::parse_str(missing.headers()["x-request-id"].to_str().unwrap()).is_ok());
    let body = to_bytes(missing.into_body(), 1024).await.expect("body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["code"], "route_not_found");
    assert!(!String::from_utf8_lossy(&body).contains("synthetic-private-marker"));

    let method = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/test")
                .header("host", "192.168.0.10:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(method.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(method.headers().contains_key(header::ALLOW));
    assert_eq!(method.headers()[header::CONTENT_TYPE], "application/json");
    assert!(Uuid::parse_str(method.headers()["x-request-id"].to_str().unwrap()).is_ok());
    let body = to_bytes(method.into_body(), 1024).await.expect("body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["code"], "method_not_allowed");

    for (path, expected) in [
        ("/api/v1/bad-request", StatusCode::BAD_REQUEST),
        ("/api/v1/unprocessable", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("host", "192.168.0.10:8081")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("route");
        assert_eq!(response.status(), expected);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let body = to_bytes(response.into_body(), 1024).await.expect("body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
        assert_eq!(value["code"], "invalid_request");
    }
}
#[tokio::test]
async fn request_deadline_is_bounded_while_upload_uses_its_longer_deadline() {
    let app = protect(
        Router::new()
            .route(
                "/api/v1/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    StatusCode::NO_CONTENT
                }),
            )
            .route(
                "/api/v1/uploads/{id}/content",
                axum::routing::put(|| async {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    StatusCode::NO_CONTENT
                }),
            ),
        Ingress::new(
            "http://192.168.0.10:8081",
            None,
            1024,
            2048,
            Duration::from_millis(20),
            Duration::from_millis(200),
        )
        .expect("policy"),
    );
    let timeout = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/slow")
                .header("host", "192.168.0.10:8081")
                .header("x-request-id", "synthetic-private-marker")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(timeout.status(), StatusCode::GATEWAY_TIMEOUT);
    let generated = timeout.headers()["x-request-id"]
        .to_str()
        .expect("request id");
    assert_ne!(generated, "synthetic-private-marker");
    assert!(Uuid::parse_str(generated).is_ok());
    let body = to_bytes(timeout.into_body(), 1024).await.expect("body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["code"], "request_timeout");
    let number = Uuid::new_v4().to_string();
    let numbered = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/slow")
                .header("host", "192.168.0.10:8081")
                .header("x-request-id", &number)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(numbered.headers()["x-request-id"], number.as_str());

    let upload = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/v1/uploads/{}/content", Uuid::new_v4()))
                .header("host", "192.168.0.10:8081")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(upload.status(), StatusCode::NO_CONTENT);
}
#[test]
fn request_completion_severity_bounds_health_noise_and_elevates_failures() {
    assert_eq!(
        completion_level("/healthz", StatusCode::OK, false),
        CompletionLevel::Debug
    );
    assert_eq!(
        completion_level("/readyz", StatusCode::OK, false),
        CompletionLevel::Debug
    );
    assert_eq!(
        completion_level("/api/v1/jobs/claim", StatusCode::OK, false),
        CompletionLevel::Info
    );
    assert_eq!(
        completion_level("/healthz", StatusCode::OK, true),
        CompletionLevel::Warn
    );
    assert_eq!(
        completion_level("/readyz", StatusCode::SERVICE_UNAVAILABLE, false),
        CompletionLevel::Warn
    );
}
#[test]
fn upload_deadline_applies_only_to_the_canonical_upload_route_shape() {
    let id = Uuid::new_v4();
    assert!(is_upload_content(
        &axum::http::Method::PUT,
        &format!("/api/v1/uploads/{id}/content")
    ));
    for (method, path) in [
        (
            axum::http::Method::POST,
            format!("/api/v1/uploads/{id}/content"),
        ),
        (
            axum::http::Method::PUT,
            "/api/v1/uploads/not-a-uuid/content".into(),
        ),
        (
            axum::http::Method::PUT,
            format!("/api/v1/uploads/{id}/nested/content"),
        ),
    ] {
        assert!(!is_upload_content(&method, &path));
    }
}

#[tokio::test]
async fn the_files_of_the_screens_are_kept_and_nothing_else_is() {
    let app = protect(
        Router::new()
            .route("/app", get(|| async { "page" }))
            .route("/app/assets/app.js", get(|| async { "code" })),
        policy(1024, 2048),
    );
    for (path, caching) in [
        ("/app", "no-store"),
        ("/app/assets/app.js", "public, max-age=31536000, immutable"),
        ("/app/assets/missing.js", "no-store"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("host", "192.168.0.10:8081")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("route");
        assert_eq!(response.headers()["cache-control"], caching, "{path}");
        assert!(
            response.headers()["content-security-policy"]
                .to_str()
                .expect("text")
                .contains("font-src 'self'")
        );
    }
}

#[tokio::test]
async fn web_v1_refusals_stay_data() {
    let app = protect(
        Router::new().route("/web/v1/profiles", get(|| async { "ok" })),
        policy(1024, 2048),
    );
    for (method, path, status) in [
        ("GET", "/web/v1/missing", 404),
        ("DELETE", "/web/v1/profiles", 405),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("host", "192.168.0.10:8081")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("route");
        assert_eq!(response.status().as_u16(), status);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        let body: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(body["retryable"], false, "{body}");
    }
}

#[tokio::test]
async fn an_outage_is_worth_another_try_and_app_answers_keep_their_fields() {
    let app = protect(
        Router::new().fallback(|| async {
            HttpError::protocol(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                "Away.",
            )
        }),
        policy(1024, 2048),
    );
    for (path, retryable) in [
        ("/web/v1/progress", json!(true)),
        ("/api/v1/jobs", serde_json::Value::Null),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("host", "192.168.0.10:8081")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("route");
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        let body: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(body["retryable"], retryable, "{body}");
    }
}

/// A proxy that is still sending would report a broken connection instead of the answer.
#[tokio::test]
async fn a_large_form_of_an_ended_session_is_read_before_it_is_sent_to_sign_in() {
    let read = Arc::new(AtomicUsize::new(0));
    let counted = read.clone();
    let chunks = futures_util::stream::iter((0..64).map(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok::<_, std::convert::Infallible>(vec![b'a'; 1024])
    }));
    let app = protect(Router::new(), policy(1024 * 1024, 2048));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/configurations")
                .header("host", "192.168.0.10:8081")
                .header("content-length", 64 * 1024)
                .body(Body::from_stream(chunks))
                .expect("request"),
        )
        .await
        .expect("route");
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(read.load(Ordering::SeqCst), 64);
}

/// The recorded input of RUSTSEC-2026-0650: every layer is an object under the
/// private raw-value key whose string is parsed again with a fresh depth budget.
fn self_nesting_document(target: usize) -> String {
    let mut document = "null".to_owned();
    loop {
        let text = document.replace('\\', "\\u005c").replace('"', "\\u0022");
        let next = format!(
            "{}{{\"$serde_json::private::RawValue\":\"{text}\"}}{}",
            "[".repeat(120),
            "]".repeat(120)
        );
        if next.len() > target {
            return document;
        }
        document = next;
    }
}

#[tokio::test]
async fn self_nesting_json_is_refused_and_the_next_request_works() {
    use muselens_core::contracts::{Validate, agents::EnrollmentRequest};
    let app = protect(
        Router::new().route(
            "/api/v1/test",
            axum::routing::post(|body: axum::body::Bytes| async move {
                match EnrollmentRequest::decode_json(&body) {
                    Ok(_) => StatusCode::OK,
                    Err(_) => StatusCode::UNPROCESSABLE_ENTITY,
                }
            }),
        ),
        policy(1_048_576, 2048),
    );
    let document = self_nesting_document(85 * 1024);
    assert!(document.len() > 70 * 1024, "{}", document.len());
    // With a credential the bytes reach the parser; the parser itself must refuse them.
    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/test")
                    .header("host", "192.168.0.10:8081")
                    .header("authorization", "Bearer synthetic")
                    .body(Body::from(document.clone()))
                    .expect("request"),
            )
            .await
            .expect("route");
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn bodies_sent_before_sign_in_are_small() {
    let accept = || axum::routing::post(|| async { StatusCode::NO_CONTENT });
    let app = protect(
        Router::new()
            .route("/api/v1/agents/enroll", accept())
            .route("/api/v1/jobs/claim", accept())
            .route("/login", accept())
            .route("/profiles", accept())
            .route("/storage/database", accept())
            .route("/web/v1/profiles", accept()),
        policy(1_048_576, 2048),
    );
    let large = BEFORE_SIGN_IN_BYTES + 1;
    let authorization = Some(("authorization", "Bearer synthetic"));
    let cookie = Some(("cookie", "session=synthetic"));
    for (path, credential, size, expected) in [
        ("/api/v1/agents/enroll", None, large, 413),
        // Enrollment exchanges a code for a credential, so a header changes nothing.
        ("/api/v1/agents/enroll", authorization, large, 413),
        ("/api/v1/agents/enroll", None, BEFORE_SIGN_IN_BYTES, 204),
        ("/api/v1/jobs/claim", None, large, 413),
        ("/api/v1/jobs/claim", authorization, large, 204),
        // A cookie is no API credential.
        ("/api/v1/jobs/claim", cookie, large, 413),
        ("/login", None, large, 413),
        ("/login", cookie, large, 413),
        // A session that ended leaves no cookie. Its large form leads to sign-in.
        ("/profiles", None, large, 303),
        ("/profiles", cookie, large, 204),
        ("/web/v1/profiles", None, large, 401),
        ("/web/v1/profiles", cookie, large, 204),
        // Database setup signs the owner in with what is in the form.
        ("/storage/database", None, large, 413),
        ("/storage/database", cookie, large, 413),
    ] {
        for declared in [false, true] {
            let mut request = Request::builder()
                .method("POST")
                .uri(path)
                .header("host", "192.168.0.10:8081");
            if let Some((name, value)) = credential {
                request = request.header(name, value);
            }
            if declared {
                request = request.header("content-length", size);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::from("x".repeat(size))).expect("request"))
                .await
                .expect("route");
            assert_eq!(response.status().as_u16(), expected, "{path} {declared}");
            if expected == 303 {
                assert_eq!(response.headers()[header::LOCATION], "/login");
            }
            if expected == 401 {
                let body = to_bytes(response.into_body(), 1024).await.expect("body");
                let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON");
                assert_eq!(value["code"], "unauthorized");
            }
        }
    }
}

#[tokio::test]
async fn an_app_hears_why_and_what_to_do_beside_the_two_fields_it_always_read() {
    use muselens_core::base::refusals::{ANSWER, REASON, Refusal};
    let app = Router::new().route(
        "/api/v1/jobs/claim",
        axum::routing::post(|| async {
            HttpError::from(Error::refused(Refusal::PostClosed, "It ended."))
        }),
    );
    let app = protect(app, policy(1024, 2048));
    for (path, code, reason, answer) in [
        ("/api/v1/jobs/claim", "conflict", "post_closed", "leave_out"),
        (
            "/api/v1/none",
            "route_not_found",
            "route_unknown",
            "needs_owner",
        ),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header("host", "192.168.0.10:8081");
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.headers()[REASON], reason);
        assert_eq!(response.headers()[ANSWER], answer);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], code);
        assert_eq!(body.as_object().unwrap().len(), 2);
    }
}

#[test]
fn an_app_left_behind_can_still_update_itself_and_nothing_else() {
    let app = |number: Option<&str>| {
        let mut headers = HeaderMap::new();
        if let Some(number) = number {
            headers.insert(contract::HEADER, number.parse().unwrap());
        }
        headers
    };
    let server = |accepts_from| Contract {
        number: 5,
        accepts_from,
    };
    for path in [
        "/api/v1/captions/waiting",
        "/api/v1/profiles",
        "/api/v1/jobs/claim",
        "/api/v1/jobs/a/heartbeat",
    ] {
        assert!(left_behind(path, &app(None), server(2)), "{path}");
        assert!(left_behind(path, &app(Some("2")), server(3)), "{path}");
        assert!(!left_behind(path, &app(Some("3")), server(3)), "{path}");
        // An app that could go without encryption gets no work any more.
        for (number, behind) in [(None, true), (Some("1"), true), (Some("2"), false)] {
            let behind_now = left_behind(path, &app(number), Contract::SERVER);
            assert_eq!(behind_now, behind, "{path}");
        }
    }
    for path in [
        "/api/v1/server-key",
        "/api/v1/updates",
        "/api/v1/updates/5/MuseLens.dmg",
        "/api/v1/agents/a/heartbeat",
        "/api/v1/agents/a/profiles",
        "/api/v1/jobs/a/status",
        "/api/v1/connections",
        "/api/v1/logs",
        "/healthz",
        "/web/v1/photos",
    ] {
        assert!(!left_behind(path, &app(None), server(2)), "{path}");
        assert!(!left_behind(path, &app(None), Contract::SERVER), "{path}");
    }
}
#[tokio::test]
async fn the_log_names_the_field_that_a_refused_request_breaks() {
    use crate::web_v1::ApiError;
    use muselens_core::contracts::{Validate, jobs::JobReleaseRequest};
    let log = crate::base::test_log::LogLines::default();
    let _guard = tracing::subscriber::set_default(log.clone());
    let wrong = || {
        let sent = json!({"run_id":"private words"});
        JobReleaseRequest::decode(sent).err().unwrap()
    };
    let gone = || async { ApiError::from(Error::not_found("Nothing is there.")) };
    let named = || Error::conflict("The settings of @private words do not fit.");
    let app = protect(
        Router::new()
            .route(
                "/api/v1/test",
                get(move || async move { HttpError::from(wrong()) }),
            )
            // The screens and the profiles of the apps answer with this one.
            .route(
                "/web/v1/test",
                get(move || async move { ApiError::from(wrong()) }),
            )
            .route("/web/v1/gone", get(gone))
            .route(
                "/web/v1/named",
                get(move || async move { ApiError::from(named()) }),
            )
            .route(
                "/named",
                get(move || async move { HttpError::from(named()) }),
            ),
        policy(1024, 2048),
    );
    let misfit = Some("JobReleaseRequest.");
    for (path, told) in [
        ("/api/v1/test", Some(("request_invalid", misfit))),
        ("/web/v1/test", Some(("request_invalid", misfit))),
        ("/web/v1/gone", None),
        ("/web/v1/named", Some(("conflict", None))),
        ("/named", Some(("conflict", None))),
    ] {
        let request = Request::builder()
            .uri(path)
            .header("host", "192.168.0.10:8081")
            .header("accept", "application/json")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(!body.contains("JobReleaseRequest"));
        assert_eq!(body.contains("@private words"), path.ends_with("named"));
        let lines = log.take("http_request_refused");
        assert_eq!(lines.len(), usize::from(told.is_some()), "{path}");
        for (line, (reason, misfit)) in lines.iter().zip(told) {
            assert_eq!(line["error_type"], reason);
            let place = line
                .get("misfit")
                .map(|place| place.split_inclusive('.').next());
            assert_eq!(place, misfit.map(Some), "{line:?}");
            assert!(!format!("{line:?}").contains("private words"));
            // Only what an app is told, where no name stands.
            assert_eq!(line.contains_key("detail"), path.starts_with("/api/"));
        }
    }
}
#[test]
fn an_address_without_a_port_is_also_asked_with_encryption() {
    let names = |origin: &str| authorities(&url::Url::parse(origin).unwrap()).unwrap();
    assert_eq!(
        names("http://192.168.0.10"),
        ["192.168.0.10", "192.168.0.10:80"]
    );
    assert_eq!(names("http://192.168.0.10:8081"), ["192.168.0.10:8081"]);
    assert_eq!(names("https://photos.example.com"), ["photos.example.com"]);
}
