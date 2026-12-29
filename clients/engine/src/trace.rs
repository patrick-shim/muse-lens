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
    let end = parts[parts.len().saturating_sub(3)..].join("/");
    format!("{end}:{line}")
}

fn contract() -> Option<&'static Value> {
    static CONTRACT: OnceLock<Option<Value>> = OnceLock::new();
    CONTRACT
        .get_or_init(|| serde_json::from_str(crate::host_files::TRACE_CONTRACT).ok())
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
pub fn kind(kind: crate::error::Kind) -> &'static str {
    use crate::error::Kind;
    match kind {
        Kind::Bootstrap | Kind::DiskFull | Kind::ConnectionCode => "bootstrap",
        Kind::Protocol => "protocol",
        Kind::Transport | Kind::Service | Kind::StorageAway => "processing",
        Kind::Authentication => "authentication",
        Kind::Conflict => "conflict",
        Kind::Busy => "unknown",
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
        Kind::Restriction => "restriction",
        Kind::RateLimited => "rate_limited",
        _ => "unknown",
    }
}
pub fn reason(value: &str) -> &str {
    if contract().is_some_and(|spec| member(&spec["facts"]["enums"]["reason"], value)) {
        value
    } else {
        "unclassified"
    }
}
#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn a_panic_names_its_file_without_the_folders_of_the_computer() {
        assert_eq!(
            super::place("src/browser/mod.rs", 7),
            "src/browser/mod.rs:7"
        );
        let place = super::place(r"C:\Users\a\registry\serde\src\lib.rs", 7);
        assert_eq!(place, "serde/src/lib.rs:7");
        assert_eq!(
            super::place("/home/a/engine/src/pipe.rs", 7),
            "engine/src/pipe.rs:7"
        );
    }
    use super::{unix::write_auxiliary, *};
    use rustix::io::write;
    use std::os::fd::OwnedFd;
    use tokio::io::unix::AsyncFd;
    #[test]
    fn ownership_skip_trace_reports_only_closed_decisions() {
        for value in [
            "ownership_skip_ineligible",
            "ownership_skip_owned",
            "ownership_skip_foreign_author",
            "ownership_skip_missing_author",
            "ownership_skip_possible_collaborator",
            "ownership_skip_document_unavailable",
            "ownership_skip_probe_unavailable",
        ] {
            assert!(
                encode(
                    "navigation",
                    "decision",
                    "info",
                    json!({"shortcode":"Fixture","generation":1}),
                    json!({"phase":"independent_owner","reason":value}),
                    None
                )
                .is_some()
            );
        }
        assert!(
            encode(
                "navigation",
                "decision",
                "info",
                json!({"shortcode":"Fixture"}),
                json!({"phase":"independent_owner","reason":"https://example.test/private"}),
                None
            )
            .is_none()
        );
    }
    #[test]
    fn finite_scope_trace_accepts_signed_geometry_and_open_coverage() {
        assert!(encode("discovery","observe","info",json!({"shortcode":"Candidate"}),json!({
            "phase":"grid_membership","reason":"tile_geometry","geometry_mask":4,
            "anchor_width":24000,"anchor_height":32000,"image_left_delta":-25,"detail_capped":0,
        }),None).is_some());
        assert!(encode("discovery","end","info",json!({}),json!({
            "phase":"response","coverage_closed":false,"unresolved_count":2,"outcome":"incomplete",
        }),None).is_some());
        assert!(
            encode(
                "discovery",
                "observe",
                "info",
                json!({}),
                json!({"image_left_delta":-1_000_000_001i64}),
                None
            )
            .is_none()
        );
        assert!(
            encode(
                "discovery",
                "observe",
                "info",
                json!({}),
                json!({"raw_geometry":"private"}),
                None
            )
            .is_none()
        );
    }
    #[test]
    fn canonical_trace_contract_rejects_private_and_untyped_values() {
        let good = encode(
            "carousel",
            "decision",
            "warning",
            json!({"shortcode":"FixtureOne","slide":2}),
            json!({"signature_equal":true,"reason":"unchanged_slide"}),
            Some(Duration::from_millis(15)),
        )
        .unwrap();
        assert!(good.len() < 8192);
        let value: Value = serde_json::from_slice(&good).unwrap();
        assert_eq!(value["duration_ms"], 15);
        for (stage, facts) in [
            (
                "discovery",
                json!({"mode":"bootstrap","profile_total":274,"scope_total":257,"observed_count":254}),
            ),
            (
                "discovery",
                json!({"phase":"grid_membership","reason":"wrapper_path","wrapper_depth":2,"wrapper_children":2,"sibling_kind":"empty_div"}),
            ),
            (
                "hash",
                json!({"operation":"calculate_hashes","hash_count":3,"hash_algorithms":"sha256_sha512_blake3","byte_size":123}),
            ),
            (
                "navigation",
                json!({"phase":"publication","resolver_stage":"preclose_article_moved","resolver_popup_code":1}),
            ),
            (
                "navigation",
                json!({"phase":"canonical_readiness","reason":"membership_main_missing"}),
            ),
            (
                "navigation",
                json!({"phase":"canonical_readiness","reason":"membership_metadata_missing"}),
            ),
            (
                "navigation",
                json!({"phase":"canonical_readiness","reason":"membership_marker_missing"}),
            ),
            (
                "navigation",
                json!({"phase":"canonical_readiness","reason":"membership_error_surface"}),
            ),
            (
                "navigation",
                json!({"phase":"anchor_search","mode":"profile_link","outcome":"exhausted",
                    "anchor_result":"not_found","search_stop":"bottom","search_scrolls":48,
                    "search_direction":"down","direction_reversed":true,"profile_reloaded":true,
                    "start_scroll_y":0,"start_grid_height":600,"end_scroll_y":999999999400u64,
                    "end_grid_height":1000000000000u64}),
            ),
            (
                "analysis",
                json!({"decision":"uncertain","weak_count":1,"error_count":0,"integrity_verified":true}),
            ),
            (
                "carousel",
                json!({"signature_equal":true,"raw_signature_equal":false,"phase":"carousel_revalidation"}),
            ),
            (
                "carousel",
                json!({"phase":"carousel_revalidation", "expected_signature_valid":true,
                    "actual_signature_valid":true, "expected_strong_count":0,
                    "actual_strong_count":0, "expected_fallback_count":2,
                    "actual_fallback_count":2, "expected_blob_count":1,
                    "actual_blob_count":1, "strong_match_count":0,
                    "fallback_match_count":1, "identity_match_count":1,
                    "expected_source_class":"fallback_only", "actual_source_class":"fallback_only"}),
            ),
        ] {
            assert!(encode(stage, "observe", "info", json!({}), facts, None).is_some());
        }
        for facts in [
            json!({"signature":"PRIVATE"}),
            json!({"reason":"https://PRIVATE"}),
            json!({"phase":"canonical_readiness","reason":"membership_main_missing PRIVATE_MEMBERSHIP_CANARY"}),
            json!({"resolver_stage":"PRIVATE_RESOLVER_CANARY"}),
            json!({"resolver_popup_code":100}),
            json!({"resolver_popup_code":"1"}),
            json!({"anchor_result":"raw_dom"}),
            json!({"search_stop":"https://PRIVATE"}),
            json!({"search_direction":"left"}),
            json!({"search_scrolls":1000001}),
            json!({"start_scroll_y":-1}),
            json!({"end_grid_height":1000000000001u64}),
            json!({"profile_reloaded":1}),
            json!({"byte_size":"123"}),
            json!({"next":1}),
            json!({"http_status":99}),
            json!({"sibling_kind":"untyped_dom"}),
            json!({"candidate_slot":3}),
            json!({"expected_signature_valid":1}),
            json!({"actual_blob_count":65537}),
            json!({"strong_match_count":-1}),
            json!({"expected_source_class":"blob:https://PRIVATE"}),
        ] {
            assert!(encode("carousel", "observe", "info", json!({}), facts, None).is_none());
        }
        for context in [
            json!({"token":"PRIVATE"}),
            json!({"profile":"https://PRIVATE"}),
            json!({"slide":0}),
            json!({"campaign_id":"bad"}),
        ] {
            assert!(encode("carousel", "observe", "info", context, json!({}), None).is_none());
        }
    }
    #[tokio::test]
    async fn bounded_auxiliary_backpressure_never_uses_primary_transport() {
        let (output, _unread) = std::os::unix::net::UnixStream::pair().unwrap();
        let sink = TraceSink::from_descriptor(output.into()).unwrap();
        for _ in 0..5000 {
            sink.emit(
                "carousel",
                "observe",
                "info",
                json!({}),
                json!({"next":true}),
                None,
            );
        }
        assert!(sink.dropped.load(Ordering::Relaxed) > 0);
        assert_eq!(sink.regular.max_capacity(), 128);
        assert_eq!(sink.failures.max_capacity(), 16);
    }
    #[tokio::test]
    async fn trace_context_is_correlated_and_post_change_clears_old_slide() {
        use tokio::io::AsyncBufReadExt;
        let (output, input) = std::os::unix::net::UnixStream::pair().unwrap();
        input.set_nonblocking(true).unwrap();
        let sink = TraceSink::from_descriptor(output.into()).unwrap();
        let id = uuid::Uuid::new_v4();
        sink.context(json!({"campaign_id":id,"job_id":id,"run_id":id,"profile":"fixture"}));
        sink.post("First", Some(2));
        sink.emit(
            "carousel",
            "observe",
            "info",
            json!({}),
            json!({"signature_equal":true,"raw_signature_equal":false}),
            None,
        );
        sink.post("Second", None);
        sink.emit(
            "carousel",
            "observe",
            "info",
            json!({}),
            json!({"next":false}),
            None,
        );
        let next_campaign = uuid::Uuid::new_v4();
        sink.context(json!({"campaign_id":next_campaign}));
        sink.emit(
            "server",
            "begin",
            "info",
            json!({}),
            json!({"operation":"job.claim"}),
            None,
        );
        let mut reader =
            tokio::io::BufReader::new(tokio::net::UnixStream::from_std(input).unwrap());
        let mut lines = Vec::new();
        for _ in 0..3 {
            let mut line = String::new();
            tokio::time::timeout(Duration::from_secs(1), reader.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
            lines.push(serde_json::from_str::<Value>(&line).unwrap());
        }
        assert_eq!(lines[0]["context"]["campaign_id"], id.to_string());
        assert_eq!(lines[0]["context"]["slide"], 2);
        assert_eq!(lines[1]["context"]["shortcode"], "Second");
        assert!(lines[1]["context"].get("slide").is_none());
        assert!(lines[0]["facts"].get("signature").is_none());
        assert_eq!(lines[2]["context"], json!({"campaign_id":next_campaign}));
        assert_eq!(lines[2]["facts"]["operation"], "job.claim");
    }
    #[tokio::test]
    async fn truncated_auxiliary_record_is_separated_from_the_next_valid_record() {
        use tokio::io::AsyncBufReadExt;
        let (output, input) = std::os::unix::net::UnixStream::pair().unwrap();
        output.set_nonblocking(true).unwrap();
        input.set_nonblocking(true).unwrap();
        let output = AsyncFd::new(OwnedFd::from(output)).unwrap();
        write(output.get_ref(), b"{\"v\":1,\"type\":\"trace\"").unwrap();
        let line = encode(
            "carousel",
            "fail",
            "warning",
            json!({}),
            json!({"reason":"unchanged_slide"}),
            None,
        )
        .unwrap();
        let mut truncated = true;
        assert!(write_auxiliary(&output, &line, &mut truncated).await);
        assert!(!truncated);
        let mut reader =
            tokio::io::BufReader::new(tokio::net::UnixStream::from_std(input).unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).await.unwrap();
        assert!(serde_json::from_str::<Value>(&first).is_err());
        let mut second = String::new();
        reader.read_line(&mut second).await.unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&second).unwrap()["facts"]["reason"],
            "unchanged_slide"
        );
    }
}
