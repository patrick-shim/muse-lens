//! What is refused before any page or call sees it: a foreign host, a body that is too large.
use super::*;
use crate::base::updates::Updates;
use muselens_core::base::contract::{Behind, behind};

/// Largest body accepted from a caller who has shown no credential yet.
pub(super) const BEFORE_SIGN_IN_BYTES: usize = 8 * 1024;
pub(super) fn is_upload_content(method: &axum::http::Method, path: &str) -> bool {
    if method != axum::http::Method::PUT {
        return false;
    }
    path.strip_prefix("/api/v1/uploads/")
        .and_then(|path| path.strip_suffix("/content"))
        .filter(|id| !id.is_empty() && !id.contains('/'))
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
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
        "/api/v1/agents/enroll"
            | "/api/v1/connections"
            | "/api/v1/server-key"
            | "/login"
            | "/storage/database"
    );
    if signing_in || !request.headers().contains_key(credential) {
        policy.max_json_bytes.min(BEFORE_SIGN_IN_BYTES)
    } else {
        policy.max_json_bytes
    }
}
/// Whether an app is told to update itself first. What it needs for that stays open: to say that
/// it is there, to fetch the update, to hand over its log, and to be connected. It also sees its
/// profiles and how its last work stands, or it would take the server for one that is not there.
pub(super) fn left_behind(path: &str, headers: &HeaderMap, server: Contract) -> bool {
    let Some(path) = path.strip_prefix("/api/v1/") else {
        return false;
    };
    let open = [
        "updates",
        "connections",
        "server-key",
        "logs",
        "health",
        "agents",
    ];
    let first = path.split('/').next().unwrap_or_default();
    if open.contains(&first) || first == "jobs" && path.ends_with("/status") {
        return false;
    }
    let number = headers.get(contract::HEADER);
    let app = Contract::sent(number.and_then(|number| number.to_str().ok()));
    behind(app, server) == Some(Behind::Client)
}
pub(super) async fn checked_request(policy: &Ingress, request: Request) -> HttpResult<Request> {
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
    if left_behind(request.uri().path(), request.headers(), Contract::SERVER) {
        return Err(Updates::too_old().into());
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
