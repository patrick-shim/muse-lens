//! From the events of `tracing` to lines.
use crate::{
    line::{Event, Origin},
    outlet::Outlet,
    read::Level as Known,
};
use serde_json::{Map, Value, json};
use std::fmt::Debug;
use tracing::{Level, Subscriber, field::Field};
use tracing_subscriber::{Layer, layer::Context};

/// The programs of this repository. Others may put data in their words, as a statement of SQL.
pub(crate) const OURS: &str = "muselens";

pub(crate) struct Lines {
    pub(crate) origin: Origin,
    pub(crate) outlet: &'static Outlet,
}

#[derive(Default)]
struct Fields(Map<String, Value>);
impl Fields {
    fn add(&mut self, field: &Field, value: Value) {
        self.0.insert(field.name().to_owned(), value);
    }
    fn take(&mut self, name: &str) -> Option<String> {
        match self.0.remove(name)? {
            Value::String(text) => Some(text),
            _ => None,
        }
    }
}
impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.add(field, json!(format!("{value:?}")));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.add(field, json!(value));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.add(field, json!(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.add(field, json!(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.add(field, json!(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.add(field, json!(value));
    }
}

fn level(level: Level) -> (Known, &'static str) {
    match level {
        Level::ERROR => (Known::Error, "error"),
        Level::WARN => (Known::Warn, "warn"),
        Level::INFO => (Known::Info, "info"),
        _ => (Known::Debug, "debug"),
    }
}

impl<S: Subscriber> Layer<S> for Lines {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let about = event.metadata();
        let mut fields = Fields::default();
        let (name, message) = if about.target().starts_with(OURS) {
            event.record(&mut fields);
            (fields.take("event"), fields.take("message"))
        } else {
            fields.0.insert("source".into(), json!(about.target()));
            (Some("library_event".into()), None)
        };
        let (level, word) = level(*about.level());
        let line = self.origin.line(&Event {
            time: chrono::Utc::now(),
            level: word,
            name: name.as_deref().unwrap_or("unnamed"),
            message: message.as_deref().unwrap_or_default(),
            fields: &fields.0,
        });
        self.outlet.send(level, line);
    }
}
