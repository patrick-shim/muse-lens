//! Shared ingress boundary. Gateway establishes trusted forwarding; application uses exact Host.
mod accepting;
mod probes;
use crate::{HttpError, HttpResult, base::routers::Routes};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{MatchedPath, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
};
use muselens_core::{
    Error,
    base::{
        contract::{self, Contract},
        refusals::REASON,
    },
    services::control::Readiness,
};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use uuid::Uuid;

use accepting::*;
pub use probes::*;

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

/// How a request can name this address. One without a port is also asked with encryption, where
/// 80 is not the usual port and so is named.
pub(crate) fn authorities(url: &url::Url) -> muselens_core::Result<Vec<String>> {
    let plain = authority(url)?;
    let named = (url.scheme() == "http" && url.port().is_none()).then(|| format!("{plain}:80"));
    Ok(std::iter::once(plain).chain(named).collect())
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
            authorities.extend(self::authorities(&url)?);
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
/// The number that the asker gave its request. Anything but such a number is not taken over,
/// as it stands in the log.
fn asked_as(headers: &HeaderMap) -> Option<Uuid> {
    let number = Uuid::parse_str(headers.get("x-request-id")?.to_str().ok()?).ok()?;
    (number.get_version_num() == 4).then_some(number)
}
/// The number of a job in a path of the apps. Nothing else of a path may be logged.
fn job_of(path: &str) -> Option<Uuid> {
    let (job, _) = path.strip_prefix("/api/v1/jobs/")?.split_once('/')?;
    job.parse().ok()
}
async fn ingress(State(policy): State<Ingress>, request: Request, next: Next) -> Response {
    let is_api = request.uri().path() == "/api" || request.uri().path().starts_with("/api/");
    let is_web = is_web_data(request.uri().path());
    let is_asset = request.uri().path().starts_with("/app/assets/");
    let is_picture = request
        .uri()
        .path()
        .strip_prefix("/web/v1/photos/")
        .is_some_and(|rest| rest.contains("/thumb/"));
    let as_data = !is_api && wants_data(request.headers());
    let is_data = is_api || is_web || as_data;
    let is_upload = is_upload_content(request.method(), request.uri().path());
    let method = request.method().clone();
    let job = job_of(request.uri().path());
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
    let correlation_id = asked_as(request.headers()).unwrap_or_else(Uuid::new_v4);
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
    } else if is_picture && response.status().is_success() {
        // The number of a photo always means the same bytes.
        "private, max-age=31536000, immutable"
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
            "default-src 'none'; font-src 'self'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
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
    if is_api
        && status.is_client_error()
        // It says when to ask again instead.
        && status != StatusCode::TOO_MANY_REQUESTS
        && !response.headers().contains_key(REASON)
    {
        // The app cannot tell what to do now, and stops for the owner.
        debug_assert!(false, "{route} refuses with {status} and gives no reason");
        tracing::error!(event="refusal_without_reason",request_id=%correlation_id,trace_id=job.map(tracing::field::display),route=%route,status_code=status.as_u16());
    }
    if let Some(crate::Refused {
        reason,
        message,
        misfit,
        passes,
    }) = response.extensions().get()
        // The screens ask for much that is gone or needs a login, which nobody has to look into.
        && (is_api
            || status == StatusCode::CONFLICT
            || (is_web && matches!(status.as_u16(), 400 | 422)))
    {
        // What the owner reads may name a profile. What an app is told never does.
        let detail = is_api.then_some(message.as_str());
        if *passes {
            tracing::info!(event="http_request_refused",request_id=%correlation_id,trace_id=job.map(tracing::field::display),route=%route,error_type=reason,misfit,detail);
        } else {
            tracing::warn!(event="http_request_refused",request_id=%correlation_id,trace_id=job.map(tracing::field::display),route=%route,error_type=reason,misfit,detail);
        }
    }
    match completion_level(&route, status, timed_out) {
        CompletionLevel::Warn => {
            tracing::warn!(event="http_request_completed",request_id=%correlation_id,trace_id=job.map(tracing::field::display),method=%method,route=%route,status_code=status.as_u16(),duration_ms=elapsed_ms,timed_out)
        }
        CompletionLevel::Info => {
            tracing::info!(event="http_request_completed",request_id=%correlation_id,trace_id=job.map(tracing::field::display),method=%method,route=%route,status_code=status.as_u16(),duration_ms=elapsed_ms,timed_out)
        }
        CompletionLevel::Debug => {
            tracing::debug!(event="http_request_completed",request_id=%correlation_id,trace_id=job.map(tracing::field::display),method=%method,route=%route,status_code=status.as_u16(),duration_ms=elapsed_ms,timed_out)
        }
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
/// of the sign-in or the database setup instead of their page. Browsers never ask for JSON alone.
pub(crate) fn wants_data(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .is_some_and(|value| value.as_bytes() == b"application/json")
}
/// Paths the screens read as data, so their refusals are never pages.
fn is_web_data(path: &str) -> bool {
    path.starts_with("/web/")
}
#[cfg(test)]
mod tests;
