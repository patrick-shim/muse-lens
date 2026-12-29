//! The lines that apps send. They are written beside those of the server, with the number of a
//! profile and of a post in the place of its name.
use crate::line::{Event, Origin};
use chrono::{DateTime, SecondsFormat, Utc};
use muselens_core::{
    contracts::logs::{LogLevel, LogLine, LogValue},
    services::control::LogNames,
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use uuid::Uuid;

/// A folder of one letter is in every sentence and tells nothing.
const SHORTEST_FOLDER: usize = 2;

/// Who sent a batch and what its names stand for.
pub struct Sender<'a> {
    computer: Uuid,
    received: String,
    environment: String,
    names: &'a LogNames,
    /// What a sentence may name, with the words to put there.
    said: HashMap<&'a str, String>,
    /// From the longest, as one may be a part of another.
    folders: Vec<(&'a str, String)>,
}

impl<'a> Sender<'a> {
    pub fn new(computer: Uuid, received: DateTime<Utc>, names: &'a LogNames) -> Self {
        let profile = |id: i64| format!("<profile {id}>");
        let posts = names.posts.iter();
        let mut said: HashMap<&str, String> = posts
            .map(|((_, code), id)| (code.as_str(), format!("<post {id}>")))
            .collect();
        let mut folders = Vec::new();
        for known in &names.profiles {
            said.insert(&known.username, profile(known.id));
            if let Some(folder) = known.folder.as_deref()
                && folder.chars().count() >= SHORTEST_FOLDER
            {
                folders.push((folder, profile(known.id)));
            }
        }
        folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
        Self {
            computer,
            received: received.to_rfc3339_opts(SecondsFormat::Millis, true),
            environment: Origin::here("").environment,
            names,
            said,
            folders,
        }
    }

    pub fn line(&self, sent: &LogLine) -> String {
        let mut fields = Map::new();
        for (name, value) in &sent.fields {
            let value = match value {
                LogValue::Switch(on) => json!(on),
                LogValue::Number(number) => json!(number),
                LogValue::Text(text) => json!(self.without_names(text)),
            };
            fields.insert(name.clone(), value);
        }
        let text = |name: &str| match sent.fields.get(name) {
            Some(LogValue::Text(text)) => Some(text),
            _ => None,
        };
        let username = text("profile");
        let profile = username.and_then(|name| {
            let mut known = self.names.profiles.iter();
            known.find(|profile| profile.username == *name)
        });
        let post = username.zip(text("shortcode")).and_then(|(name, code)| {
            // The pair owns its texts, and lines with a post are few.
            self.names.posts.get(&(name.clone(), code.clone()))
        });
        let job = sent.trace_id.or_else(|| {
            let photo = sent.photo_without_job()?;
            self.names.jobs.get(&photo).copied()
        });
        let own = [
            ("computer_id", json!(self.computer)),
            ("received_at", json!(self.received)),
            ("line_id", json!(sent.id)),
            ("profile_id", json!(profile.map(|profile| profile.id))),
            ("post_id", json!(post)),
            ("trace_id", json!(job)),
            ("request_id", json!(sent.request_id)),
            ("duration_ms", json!(sent.duration_ms)),
            ("status_code", json!(sent.status_code)),
            ("error_type", json!(sent.error_type)),
            (
                "stack_trace",
                json!(sent.stack_trace.as_deref().map(|at| self.without_names(at))),
            ),
        ];
        for (name, value) in own {
            // Only the server says these, so a field with such a name is never the app's own.
            fields.remove(name);
            if value != Value::Null {
                fields.insert(name.to_owned(), value);
            }
        }
        let message = self.without_names(sent.message.as_deref().unwrap_or_default());
        let service = serde_json::to_value(sent.service).unwrap_or_default();
        let origin = Origin {
            service: service.as_str().unwrap_or("muselens-app").to_owned(),
            environment: self.environment.clone(),
            version: sent.version.clone(),
        };
        origin.line(&Event {
            time: sent.timestamp.utc(),
            level: match sent.level {
                LogLevel::Debug => "debug",
                LogLevel::Info => "info",
                LogLevel::Warn => "warn",
                LogLevel::Error => "error",
            },
            name: &sent.event,
            message: &message,
            fields: &fields,
        })
    }

    /// An app says names only in their fields. One that slips into a sentence goes no further.
    fn without_names(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (folder, instead) in &self.folders {
            if text.contains(folder) {
                text = text.replace(folder, instead);
            }
        }
        let of_a_name = |letter: char| letter.is_ascii_alphanumeric() || "._-".contains(letter);
        let mut told = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(begin) = rest.find(of_a_name) {
            told.push_str(&rest[..begin]);
            let word = &rest[begin..];
            let word = &word[..word.find(|letter| !of_a_name(letter)).unwrap_or(word.len())];
            // A sentence may end with it.
            let bare = word.trim_end_matches(['.', '-']);
            match self.said.get(bare) {
                Some(instead) => {
                    told.push_str(instead);
                    told.push_str(&word[bare.len()..]);
                }
                None => told.push_str(word),
            }
            rest = &rest[begin + word.len()..];
        }
        told.push_str(rest);
        told
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_core::services::control::LogProfile;

    fn names() -> LogNames {
        let profile = |id, username: &str, folder: &str| LogProfile {
            id,
            username: username.into(),
            folder: Some(folder.into()),
        };
        LogNames {
            profiles: vec![
                profile(12, "sample.account", "홍길동"),
                profile(13, "other_account", "홍길동 둘째"),
            ],
            posts: HashMap::from([(("sample.account".into(), "DaQG1G-Cas3".into()), 77)]),
            jobs: HashMap::from([(41, Uuid::from_u128(7))]),
        }
    }
    fn told(change: Value) -> Value {
        let mut sent = json!({
            "id": "6f9b7f44-8b2f-4e6e-9a45-0a4b9e7c2f10", "timestamp": "2026-12-28T08:40:12.345Z",
            "level": "warn", "service": "muselens-engine", "version": "0.00.26", "event": "post_taken",
        });
        for (name, value) in change.as_object().unwrap() {
            sent[name] = value.clone();
        }
        let names = names();
        let sender = Sender::new(Uuid::nil(), "2026-12-28T08:41:00Z".parse().unwrap(), &names);
        let line = sender.line(&serde_json::from_value(sent).unwrap());
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn names_become_numbers() {
        let line = told(json!({
            "trace_id": "0a4b9e7c-8b2f-4e6e-9a45-6f9b7f442f10", "duration_ms": 1310,
            "fields": {"profile": "sample.account", "shortcode": "DaQG1G-Cas3", "saved": 3,
                "complete": true, "phase": "upload", "caption": "a day out", "computer_id": "mine"},
        }));
        let environment = Origin::here("").environment;
        assert_eq!(
            line,
            json!({"timestamp": "2026-12-28T08:40:12.345Z", "level": "warn",
                "service": "muselens-engine", "environment": environment, "version": "0.00.26",
                "event": "post_taken", "message": "post_taken",
                "trace_id": "0a4b9e7c-8b2f-4e6e-9a45-6f9b7f442f10", "duration_ms": 1310,
                "line_id": "6f9b7f44-8b2f-4e6e-9a45-0a4b9e7c2f10", "computer_id": Uuid::nil(),
                "received_at": "2026-12-28T08:41:00.000Z", "profile_id": 12, "post_id": 77,
                "saved": 3, "complete": true, "phase": "upload"})
        );
        let unknown = told(json!({"fields": {"profile": "nobody.here", "shortcode": "X"}}));
        assert!(!unknown.to_string().contains("nobody"));
        assert!(unknown.get("profile_id").is_none() && unknown.get("post_id").is_none());
    }

    /// One number leads from the list of a profile to the caption of its last photo.
    #[test]
    fn a_line_about_a_photo_belongs_to_the_job_that_brought_it() {
        let own = Uuid::from_u128(8);
        for (change, job) in [
            (json!({"fields": {"photo": 41}}), json!(Uuid::from_u128(7))),
            (
                json!({"fields": {"photo": 41}, "trace_id": own}),
                json!(own),
            ),
            (json!({"fields": {"photo": 42}}), Value::Null),
            (json!({"fields": {"photo": "41"}}), Value::Null),
        ] {
            assert_eq!(told(change.clone())["trace_id"], job, "{change}");
        }
    }

    #[test]
    fn no_sentence_tells_a_name_or_a_secret() {
        for (said, instead) in [
            ("Left sample.account.", "Left <profile 12>."),
            ("(other_account) again", "(<profile 13>) again"),
            ("홍길동 둘째/홍길동에", "<profile 13>/<profile 12>에"),
            ("post DaQG1G-Cas3, slide 2", "post <post 77>, slide 2"),
            ("my.sample.account stays", "my.sample.account stays"),
            ("password=hidden1", "<redacted>"),
        ] {
            let line = told(json!({"message": said, "stack_trace": said,
                "fields": {"detail": said}}));
            for field in ["message", "stack_trace", "detail"] {
                assert_eq!(line[field], instead, "{field}");
            }
        }
    }
}
