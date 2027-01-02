//! Auxiliary diagnostics on stderr. No authority, primary transport or storage ownership.
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

/// From now on a panic is told to the app, which writes it to the log: where it was and in
/// which thread. Its own words may quote data, so they are left out, and so are the folders
/// of the computer that built the program.
pub fn report_panics() {
    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map_or_else(String::new, |at| place(at.file(), at.line()));
        let thread = std::thread::current();
        let line =
            json!({"v":1,"type":"panic","place":place,"thread":thread.name().unwrap_or("unnamed")});
        let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
    }));
}
fn place(file: &str, line: u32) -> String {
    let parts: Vec<_> = file.split(['/', '\\']).collect();
    // From the folder of its program on. Files outside a `src` keep their last three parts.
    let start = parts.iter().rposition(|part| *part == "src").map_or_else(
        || parts.len().saturating_sub(3),
        |source| source.saturating_sub(1),
    );
    let end = parts[start..].join("/");
    format!("{end}:{line}")
}

fn contract() -> Option<&'static Value> {
    static CONTRACT: OnceLock<Option<Value>> = OnceLock::new();
    CONTRACT
        .get_or_init(|| serde_json::from_str(crate::base::host_files::TRACE_CONTRACT).ok())
        .as_ref()
}
fn member(values: &Value, value: &str) -> bool {
    values
        .as_array()
        .is_some_and(|values| values.iter().any(|v| v.as_str() == Some(value)))
}
fn bounded_integer(value: &Value, range: &Value) -> bool {
    value.as_i64().is_some_and(|n| {
        range[0].as_i64().is_some_and(|min| n >= min)
            && range[1].as_i64().is_some_and(|max| n <= max)
    })
}
/// Where a message broke its contract: names of fields, never what stood in them.
fn is_place(value: &str) -> bool {
    (1..=120).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.:".contains(&c))
}
fn context_valid(value: &Value, spec: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(key, value)| {
            if member(&spec["uuid"], key) {
                return value.as_str().is_some_and(|v| {
                    uuid::Uuid::parse_str(v).is_ok_and(|id| !id.is_nil() && id.to_string() == v)
                });
            }
            if member(&spec["profile"], key) {
                return value.as_str().is_some_and(|v| {
                    !v.is_empty()
                        && v.len() <= 30
                        && v != "."
                        && v != ".."
                        && v.bytes().all(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || b"._".contains(&c)
                        })
                });
            }
            if member(&spec["shortcode"], key) {
                return value.as_str().is_some_and(|v| {
                    !v.is_empty()
                        && v.len() <= 64
                        && v.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                });
            }
            spec["integers"]
                .get(key)
                .is_some_and(|range| bounded_integer(value, range))
        })
    })
}
fn encode(
    stage: &str,
    event: &str,
    level: &str,
    context: Value,
    facts: Value,
    duration: Option<Duration>,
) -> Option<Vec<u8>> {
    let spec = contract()?;
    if !member(&spec["stages"], stage)
        || !member(&spec["events"], event)
        || !member(&spec["levels"], level)
        || !context_valid(&context, &spec["context"])
    {
        return None;
    }
    let fields = facts.as_object()?;
    if fields.len() > 32
        || !fields.iter().all(|(key, value)| {
            if member(&spec["facts"]["booleans"], key) {
                return value.is_boolean();
            }
            if let Some(range) = spec["facts"]["integers"].get(key) {
                return bounded_integer(value, range);
            }
            if member(&spec["facts"]["places"], key) {
                return value.as_str().is_some_and(is_place);
            }
            spec["facts"]["enums"]
                .get(key)
                .is_some_and(|values| value.as_str().is_some_and(|v| member(values, v)))
        })
    {
        return None;
    }
    let mut frame = json!({"v":1,"type":"trace","stage":stage,"event":event,"level":level,"context":context,"facts":facts});
    if let Some(duration) = duration {
        frame["duration_ms"] = json!(duration.as_millis().min(86_400_000) as u64);
    }
    let mut bytes = serde_json::to_vec(&frame).ok()?;
    bytes.push(b'\n');
    (bytes.len() <= spec["max_frame_bytes"].as_u64()? as usize).then_some(bytes)
}

