//! What a report for a person may hold. It is stricter than what the server keeps of a failure:
//! a report is read by others, and a word too few in it does no harm.
use super::{names_secret, redact_diagnostic};
use regex::{Captures, Regex};
use serde_json::Value;
use std::sync::LazyLock;

const GONE: &str = "<redacted>";

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("constant pattern of a report")
}

fn text(value: &str) -> String {
    /// A picture inside the text.
    static PICTURE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"(?i)\bdata:[\w/.+-]*[;,][^\s"']*"#));
    /// Everything after the name: a cookie is a list with spaces.
    static COOKIE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"(?i)\b(?:set-)?cookies?["']?\s*[:=].*"#));
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r#"(?i)[\w-]*(?:password|passwd|token|secret|session_?id|authorization|credential|api[-_ ]?key|signature|ds_user_id|ig_did|비밀번호|암호)[\w-]*\\?["']?\s*[:=]\s*(?:\\?"[^"]*"?|'[^']*'?|(?:bearer|basic)\s+\S+|[^\s,;]+)"#,
        )
    });
    /// The signature of an address stands behind its question mark, and a password before the @.
    static ADDRESS: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s"'<>]*[?@#][^\s"'<>]*"#));
    static ASKED: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\?[^\s"'=]+=[^\s"']*"#));
    /// Keys, digests and pictures in letters. No word of a person is that long.
    static OPAQUE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"[A-Za-z0-9+/_-]{160,}={0,2}|[A-Za-z0-9+_%-]{32,}={0,2}"));

    let value = PICTURE.replace_all(value, "<picture>");
    let value = COOKIE.replace_all(&value, GONE);
    let value = NAMED.replace_all(&value, GONE);
    let value = ADDRESS.replace_all(&value, "<redacted-url>");
    let value = ASKED.replace_all(&value, "?<redacted>");
    let value = OPAQUE.replace_all(&value, |found: &Captures<'_>| {
        let found = &found[0];
        // The number of a request is the same in the records of the server. Names have no digits.
        let known = uuid::Uuid::parse_str(found).is_ok();
        let word = found.len() < 160 && !found.bytes().any(|letter| letter.is_ascii_digit());
        if known || word { found } else { GONE }.to_owned()
    });
    redact_diagnostic(&value)
}

/// `value` without passwords, tokens, cookies, signed addresses and pictures.
pub fn for_report(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| {
                let compact = name.to_ascii_lowercase();
                let secret = names_secret(name)
                    || (value.is_string()
                        && ["token", "session", "digits"]
                            .iter()
                            .any(|word| compact.contains(word)));
                let value = if secret && !value.is_null() {
                    GONE.into()
                } else {
                    for_report(value)
                };
                (name.clone(), value)
            })
            .collect(),
        Value::Array(values) => values.iter().map(for_report).collect(),
        Value::String(value) => text(value).into(),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_secret_and_no_picture_gets_through() {
        let picture = "/9j/4AAQSkZJRgABAQ".repeat(20);
        for line in [
            "password=hidden1",
            r#"password: "two hidden1 words""#,
            r#"{"password":"two hidden1 words"}"#,
            r#"{\"csrf_token\":\"hidden1\"}"#,
            "csrf_token=hidden1",
            "비밀번호: hidden1",
            "Authorization: Bearer hidden1",
            "authorization = Basic hidden1==",
            "Bearer hidden1",
            "Cookie: mid=a; sessionid=b; other=hidden1",
            "set-cookie: a=1; Path=/; b=hidden1",
            "sessionid=hidden1",
            "https://cdn.invalid/a.jpg?oh=hidden1&oe=2",
            "wss://person:hidden1@nas.invalid/a",
            "postgresql://person:hidden1@db.invalid/media",
            "GET /v/t51/a.jpg?stp=1&oh=hidden1 failed",
            "key 5hidden1AbCdEfGhIjKlMnOpQrStUvWxYz012345",
            "123%3Ahidden1AbCdEfGhIj%3A12%3AAYc012345",
            "picture data:image/jpeg;base64,/9j/hidden1",
            &format!("picture {picture}hidden1{picture}"),
        ] {
            let told = for_report(&json!([line]))[0].as_str().unwrap().to_owned();
            assert!(!told.contains("hidden1"), "{line}: {told}");
        }
        let told = for_report(
            &json!({"a": [{"Set-Cookie": ["hidden1"], "agentToken": "hidden1",
            "digits": "012345", "dsn": "hidden1"}]}),
        );
        assert!(!told.to_string().contains("hidden1") && !told.to_string().contains("012345"));
    }

    #[test]
    fn what_helps_to_find_a_problem_stays() {
        let known = json!({
            "code": "request", "request_id": "11111111-1111-4111-8111-111111111111",
            "profile": "demo_person", "post": "DaQG1G-Cas3", "file": "/Users/demo/MuseLens/Operations/logs/app.jsonl",
            "server": "http://nas.invalid:8081/app/gallery", "photos": 3, "token": null,
            "situation": "caption_computer_does_not_answer_yet", "why": "was it there? yes",
        });
        assert_eq!(for_report(&known), known);
    }
}
