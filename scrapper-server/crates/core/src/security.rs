//! Credential primitives. Secrets are never included in generated diagnostics.
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub const SESSION_COOKIE: &str = "ig_control_session";
pub const LOGIN_CSRF_COOKIE: &str = "ig_login_csrf";

pub fn hash_token(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}
pub fn verify_constant_time(left: &[u8], right: &[u8]) -> bool {
    bool::from(left.ct_eq(right))
}
pub fn constant_time_text(left: &str, right: &str) -> bool {
    verify_constant_time(left.as_bytes(), right.as_bytes())
}
pub fn random_token(bytes: usize) -> String {
    let mut value = vec![0_u8; bytes];
    rand::rng().fill_bytes(&mut value);
    URL_SAFE_NO_PAD.encode(value)
}
fn signature(key: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("SHA256 HMAC accepts any key size");
    mac.update(payload);
    mac.finalize().into_bytes().to_vec()
}
fn derived(key: &[u8], purpose: &[u8], subject: Uuid, request: Uuid) -> String {
    let mut payload = purpose.to_vec();
    payload.push(0);
    payload.extend_from_slice(subject.as_bytes());
    payload.extend_from_slice(request.as_bytes());
    URL_SAFE_NO_PAD.encode(signature(key, &payload))
}
pub fn derive_agent_token(key: &[u8], agent: Uuid, request: Uuid) -> String {
    format!(
        "iga1.{agent}.{}",
        derived(key, b"agent-enrollment-v1", agent, request)
    )
}
pub fn derive_lease_token(key: &[u8], run: Uuid, request: Uuid) -> String {
    derived(key, b"job-lease-v1", run, request)
}
/// The name under which the server keeps the pace of an Instagram login. Account numbers can
/// be guessed, so a plain digest would not hide them.
pub fn derive_login_name(key: &[u8], login: &str) -> String {
    let mut payload = b"instagram-login-v1\0".to_vec();
    payload.extend_from_slice(login.as_bytes());
    hex::encode(signature(key, &payload))
}
pub fn bearer_token(header: Option<&str>) -> Result<&str> {
    let value = header.ok_or_else(|| Error::unauthorized("Missing agent credential."))?;
    let (scheme, token) = value
        .split_once(' ')
        .ok_or_else(|| Error::unauthorized("Malformed authorization header."))?;
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.contains(' ')
        || !token.is_ascii()
    {
        return Err(Error::unauthorized("Malformed authorization header."));
    }
    Ok(token)
}
pub fn parse_agent_token(token: &str) -> Result<Uuid> {
    let parts = token.split('.').collect::<Vec<_>>();
    if parts.len() != 3 || parts[0] != "iga1" || parts[2].len() < 40 {
        return Err(Error::unauthorized("Malformed agent credential."));
    }
    Uuid::parse_str(parts[1]).map_err(|_| Error::unauthorized("Malformed agent credential."))
}
pub fn csrf_for_session(key: &[u8], token: &str) -> String {
    let mut payload = b"session-csrf\0".to_vec();
    payload.extend_from_slice(token.as_bytes());
    hex::encode(signature(key, &payload))
}
pub fn issue_login_csrf(key: &[u8], now: i64) -> String {
    let body = format!("{now}.{}", random_token(18));
    let mut payload = b"login-csrf\0".to_vec();
    payload.extend_from_slice(body.as_bytes());
    format!("{body}.{}", hex::encode(signature(key, &payload)))
}
pub fn validate_login_csrf(
    key: &[u8],
    submitted: &str,
    cookie: &str,
    now: i64,
    lifetime: i64,
) -> bool {
    if !constant_time_text(submitted, cookie) || !submitted.is_ascii() {
        return false;
    }
    let parts = submitted.split('.').collect::<Vec<_>>();
    if parts.len() != 3 || parts[1].len() < 16 {
        return false;
    }
    let Ok(issued) = parts[0].parse::<i64>() else {
        return false;
    };
    if issued > now.saturating_add(30) || now.saturating_sub(issued) > lifetime {
        return false;
    }
    let body = format!("{}.{}", parts[0], parts[1]);
    let mut payload = b"login-csrf\0".to_vec();
    payload.extend_from_slice(body.as_bytes());
    constant_time_text(parts[2], &hex::encode(signature(key, &payload)))
}