#[derive(Clone)]
pub struct TraceSink {
    regular: mpsc::Sender<Vec<u8>>,
    failures: mpsc::Sender<Vec<u8>>,
    context: Arc<RwLock<Value>>,
    dropped: Arc<AtomicU64>,
}
impl TraceSink {
    /// A sink and what its writer reads: failures first, then the rest.
    fn channels() -> (Self, Lines) {
        let (regular, normal) = mpsc::channel(128);
        let (failures, urgent) = mpsc::channel(16);
        let dropped = Arc::new(AtomicU64::new(0));
        let lines = Lines {
            normal,
            urgent,
            dropped: dropped.clone(),
        };
        let sink = Self {
            regular,
            failures,
            context: Arc::new(RwLock::new(json!({}))),
            dropped,
        };
        (sink, lines)
    }
    pub fn context(&self, value: Value) {
        if !contract().is_some_and(|spec| context_valid(&value, &spec["context"])) {
            return;
        }
        if let Ok(mut context) = self.context.write() {
            *context = value;
        }
    }
    pub fn post(&self, shortcode: &str, slide: Option<u64>) {
        if let Ok(mut context) = self.context.write()
            && let Some(fields) = context.as_object_mut()
        {
            fields.remove("shortcode");
            fields.remove("slide");
            fields.insert("shortcode".into(), json!(shortcode));
            if let Some(slide) = slide {
                fields.insert("slide".into(), json!(slide));
            }
        }
    }
    pub fn emit(
        &self,
        stage: &str,
        event: &str,
        level: &str,
        extra: Value,
        facts: Value,
        duration: Option<Duration>,
    ) {
        let Some(mut context) = self.context.read().ok().map(|context| context.clone()) else {
            return;
        };
        let Some(extra) = extra.as_object() else {
            return;
        };
        let Some(base) = context.as_object_mut() else {
            return;
        };
        base.extend(
            extra
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        let Some(bytes) = encode(stage, event, level, context.clone(), facts, duration) else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let lost = self.dropped.swap(0, Ordering::Relaxed).min(1_000_000_000);
        if lost > 0
            && let Some(notice) = encode(
                "lifecycle",
                "observe",
                "warning",
                context,
                json!({"dropped_count":lost,"outcome":"suppressed"}),
                None,
            )
            && self.failures.try_send(notice).is_err()
        {
            self.dropped.fetch_add(lost, Ordering::Relaxed);
        }
        let queue = if level == "info" {
            &self.regular
        } else {
            &self.failures
        };
        if queue.try_send(bytes).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}
struct Lines {
    normal: mpsc::Receiver<Vec<u8>>,
    urgent: mpsc::Receiver<Vec<u8>>,
    dropped: Arc<AtomicU64>,
}
impl Lines {
    async fn next(&mut self) -> Option<Vec<u8>> {
        tokio::select! {
            biased;
            Some(line) = self.urgent.recv() => Some(line),
            Some(line) = self.normal.recv() => Some(line),
            else => None,
        }
    }
    fn lost(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn kind(kind: crate::base::error::Kind) -> &'static str {
    use crate::base::error::Kind;
    match kind {
        Kind::Bootstrap | Kind::DiskFull | Kind::ConnectionCode => "bootstrap",
        Kind::Protocol => "protocol",
        Kind::Transport | Kind::Service | Kind::StorageAway => "processing",
        Kind::Authentication => "authentication",
        Kind::Conflict => "conflict",
        Kind::Busy | Kind::PreclaimWait => "busy",
        Kind::PaceWait => "pace_wait",
        Kind::AppUpdate | Kind::ServerUpdate => "update",
        Kind::ServerTooOld => "server_too_old",
        Kind::LeaseLost => "lease",
        Kind::Cancelled => "cancelled",
        Kind::Stopped => "stopped",
        Kind::Pipe => "pipe",
        Kind::PipeTimeout => "pipe_timeout",
        Kind::Navigation | Kind::NetworkAway => "navigation",
        Kind::EmptyDocument => "empty_document",
        Kind::Grid => "grid",
        Kind::ProfilePrivate => "profile_private",
        Kind::ProfileGone => "profile_gone",
        Kind::ProfileReplaced => "profile_replaced",
        Kind::Publication => "publication",
        Kind::Media => "media",
        Kind::PostFailureCeiling => "post_failure_ceiling",
        Kind::IncompleteWork => "incomplete_work",
        Kind::Download => "download",
        Kind::Validation => "validation",
        Kind::Login | Kind::OtherLogin => "login",
        Kind::Restriction | Kind::PageLanguage => "restriction",
        Kind::RateLimited => "rate_limited",
        _ => "unknown",
    }
}
/// The work only rests, or its owner wants it so. Nothing failed.
pub fn is_rest(kind: crate::base::error::Kind) -> bool {
    use crate::base::error::Kind;
    matches!(
        kind,
        Kind::PaceWait
            | Kind::PreclaimWait
            | Kind::AppUpdate
            | Kind::ServerUpdate
            | Kind::Stopped
            | Kind::Cancelled
    )
}
pub fn reason(value: &str) -> &str {
    if contract().is_some_and(|spec| member(&spec["facts"]["enums"]["reason"], value)) {
        value
    } else {
        "unclassified"
    }
}
#[cfg(all(test, unix))]
mod tests;
