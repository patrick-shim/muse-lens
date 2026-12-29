//! What a test makes the server write to its log.
use std::{
    collections::BTreeMap,
    fmt::Debug,
    sync::{Arc, Mutex},
};
use tracing::{Event, Metadata, Subscriber, field::Field, span};

#[derive(Clone, Default)]
pub(crate) struct LogLines(Arc<Mutex<Vec<BTreeMap<String, String>>>>);
impl LogLines {
    /// The lines with this name, since the last time.
    pub(crate) fn take(&self, name: &str) -> Vec<BTreeMap<String, String>> {
        let mut lines = std::mem::take(&mut *self.0.lock().unwrap());
        lines.retain(|line| line["event"] == name);
        lines
    }
}
struct Line(BTreeMap<String, String>);
impl tracing::field::Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.insert(field.name().into(), format!("{value:?}"));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }
}
impl Subscriber for LogLines {
    fn enabled(&self, about: &Metadata<'_>) -> bool {
        about.is_event() && about.target().starts_with("muselens")
    }
    fn event(&self, event: &Event<'_>) {
        let mut line = Line(BTreeMap::new());
        event.record(&mut line);
        line.0
            .insert("level".into(), event.metadata().level().to_string());
        self.0.lock().unwrap().push(line.0);
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}