/// Redact untrusted free text before it becomes durable failure evidence.
fn redact_full(value: &str) -> String {
    use std::sync::LazyLock;
    static NAMED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:password|passwd|token|secret|cookies?|session(?:id)?|authorization|credentials?|api[-_ ]?key|access[-_ ]?token|refresh[-_ ]?token)[\"']?\s*[:=]\s*[^\s,;]+"#).expect("constant credential pattern")
    });
    static BEARER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\bbearer\s+[^\s,;]+").expect("constant bearer pattern")
    });
    static AGENT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\biga1\.[0-9a-f-]{36}\.[A-Za-z0-9_-]{16,}")
            .expect("constant agent pattern")
    });
    static URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:https?|postgres(?:ql)?)://[^\s]+")
            .expect("constant URL pattern")
    });
    let value = URL.replace_all(value, |captures: &regex::Captures<'_>| {
        let text = &captures[0];
        if text.contains(['?', '@']) || text.to_ascii_lowercase().starts_with("postgres") {
            "<redacted-url>".to_owned()
        } else {
            text.to_owned()
        }
    });
    let value = AGENT.replace_all(&value, "<redacted-agent-credential>");
    let value = BEARER.replace_all(&value, "Bearer <redacted>");
    let value = NAMED.replace_all(&value, "<redacted-credential>");
    value.into_owned()
}

/// Bound durable free text only after inspecting the entire input.
pub fn redact_diagnostic(value: &str) -> String {
    redact_full(value).chars().take(4000).collect()
}

/// Preserve wire normalization separately from PostgreSQL UTF-8 byte bounds.
pub fn redact_storage_diagnostic(value: &str, maximum_bytes: usize) -> String {
    let mut redacted = redact_full(value);
    let mut end = redacted.len().min(maximum_bytes);
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    redacted.truncate(end);
    redacted
}

/// Sensitive content is rejected rather than stored inside arbitrary structured evidence.
pub fn reject_sensitive_json(value: &serde_json::Value) -> Result<()> {
    fn visit(value: &serde_json::Value, depth: usize) -> Result<()> {
        if depth > 32 {
            return Err(Error::invalid("JSON nesting exceeds the protocol bound."));
        }
        match value {
            serde_json::Value::Object(map) => {
                if map.len() > 4096 {
                    return Err(Error::invalid("JSON object exceeds the protocol bound."));
                }
                for (key, value) in map {
                    let compact = key
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .flat_map(char::to_lowercase)
                        .collect::<String>();
                    if [
                        "password",
                        "passwd",
                        "cookie",
                        "secret",
                        "credential",
                        "authorization",
                        "accesstoken",
                        "refreshtoken",
                        "apikey",
                        "sessiontoken",
                        "databaseurl",
                        "dsn",
                    ]
                    .iter()
                    .any(|word| compact.contains(word))
                        || compact == "token"
                        || compact == "session"
                    {
                        return Err(Error::invalid(
                            "Sensitive fields are forbidden in diagnostic JSON.",
                        ));
                    }
                    visit(value, depth + 1)?;
                }
            }
            serde_json::Value::Array(values) => {
                if values.len() > 10_000 {
                    return Err(Error::invalid("JSON array exceeds the protocol bound."));
                }
                for value in values {
                    visit(value, depth + 1)?;
                }
            }
            serde_json::Value::String(text) => {
                if redact_full(text) != *text {
                    return Err(Error::invalid(
                        "Credential-like text is forbidden in diagnostic JSON.",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
    visit(value, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_diagnostics_bound_utf8_bytes_after_full_credential_redaction() {
        let unicode = "검증".repeat(1900);
        let bounded = redact_storage_diagnostic(&unicode, 4000);
        assert!(bounded.len() <= 4000);
        assert!(unicode.starts_with(&bounded));
        assert_eq!(redact_diagnostic(&unicode), unicode);
        let kind = redact_storage_diagnostic(&"오".repeat(128), 128);
        assert_eq!(kind.len(), 126);
        assert_eq!(kind.chars().count(), 42);
        let late = format!("{} token=synthetic-sensitive-value", "界".repeat(1500));
        for bound in [4000, 10_000] {
            let value = redact_storage_diagnostic(&late, bound);
            assert!(value.len() <= bound);
            assert!(!value.contains("synthetic-sensitive-value"));
        }
        assert!(reject_sensitive_json(&serde_json::json!({"detail":late})).is_err());
    }
    #[test]
    fn csrf_expiry_and_binding() {
        let token = issue_login_csrf(b"fixture-secret", 1000);
        assert!(validate_login_csrf(
            b"fixture-secret",
            &token,
            &token,
            1001,
            900
        ));
        assert!(!validate_login_csrf(
            b"fixture-secret",
            &token,
            &token,
            2000,
            900
        ));
        assert!(!validate_login_csrf(
            b"other-secret",
            &token,
            &token,
            1001,
            900
        ));
    }
    #[test]
    fn derived_credentials_are_stable_and_purpose_bound() {
        let a = Uuid::from_u128(1);
        let r = Uuid::from_u128(2);
        assert_eq!(
            derive_agent_token(b"key", a, r),
            derive_agent_token(b"key", a, r)
        );
        assert_ne!(
            derive_agent_token(b"key", a, r),
            derive_lease_token(b"key", a, r)
        );
        let name = derive_login_name(b"key", "71000000001");
        assert_eq!(name, derive_login_name(b"key", "71000000001"));
        assert_ne!(name, derive_login_name(b"key", "71000000002"));
        assert_ne!(name, derive_login_name(b"other", "71000000001"));
    }
}
