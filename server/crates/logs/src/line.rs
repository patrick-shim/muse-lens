//! One event as one line of JSON: the seven fields that every line has, then those that this
//! event has.
use crate::fields::{allowed, cleaned};
use chrono::{DateTime, SecondsFormat, Utc};
use muselens_core::SERVER_VERSION;
use serde_json::{Map, Value, json};

/// With its line end. What forwards the lines cuts longer ones, and a cut line is no JSON.
pub const LINE_BYTES: usize = 7 * 1024;
const MESSAGE_LETTERS: usize = 1000;
/// These are shortened first, in this order.
const LONG: [&str; 4] = ["stack_trace", "steps", "detail", "message"];

/// Who says it.
#[derive(Debug, Clone)]
pub struct Origin {
    pub service: String,
    pub environment: String,
    pub version: String,
}

/// What happened. `fields` may hold more than a line may say.
#[derive(Debug, Clone)]
pub struct Event<'a> {
    pub time: DateTime<Utc>,
    pub level: &'a str,
    pub name: &'a str,
    pub message: &'a str,
    pub fields: &'a Map<String, Value>,
}

impl Origin {
    /// A program of this server.
    pub fn here(service: &str) -> Self {
        let environment = std::env::var("MUSELENS_ENVIRONMENT").ok();
        Self::of(service, environment.as_deref())
    }
    /// The same with the environment that the settings of the program name.
    pub fn of(service: &str, environment: Option<&str>) -> Self {
        let environment = environment.filter(|name| {
            (1..=32).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });
        Self {
            service: service.to_owned(),
            environment: environment.unwrap_or("development").to_owned(),
            version: SERVER_VERSION.to_owned(),
        }
    }

    pub fn line(&self, event: &Event<'_>) -> String {
        let mut line: Map<String, Value> = event
            .fields
            .iter()
            .filter_map(|(name, value)| Some((name.clone(), allowed(name, value)?)))
            .collect();
        let time = event.time.to_rfc3339_opts(SecondsFormat::Millis, true);
        // An event without words of its own is told by its name.
        let message = if event.message.is_empty() {
            event.name
        } else {
            event.message
        };
        for (name, value) in [
            ("timestamp", json!(time)),
            ("level", json!(event.level)),
            ("service", json!(self.service)),
            ("environment", json!(self.environment)),
            ("version", json!(self.version)),
            ("event", json!(event.name)),
            ("message", cleaned(message, MESSAGE_LETTERS)),
        ] {
            line.insert(name.to_owned(), value);
        }
        fitting(line)
    }

    /// The line of a program that ends because it cannot go on, also before it could begin to log.
    pub fn failure(&self, error_type: &str) -> String {
        let known = !error_type.is_empty()
            && error_type.len() <= 64
            && error_type
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        let error_type = if known { error_type } else { "internal_error" };
        let fields = Map::from_iter([("error_type".to_owned(), json!(error_type))]);
        self.line(&Event {
            time: Utc::now(),
            level: "error",
            name: "service_failed",
            message: "The program ended because it could not go on",
            fields: &fields,
        })
    }
}

fn written(line: &Map<String, Value>) -> String {
    let mut text = Value::Object(line.clone()).to_string();
    text.push('\n');
    text
}

fn fitting(mut line: Map<String, Value>) -> String {
    let mut text = written(&line);
    if text.len() <= LINE_BYTES {
        return text;
    }
    line.insert("truncated".into(), json!(true));
    for name in LONG {
        while let Some(value) = line.get(name).and_then(Value::as_str)
            && !value.is_empty()
        {
            text = written(&line);
            let Some(over) = text.len().checked_sub(LINE_BYTES + 1) else {
                return text;
            };
            // One letter takes at most six bytes, so this never takes too much.
            let gone = over / 6 + 1;
            let kept = value.chars().count().saturating_sub(gone);
            let shorter: String = value.chars().take(kept).collect();
            line.insert(name.into(), json!(shorter));
        }
    }
    written(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(message: &str, fields: Value) -> (String, Value) {
        let origin = Origin {
            service: "muselens-worker".into(),
            environment: "test".into(),
            version: "0.00.26".into(),
        };
        let text = origin.line(&Event {
            time: "2026-12-28T17:40:12.345678+09:00".parse().unwrap(),
            level: "info",
            name: "photo_stored",
            message,
            fields: fields.as_object().unwrap(),
        });
        let value = serde_json::from_str(&text).unwrap();
        (text, value)
    }

    #[test]
    fn every_line_has_the_same_seven_fields_and_then_its_own() {
        let (text, told) = line(
            "Kept",
            json!({"duration_ms": 3, "username": "sample.account"}),
        );
        assert!(text.ends_with('\n') && text.matches('\n').count() == 1);
        assert_eq!(
            told,
            json!({"timestamp": "2026-12-28T08:40:12.345Z", "level": "info",
                "service": "muselens-worker", "environment": "test", "version": "0.00.26",
                "event": "photo_stored", "message": "Kept", "duration_ms": 3})
        );
        assert_eq!(line("", json!({})).1["message"], "photo_stored");
    }

    #[test]
    fn a_line_never_breaks_and_never_gets_too_long() {
        let (text, told) = line("one\ntwo\r\u{2028}", json!({}));
        assert_eq!(text.matches('\n').count(), 1);
        assert_eq!(told["message"], "one\ntwo\r\u{2028}");
        for letter in ["가", "\u{1}", "\""] {
            let long = letter.repeat(5000);
            let (text, told) = line(
                &long,
                json!({"stack_trace": long, "detail": long, "steps": long, "route": long}),
            );
            assert!(text.len() <= LINE_BYTES, "{letter:?} {}", text.len());
            assert_eq!(told["truncated"], true);
            assert!(told["message"].as_str().unwrap().len() > 100, "{letter:?}");
        }
        assert!(line("short", json!({})).1.get("truncated").is_none());
    }

    #[test]
    fn a_program_that_cannot_begin_says_so_and_no_more() {
        let origin = Origin::here("muselens-api");
        let told: Value = serde_json::from_str(&origin.failure("service_unavailable")).unwrap();
        assert_eq!(told["error_type"], "service_unavailable");
        assert_eq!(
            (&told["level"], &told["event"]),
            (&json!("error"), &json!("service_failed"))
        );
        for private in ["it said: no", "", &"x".repeat(100)] {
            let told: Value = serde_json::from_str(&origin.failure(private)).unwrap();
            assert_eq!(told["error_type"], "internal_error");
        }
    }
}
