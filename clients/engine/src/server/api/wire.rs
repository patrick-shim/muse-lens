//! What may be asked of the server, and reading its answers.
use super::*;
use muselens_core::base::refusals::{ANSWER, REASON};

/// The time of the server when it answered.
pub(super) fn told_at(response: &reqwest::Response) -> Option<DateTime<Utc>> {
    let date = response.headers().get(header::DATE)?.to_str().ok()?;
    let date = DateTime::parse_from_rfc2822(date).ok()?;
    Some(date.with_timezone(&Utc))
}
pub(super) fn trace_operation(path: &str, body: Option<&Value>) -> &'static str {
    match path
        .split('?')
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("")
    {
        "claim" => "job.claim",
        "worklist" => "job.worklist",
        "status" => "job.status",
        "heartbeat" if path.contains("/agents/") => "agent.heartbeat",
        "heartbeat" => "job.heartbeat",
        "browser-seal" => "job.browser_seal",
        "complete" => "job.complete",
        "release" => "job.release",
        "fail" => "job.fail",
        "discoveries" => {
            if body.is_some_and(|body| body["scan"]["final_batch"] == true) {
                "discovery.close"
            } else {
                "discovery.batch"
            }
        }
        "inspect" => "post.inspect",
        "resume" => "post.resume",
        "seal" => "post.seal",
        "defer" => "post.defer",
        "skip" => "post.skip",
        "preflight" => "asset.preflight",
        "analysis" => "asset.analysis",
        "uploads" => "upload.init",
        _ => "verify",
    }
}
pub(super) fn read_only_worklist(path: &str) -> bool {
    let Some(id) = path
        .strip_prefix("/api/v1/jobs/")
        .and_then(|s| s.strip_suffix("/worklist"))
    else {
        return false;
    };
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}
pub(super) fn profile_catalog_agent(path: &str) -> Option<Uuid> {
    let route = path.split('?').next()?;
    let id = route
        .strip_prefix("/api/v1/agents/")?
        .strip_suffix("/profiles")?;
    Uuid::parse_str(id).ok()
}
pub(super) fn validate_path(path: &str) -> Result<()> {
    let (route, query) = path
        .split_once('?')
        .map_or((path, None), |(a, b)| (a, Some(b)));
    let suffix = route
        .strip_prefix("/api/v1/")
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if suffix.split('/').any(|segment| {
        segment.is_empty()
            || matches!(segment, "." | "..")
            || !segment
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._~-".contains(&c))
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    if let Some(query) = query {
        if profile_catalog_agent(route).is_none() {
            return Err(Error::new(Kind::Protocol));
        }
        let mut keys = std::collections::BTreeSet::new();
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if !keys.insert(key)
                || !matches!(key, "after_profile_id" | "limit")
                || value.is_empty()
                || (value.len() > 1 && value.starts_with('0'))
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(Error::new(Kind::Protocol));
            }
            let number = value.parse::<i64>().map_err(crate::base::error::protocol)?;
            if number < 0 || (key == "limit" && !(1..=100).contains(&number)) {
                return Err(Error::new(Kind::Protocol));
            }
        }
    }
    Ok(())
}
/// The server never sends an app to another address, and has no page for it. The sign-in of a
/// public wifi does both, so nothing is known of the server until it is over.
fn is_from_elsewhere(status: u16, mime: &str) -> bool {
    match status {
        300..=399 | 511 => true,
        200..=299 => mime == "text/html",
        _ => false,
    }
}
pub(super) async fn decode_response(
    response: reqwest::Response,
    allow_empty: bool,
) -> Result<Option<Value>> {
    let status = response.status().as_u16();
    let mime = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if is_from_elsewhere(status, &mime) {
        return Err(Error::new(Kind::Transport));
    }
    let told = |name| Some(response.headers().get(name)?.to_str().ok()?.to_owned());
    let (reason, answer) = (told(REASON), told(ANSWER));
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Error::new(Kind::Transport))?;
        if bytes.len() + chunk.len() > 1_048_576 {
            return Err(Error::new(Kind::Protocol));
        }
        bytes.extend_from_slice(&chunk);
    }
    if !(200..300).contains(&status) {
        // Error bodies are a contract too. A proxy HTML body, truncated JSON or
        // extra/missing fields must never turn an ambiguous commit into refusal.
        return Err(match error_code(&mime, &bytes) {
            Ok(code) => Error::refused(status, code, reason.as_deref(), answer.as_deref()),
            // What stands before the server has nobody behind it while the server starts.
            // Whether a request arrived is not known, as after a lost connection.
            Err(_) if matches!(status, 502..=504) => Error::new(Kind::Transport),
            Err(error) => error,
        });
    }
    if status == 204 {
        return if allow_empty && bytes.is_empty() {
            Ok(None)
        } else {
            Err(Error::new(Kind::Protocol))
        };
    }
    let json = matches!(
        mime.as_str(),
        "application/json" | "application/problem+json"
    );
    strict_json::parse(&bytes, 1_048_576)
        .ok()
        .filter(|value| json && value.is_object())
        .map(Some)
        .ok_or_else(|| Error::new(Kind::Protocol).no_answer())
}
pub(super) fn error_code(mime: &str, bytes: &[u8]) -> Result<String> {
    if !matches!(mime, "application/json" | "application/problem+json") {
        return Err(Error::new(Kind::Protocol));
    }
    let value = strict_json::parse(bytes, 1_048_576)?;
    let object = value
        .as_object()
        .filter(|object| object.len() == 2)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let code = object
        .get("code")
        .and_then(Value::as_str)
        .filter(|code| {
            !code.is_empty()
                && code.len() <= 64
                && code.as_bytes()[0].is_ascii_lowercase()
                && code
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    object
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| {
            !message.is_empty() && message.len() <= 512 && !message.chars().any(char::is_control)
        })
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    // The server message is validated but deliberately never retained or logged.
    Ok(code.to_owned())
}
pub fn required(value: Option<Value>) -> Result<Value> {
    value.ok_or_else(|| Error::new(Kind::Protocol))
}
pub fn typed<T: Validate>(value: Option<Value>) -> Result<T> {
    T::decode(required(value)?).map_err(Into::into)
}
