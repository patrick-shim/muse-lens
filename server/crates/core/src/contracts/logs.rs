//! What the apps send to the server to be logged there: `POST /api/v1/logs`. The server writes
//! every line together with its own, and never keeps one in the database.
use super::Timestamp;
use crate::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use uuid::Uuid;

/// What one request may carry. A larger one is refused as a whole.
pub const MAX_LOG_LINES: usize = 1000;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// The programs of a computer that send lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LogService {
    #[serde(rename = "muselens-app")]
    App,
    #[serde(rename = "muselens-engine")]
    Engine,
    #[serde(rename = "muselens-captions")]
    Captions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LogValue {
    Switch(bool),
    Number(serde_json::Number),
    Text(String),
}

/// One thing that happened on a computer. The name of an account is only in `fields.profile`
/// and the code of a post only in `fields.shortcode`: the server writes their numbers instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogLine {
    /// Of this line alone, so one that came twice is known.
    pub id: Uuid,
    #[schemars(with = "String")]
    pub timestamp: Timestamp,
    pub level: LogLevel,
    pub service: LogService,
    pub version: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The job, from the list of a profile to its last photo on the NAS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_type: Option<String>,
    /// Places in the code. Never what an error said, which may quote data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_trace: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, LogValue>,
}
impl LogLine {
    /// The photo that the line is about, while it does not say of which job.
    pub fn photo_without_job(&self) -> Option<i64> {
        match self.fields.get("photo") {
            Some(LogValue::Number(photo)) if self.trace_id.is_none() => photo.as_i64(),
            _ => None,
        }
    }
    pub fn validate(&self) -> Result<()> {
        let good = is_log_name(&self.event)
            && self.error_type.as_deref().is_none_or(is_log_name)
            && self.fields.keys().all(|name| is_log_name(name))
            && is_version(&self.version);
        good.then_some(())
            .ok_or_else(|| Error::invalid("A log line is not one."))
    }
}
/// An app that was built at home and not published says so after its number, as
/// scripts/release.mjs writes it.
fn is_version(version: &str) -> bool {
    let number = version.strip_suffix(" 개발").unwrap_or(version);
    (1..=40).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_graphic())
}
/// The name of an event, an error or a field.
pub fn is_log_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// The server reads the lines one by one, so a wrong one is refused alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "LogBatch")]
#[serde(deny_unknown_fields)]
pub struct LogBatch<L = LogLine> {
    pub lines: Vec<L>,
    /// Lines that this computer gave up since the last batch that arrived.
    #[serde(default)]
    pub dropped: u64,
}
impl<L: DeserializeOwned> LogBatch<L> {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|batch| batch.lines.len() <= MAX_LOG_LINES)
            .ok_or_else(|| Error::invalid("The log lines could not be read."))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LogsTaken {
    pub accepted: u64,
    /// They would be refused again, so they are not sent again.
    pub refused: u64,
    /// They are known to arrive in the central log. Until then a computer keeps all of its own.
    #[serde(default)]
    pub arrives: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn line() -> Value {
        json!({
            "id": "6f9b7f44-8b2f-4e6e-9a45-0a4b9e7c2f10", "timestamp": "2026-12-28T08:40:12.345Z",
            "level": "info", "service": "muselens-engine", "version": "0.00.26",
            "event": "post_taken", "duration_ms": 1310,
            "fields": {"shortcode": "DaQG1G-Cas3", "photos": 3, "again": false},
        })
    }
    fn good(line: &Value) -> bool {
        serde_json::from_value::<LogLine>(line.clone()).is_ok_and(|line| line.validate().is_ok())
    }

    #[test]
    fn a_line_has_a_name_and_flat_fields() {
        assert!(good(&line()));
        let mut built_at_home = line();
        built_at_home["version"] = json!("0.00.26 개발");
        assert!(good(&built_at_home));
        for (field, wrong) in [
            ("event", json!("Post taken")),
            ("event", json!("")),
            ("service", json!("muselens-worker")),
            ("level", json!("INFO")),
            ("version", json!("0.00 26")),
            ("version", json!(" 개발")),
            ("version", json!("0.00.26 개발 개발")),
            ("version", json!("0.00.26\n개발")),
            ("error_type", json!("it said: no")),
            ("fields", json!({"photos": [1, 2]})),
            ("fields", json!({"photos": null})),
            ("fields", json!({"two words": 1})),
            ("more", json!(1)),
        ] {
            let mut line = line();
            line[field] = wrong.clone();
            assert!(!good(&line), "{field}: {wrong}");
        }
    }

    #[test]
    fn a_wrong_line_does_not_hide_the_others() {
        let sent = json!({"lines": [line(), "nothing"], "dropped": 2}).to_string();
        assert!(LogBatch::<LogLine>::decode(sent.as_bytes()).is_err());
        let batch = LogBatch::<Value>::decode(sent.as_bytes()).unwrap();
        assert_eq!((batch.lines.len(), batch.dropped), (2, 2));
        let many = json!({"lines": vec![1; MAX_LOG_LINES + 1]}).to_string();
        assert!(LogBatch::<Value>::decode(many.as_bytes()).is_err());
    }
}
