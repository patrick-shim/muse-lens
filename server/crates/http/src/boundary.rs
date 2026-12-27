//! Shared ingress boundary. Gateway establishes trusted forwarding; application uses exact Host.
use crate::{HttpError, HttpResult, routers::Routes};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{MatchedPath, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
};
use muselens_core::{Error, control::Readiness};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use uuid::Uuid;

pub(crate) fn authority(url: &url::Url) -> muselens_core::Result<String> {
    let host = match url
        .host()
        .ok_or_else(|| Error::invalid("The process origin hostname is missing."))?
    {
        url::Host::Domain(host) => host.to_owned(),
        url::Host::Ipv4(host) => host.to_string(),
        url::Host::Ipv6(host) => format!("[{host}]"),
    };
    Ok(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

#[derive(Clone)]
pub struct Ingress {
    authorities: BTreeSet<String>,
    pub max_json_bytes: usize,
    pub max_upload_bytes: u64,
    request_timeout: Duration,
    upload_timeout: Duration,
}
impl Ingress {
    pub fn new(
        private: &str,
        public: Option<&str>,
        max_json_bytes: usize,
        max_upload_bytes: u64,
        request_timeout: Duration,
        upload_timeout: Duration,
    ) -> muselens_core::Result<Self> {
        let mut authorities = BTreeSet::new();
        for origin in std::iter::once(private).chain(public) {
            let url = url::Url::parse(origin)
                .map_err(|_| Error::invalid("The ingress origin is invalid."))?;
            authorities.insert(authority(&url)?);
        }
        Ok(Self {
            authorities,
            max_json_bytes,
            max_upload_bytes,
            request_timeout,
            upload_timeout,
        })
    }
}
/// Largest body accepted from a caller who has shown no credential yet.
const BEFORE_SIGN_IN_BYTES: usize = 8 * 1024;
pub fn protect(router: Router, policy: Ingress) -> Router {
    router.layer(middleware::from_fn_with_state(policy, ingress))
}
#[derive(Debug, PartialEq, Eq)]
enum CompletionLevel {
    Debug,
    Info,
    Warn,
}
fn completion_level(route: &str, status: StatusCode, timed_out: bool) -> CompletionLevel {
    if status.is_server_error() || timed_out {
        CompletionLevel::Warn
    } else if status.is_success() && matches!(route, "/healthz" | "/readyz") {
        CompletionLevel::Debug
    } else {
        CompletionLevel::Info
    }
}
fn is_upload_content(method: &axum::http::Method, path: &str) -> bool {
    if method != axum::http::Method::PUT {
        return false;
    }
    path.strip_prefix("/api/v1/uploads/")
        .and_then(|path| path.strip_suffix("/content"))
        .filter(|id| !id.is_empty() && !id.contains('/'))
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
}
async fn ingress(State(policy): State<Ingress>, request: Request, next: Next) -> Response {
    let is_api = request.uri().path() == "/api" || request.uri().path().starts_with("/api/");
    let is_web = is_web_data(request.uri().path());
    let is_asset = request.uri().path().starts_with("/app/assets/");
    let as_data = !is_api && wants_data(request.headers());
    let is_data = is_api || is_web || as_data;
    let is_upload = is_upload_content(request.method(), request.uri().path());
    let method = request.method().clone();
    // MatchedPath is a route template. Never put the raw URI in operational logs because
    // path values may contain account, post, job or upload identities.
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| {
            if is_api {
                "unmatched_api_route".to_owned()
            } else {
                "unmatched_admin_route".to_owned()
            }
        });
    let correlation_id = Uuid::new_v4();
    let started = std::time::Instant::now();
    let deadline = if is_upload {
        policy.upload_timeout
    } else {
        policy.request_timeout
    };
    // The application deadline includes bounded ingress-body reading and the handler. Raw
    // uploads use their independently configured allowance while keeping the same cancellation.
    let result = tokio::time::timeout(deadline, async {
        match checked_request(&policy, request).await {
            Ok(request) => next.run(request).await,
            Err(error) => error.into_response(),
        }
    })
    .await;
    let timed_out = result.is_err();
    let mut response = match result {
        Ok(response) => response,
        Err(_) => HttpError::protocol(
            StatusCode::GATEWAY_TIMEOUT,
            "request_timeout",
            format!(
                "Request processing exceeded its configured deadline of {} seconds.",
                deadline.as_secs()
            ),
        )
        .into_response(),
    };
    if response.status().is_client_error() || response.status().is_server_error() {
        let is_json = response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|h| h.as_bytes().starts_with(b"application/json"));
        if !is_json && is_data && matches!(response.status().as_u16(), 400 | 404 | 405 | 422) {
            let status = response.status();
            let allow = response.headers().get(header::ALLOW).cloned();
            response = match status {
                StatusCode::NOT_FOUND => HttpError::protocol(
                    status,
                    "route_not_found",
                    "The requested API route does not exist.",
                ),
                StatusCode::METHOD_NOT_ALLOWED => HttpError::protocol(
                    status,
                    "method_not_allowed",
                    "The requested method is not allowed for this API route.",
                ),
                _ => HttpError::protocol(status, "invalid_request", "Request validation failed."),
            }
            .into_response();
            if let Some(allow) = allow {
                response.headers_mut().insert(header::ALLOW, allow);
            }
        } else if is_json && !is_data {
            let status = response.status();
            let (_, body) = response.into_parts();
            let message = to_bytes(body, 16_384)
                .await
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["message"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "The request could not be completed.".into());
            let safe = message
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;");
            response=(status,Html(format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Request not completed</title><link rel=\"stylesheet\" href=\"/static/style.css\"><main class=\"auth\"><h1>Request not completed</h1><p role=\"alert\">{safe}</p><a href=\"/\">Return to workspace</a></main></html>"))).into_response();
        }
    }
    if (is_web || as_data)
        && (response.status().is_client_error() || response.status().is_server_error())
    {
        response = with_retryable(response).await;
    }
    // The files of the screens are named after their content, so a phone keeps them.
    let caching = if is_asset && response.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "same-origin"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
        ("cache-control", caching),
        (
            "content-security-policy",
            "default-src 'none'; font-src 'self'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
    ] {
        response.headers_mut().insert(
            axum::http::header::HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
    let correlation_header = HeaderValue::from_str(&correlation_id.to_string()).ok();
    if let Some(value) = correlation_header.clone() {
        response.headers_mut().insert(
            axum::http::header::HeaderName::from_static("x-request-id"),
            value,
        );
    }
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let status = response.status();
    match completion_level(&route, status, timed_out) {
        CompletionLevel::Warn => tracing::warn!(
            code = "http_request_completed",
            correlation_id = %correlation_id,
            correlation_header_written = correlation_header.is_some(),
            method = %method,
            route = %route,
            status = status.as_u16(),
            elapsed_ms,
            timed_out
        ),
        CompletionLevel::Info => tracing::info!(
            code = "http_request_completed",
            correlation_id = %correlation_id,
            correlation_header_written = correlation_header.is_some(),
            method = %method,
            route = %route,
            status = status.as_u16(),
            elapsed_ms,
            timed_out
        ),
        CompletionLevel::Debug => tracing::debug!(
            code = "http_request_completed",
            correlation_id = %correlation_id,
            correlation_header_written = correlation_header.is_some(),
            method = %method,
            route = %route,
            status = status.as_u16(),
            elapsed_ms,
            timed_out
        ),
    }
    response
}
/// Failures that pass by themselves.
pub(crate) fn worth_another_try(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}
/// Every refusal the screens read says whether another attempt can help, including those
/// made before a route is reached. Answers to the apps keep the fields they know.
async fn with_retryable(response: Response) -> Response {
    let (mut parts, body) = response.into_parts();
    let data = to_bytes(body, 16_384).await.unwrap_or_default();
    let body = match serde_json::from_slice::<serde_json::Value>(&data) {
        Ok(serde_json::Value::Object(mut fields)) if !fields.contains_key("retryable") => {
            fields.insert("retryable".into(), worth_another_try(parts.status).into());
            parts.headers.remove(header::CONTENT_LENGTH);
            Body::from(serde_json::Value::Object(fields).to_string())
        }
        _ => Body::from(data),
    };
    Response::from_parts(parts, body)
}
/// Whether the caller is a program, such as the `muselens` command, that asks for the facts
/// of an administration page instead of the page. Browsers never ask for JSON alone.
pub(crate) fn wants_data(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .is_some_and(|value| value.as_bytes() == b"application/json")
}
/// Paths the screens read as data, so their refusals are never pages.
fn is_web_data(path: &str) -> bool {
    path.starts_with("/web/")
}
/// Why a body is refused. A session that ended leaves no cookie behind, so a large form
/// of an administration page leads to signing in instead of naming a limit.
fn too_large(request: &Request, limit: u64) -> HttpError {
    let path = request.uri().path();
    let signed_out = !request.headers().contains_key(header::COOKIE)
        && !path.starts_with("/api/")
        && path != "/login"
        && path != "/storage/database"
        && limit <= BEFORE_SIGN_IN_BYTES as u64;
    if signed_out && is_web_data(path) {
        HttpError::protocol(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in required.",
        )
    } else if signed_out {
        HttpError::redirect_login()
    } else {
        HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            format!("Request body exceeds the configured limit of {limit} bytes."),
        )
    }
}
/// A caller without a credential gets a small body: nothing large is needed to sign
/// in, and the two exchanges that create a credential stay small whatever they claim.
/// Whether the credential is valid is decided later by the handler.
fn structured_limit(policy: &Ingress, request: &Request) -> usize {
    let path = request.uri().path();
    let credential = if path.starts_with("/api/") {
        header::AUTHORIZATION
    } else {
        header::COOKIE
    };
    let signing_in = matches!(
        path,
        "/api/v1/agents/enroll" | "/login" | "/storage/database"
    );
    if signing_in || !request.headers().contains_key(credential) {
        policy.max_json_bytes.min(BEFORE_SIGN_IN_BYTES)
    } else {
        policy.max_json_bytes
    }
}
async fn checked_request(policy: &Ingress, request: Request) -> HttpResult<Request> {
    let mut hosts = request.headers().get_all(header::HOST).iter();
    let host = hosts.next().and_then(|h| h.to_str().ok()).ok_or_else(|| {
        HttpError::protocol(
            StatusCode::MISDIRECTED_REQUEST,
            "invalid_host",
            "Request host is not allowed.",
        )
    })?;
    if hosts.next().is_some() || !policy.authorities.contains(host) {
        return Err(HttpError::protocol(
            StatusCode::MISDIRECTED_REQUEST,
            "invalid_host",
            "Request host is not allowed.",
        ));
    }
    let raw = is_upload_content(request.method(), request.uri().path());
    let structured = structured_limit(policy, &request);
    if let Some(length) = request.headers().get(header::CONTENT_LENGTH) {
        let mut all = request.headers().get_all(header::CONTENT_LENGTH).iter();
        all.next();
        let length = length
            .to_str()
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|_| all.next().is_none())
            .ok_or_else(|| {
                HttpError::protocol(
                    StatusCode::BAD_REQUEST,
                    "invalid_content_length",
                    "Content-Length is invalid.",
                )
            })?;
        let limit = if raw {
            policy.max_upload_bytes
        } else {
            structured as u64
        };
        if length > limit {
            let refusal = too_large(&request, limit);
            // Sent to sign in: take what the proxy is still sending, within the ordinary
            // limit, so that it gets this answer and not a broken connection.
            if matches!(
                refusal.status,
                StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED
            ) {
                let _ = to_bytes(request.into_body(), policy.max_json_bytes).await;
            }
            return Err(refusal);
        }
    }
    if raw {
        return Ok(request);
    }
    let refusal = too_large(&request, structured as u64);
    let (parts, body) = request.into_parts();
    let data = to_bytes(body, structured).await.map_err(|_| refusal)?;
    Ok(Request::from_parts(parts, Body::from(data)))
}
#[derive(Clone)]
pub(crate) struct Health {
    readiness: Arc<dyn Readiness>,
}
pub fn health_routes(readiness: Arc<dyn Readiness>) -> Router {
    probes().with_state(Health { readiness })
}
pub(crate) fn probes() -> Routes<Health> {
    Routes::new().get("/healthz", health).get("/readyz", ready)
}
async fn health() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "version": muselens_core::PRODUCT_VERSION,
        "build": muselens_core::PRODUCT_BUILD,
        "commit": muselens_core::PRODUCT_COMMIT,
    }))
}
async fn ready(State(s): State<Health>) -> HttpResult<Response> {
    s.readiness.ready().await?;
    Ok(Json(json!({"status":"ready"})).into_response())
}
#[cfg(test)]
mod tests {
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
        let refuse =
            || async { HttpError::protocol(StatusCode::CONFLICT, "changed", "Changed <b>") };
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
}
