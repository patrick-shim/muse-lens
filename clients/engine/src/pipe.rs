//! One bounded inherited pipe stream, with explicit acknowledgement ownership.
use crate::{
    error::{Error, Kind, Result},
    progress::{Progress, Update},
    recovery::CooldownReadiness,
    strict_json,
    wake::{self, Instant, timeout_at},
};
use chrono::{DateTime, Utc};
use muselens_core::{
    contracts::updates::SERVER_UPDATING,
    situations::{News, Situation},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Mutex;
#[cfg(unix)]
#[path = "pipe/unix.rs"]
mod transport;
#[cfg(windows)]
#[path = "pipe/windows.rs"]
mod transport;
const MAX_FRAME: usize = 1_048_576;
const MAX_PROFILES_FRAME: usize = 4_194_304;
#[derive(Clone, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub v: u8,
    #[serde(rename = "type")]
    pub frame_type: String,
    pub agent_name: Option<String>,
    pub enrollment_code: Option<String>,
}
/// The app wants to replace itself with its next version.
fn update_signal(frame: &Value) -> bool {
    *frame == json!({"v":1,"type":"make_way"})
}
/// The app passes on the system's signal that the computer woke.
fn wake_signal(frame: &Value) -> Option<DateTime<Utc>> {
    let at = frame["at"].as_i64()?;
    (*frame == json!({"v":1,"type":"woke","at":at}))
        .then(|| DateTime::from_timestamp_millis(at))
        .flatten()
}
pub struct NativePipe {
    trace: Option<crate::trace::TraceSink>,
    io: transport::Transport,
    writer: Mutex<()>,
    command: Mutex<()>,
    next_id: AtomicU64,
    generation: AtomicU64,
    expired: Mutex<BTreeSet<(u64, u64)>>,
    broken: AtomicBool,
    app_update: AtomicBool,
    progress: Mutex<Option<Progress>>,
}
impl NativePipe {
    /// Speaks over the inherited standard streams. A `stop` frame cancels the run
    /// where the system has no signal for it.
    pub fn inherited(cancellation: crate::lease::Cancellation) -> Result<Arc<Self>> {
        Ok(Self::over(
            transport::Transport::inherited(cancellation)?,
            crate::trace::TraceSink::inherited(),
        ))
    }
    #[cfg(unix)]
    pub fn from_descriptors(
        input: std::os::fd::OwnedFd,
        output: std::os::fd::OwnedFd,
    ) -> Result<Arc<Self>> {
        Ok(Self::over(
            transport::Transport::descriptors(input, output)?,
            None,
        ))
    }
    fn over(io: transport::Transport, trace: Option<crate::trace::TraceSink>) -> Arc<Self> {
        Arc::new(Self {
            trace,
            io,
            writer: Mutex::new(()),
            command: Mutex::new(()),
            next_id: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            expired: Mutex::new(BTreeSet::new()),
            broken: AtomicBool::new(false),
            app_update: AtomicBool::new(false),
            progress: Mutex::new(None),
        })
    }
    pub fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }
    pub fn trace_context(&self, context: Value) {
        if let Some(trace) = &self.trace {
            trace.context(context);
        }
    }
    pub fn trace_post(&self, shortcode: &str, slide: Option<u64>) {
        if let Some(trace) = &self.trace {
            trace.post(shortcode, slide);
        }
    }
    pub fn trace(
        &self,
        stage: &str,
        event: &str,
        level: &str,
        context: Value,
        facts: Value,
        duration: Option<Duration>,
    ) {
        if let Some(trace) = &self.trace {
            trace.emit(stage, event, level, context, facts, duration);
        }
    }
    fn failed(&self) -> Error {
        self.broken.store(true, Ordering::SeqCst);
        Error::new(Kind::Pipe)
    }
    async fn write_frame(&self, value: &Value, deadline: Instant) -> Result<()> {
        let _guard = timeout_at(deadline, self.writer.lock())
            .await
            .map_err(|_| self.failed())?;
        let mut bytes = serde_json::to_vec(value).map_err(|_| self.failed())?;
        bytes.push(b'\n');
        let limit = if value["type"] == "profiles" {
            MAX_PROFILES_FRAME
        } else {
            MAX_FRAME
        };
        if bytes.len() > limit {
            return Err(self.failed());
        }
        self.io
            .write(bytes, deadline)
            .await
            .map_err(|_| self.failed())
    }
    async fn read_frame(&self, deadline: Instant) -> Result<Value> {
        match self.io.read(deadline).await {
            Err(error) if error.kind != Kind::PipeTimeout => Err(self.failed()),
            result => result,
        }
    }
    pub async fn configuration(&self) -> Result<Configuration> {
        let value = self
            .read_frame(Instant::now() + Duration::from_secs(10))
            .await?;
        let config: Configuration = serde_json::from_value(value).map_err(|_| self.failed())?;
        if config.v != 1
            || config.frame_type != "config"
            || config
                .agent_name
                .as_ref()
                .is_some_and(|v| v.is_empty() || v.len() > 128)
            || config.enrollment_code.as_ref().is_some_and(|v| {
                !(32..=256).contains(&v.len()) || !v.bytes().all(|c| (33..=126).contains(&c))
            })
        {
            return Err(self.failed());
        }
        Ok(config)
    }
    pub async fn request(
        &self,
        generation: u64,
        op: &str,
        args: Value,
        seconds: f64,
    ) -> Result<String> {
        if self.broken.load(Ordering::SeqCst)
            || !seconds.is_finite()
            || !(0.1..=600.0).contains(&seconds)
            || !args.is_object()
        {
            return Err(Error::new(Kind::Pipe));
        }
        // These need no open browser session.
        let processing = matches!(op, "processing_readiness" | "analyze_image" | "pace_facts");
        if (processing && generation != 0)
            || (!processing
                && (generation == 0
                    || !matches!(
                        op,
                        "begin" | "evaluate" | "navigate" | "reload" | "replace" | "close"
                    )))
        {
            return Err(Error::new(Kind::Pipe));
        }
        let _guard = self.command.lock().await;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        self.trace(
            "browser",
            "begin",
            "info",
            json!({"request_id":id,"generation":generation}),
            json!({"operation":op,"phase":"request","budget_ms":(seconds*1000.0).round() as u64}),
            None,
        );
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        self.write_frame(&json!({"v":1,"type":"request","id":id,"generation":generation,"op":op,"args":args,"timeout":seconds}),deadline).await?;
        loop {
            let response = match self.read_frame(deadline).await {
                Ok(v) => v,
                Err(e) => {
                    if e.kind == Kind::PipeTimeout {
                        let mut expired = self.expired.lock().await;
                        expired.insert((id, generation));
                        if expired.len() > 128 {
                            return Err(self.failed());
                        }
                        if op == "analyze_image" {
                            return Err(Error::new(Kind::Analysis));
                        }
                    }
                    return Err(e);
                }
            };
            if let Some(at) = wake_signal(&response) {
                wake::signal(at);
                continue;
            }
            if update_signal(&response) {
                self.app_update.store(true, Ordering::SeqCst);
                continue;
            }
            let rid = response["id"].as_u64().ok_or_else(|| self.failed())?;
            let rgen = response["generation"]
                .as_u64()
                .ok_or_else(|| self.failed())?;
            if response["v"].as_u64() != Some(1) || response["type"] != "response" {
                return Err(self.failed());
            }
            if self.expired.lock().await.remove(&(rid, rgen)) {
                continue;
            }
            if rid != id || rgen != generation {
                return Err(self.failed());
            }
            let ok = response["ok"].as_bool().ok_or_else(|| self.failed())?;
            let object = response.as_object().ok_or_else(|| self.failed())?;
            let expected = if ok {
                ["v", "type", "id", "generation", "ok", "result"]
            } else {
                ["v", "type", "id", "generation", "ok", "code"]
            };
            if object.len() != expected.len() || expected.iter().any(|k| !object.contains_key(*k)) {
                return Err(self.failed());
            }
            if ok {
                return response["result"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| self.failed());
            }
            let code = response["code"].as_str().ok_or_else(|| self.failed())?;
            if code.is_empty()
                || code.len() > 64
                || !code.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                return Err(self.failed());
            }
            if code == "post_route_refused" && op == "navigate" {
                return Err(Error::post_route_refused());
            }
            return Err(Error::new(match code {
                "processing_failed" | "timeout" | "command_timeout" if op == "analyze_image" => {
                    Kind::Analysis
                }
                "timeout" | "command_timeout" => Kind::PipeTimeout,
                "cancelled" => Kind::Stopped,
                "navigation_failed" => Kind::Navigation,
                _ => Kind::Pipe,
            }));
        }
    }
    /// Something that only a developer wants to know.
    pub async fn event(&self, message: &str, warning: bool) -> Result<()> {
        self.tell(None, message, warning).await
    }
    async fn tell(
        &self,
        news: Option<(News, Option<u64>)>,
        message: &str,
        warning: bool,
    ) -> Result<()> {
        if message.len() > 512
            || message.chars().any(|c| c.is_control())
            || regex::Regex::new(r"(?i)https?://|iga1\.|bearer\s|cookie\s*[=:]")
                .map_err(crate::error::protocol)?
                .is_match(message)
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut frame = json!({"v":1,"type":"event","level":if warning{"warning"}else{"info"},"message":message});
        if let Some((news, count)) = news {
            frame["news"] = news.name().into();
            if let Some(count) = count {
                frame["count"] = count.into();
            }
        }
        self.write_frame(&frame, Instant::now() + Duration::from_secs(5))
            .await
    }
    /// Something that the owner wants to know, by its name. `message` is for the log.
    pub async fn news(
        &self,
        news: News,
        count: Option<u64>,
        message: &str,
        warning: bool,
    ) -> Result<()> {
        self.tell(Some((news, count)), message, warning).await
    }
    /// What happens to one photo right now. The screen only shows it, so work never depends
    /// on whether it arrived.
    pub async fn show_photo(&self, photo: &crate::shown::Photo<'_>) {
        let _ = self
            .write_frame(&photo.frame(), Instant::now() + Duration::from_secs(5))
            .await;
    }
    pub async fn show_pause(&self, reason: crate::shown::Pause, length: Duration) {
        let frame = json!({"v":1,"type":"pause","reason":reason.as_str(),"seconds":length.as_secs_f64().ceil() as u64});
        let _ = self
            .write_frame(&frame, Instant::now() + Duration::from_secs(5))
            .await;
    }
    /// Whether the app waits for a pause of this run to install its next version.
    pub(crate) fn app_waits(&self) -> bool {
        self.app_update.load(Ordering::SeqCst)
    }
    pub async fn claim_wait(&self, reason: Option<&str>) -> Result<()> {
        if reason.is_some_and(|reason| {
            !matches!(
                reason,
                "browser_busy"
                    | "campaign_waiting"
                    | "claim_archive_unavailable"
                    | "claim_archive_disabled"
                    | "claim_profile_unavailable"
                    | "claim_processing"
                    | "claim_not_due"
                    | "claim_paused"
                    | "server_unreachable"
                    | SERVER_UPDATING
            )
        }) {
            return Err(Error::new(Kind::Protocol));
        }
        self.write_frame(
            &json!({"v":1,"type":"claim_wait","reason":reason}),
            Instant::now() + Duration::from_secs(5),
        )
        .await
    }
    pub async fn profiles(
        &self,
        profiles: Value,
        recovery: Value,
        saved_runs: Value,
        can_save_current: bool,
        cooldown_readiness: CooldownReadiness,
    ) -> Result<()> {
        self.write_frame(
            &json!({"v":1,"type":"profiles","profiles":profiles,"recovery":recovery,"saved_runs":saved_runs,"can_save_current":can_save_current,"cooldown_readiness":cooldown_readiness}),
            Instant::now() + Duration::from_secs(5),
        )
        .await
    }
    pub async fn processing(
        &self,
        provider: &str,
        settings: Option<&muselens_core::media::PersonFilter>,
    ) -> Result<()> {
        if !matches!(provider, "onnx_cpu" | "onnx_cuda" | "onnx_coreml") {
            return Err(Error::new(Kind::Protocol));
        }
        if let Some(settings) = settings {
            settings.validate()?;
        }
        self.write_frame(
            &json!({"v":1,"type":"processing","snapshot":{
                "provider":provider,
                "confidence_threshold":settings.map(|settings| settings.confidence_threshold),
                "uncertain_threshold":settings.and_then(|settings| settings.uncertain_threshold),
                "device":settings.map(|settings| settings.device.as_str())
            }}),
            Instant::now() + Duration::from_secs(5),
        )
        .await
    }
    pub async fn begin_progress(&self, profile: &str, folder: Option<&str>) -> Result<()> {
        let mut progress = self.progress.lock().await;
        let next = Progress::new(profile, folder)?;
        self.write_frame(
            &json!({"v":1,"type":"progress","snapshot":next.snapshot()}),
            Instant::now() + Duration::from_secs(5),
        )
        .await?;
        *progress = Some(next);
        Ok(())
    }
    pub async fn progress(&self, update: Update<'_>) -> Result<()> {
        let mut state = self.progress.lock().await;
        let Some(progress) = state.as_mut() else {
            return Ok(());
        };
        if progress.update(update)? {
            self.write_frame(
                &json!({"v":1,"type":"progress","snapshot":progress.snapshot()}),
                Instant::now() + Duration::from_secs(5),
            )
            .await?;
        }
        Ok(())
    }
    /// The end of the work. A run that was not completed names its situation.
    pub async fn result(
        &self,
        stands: Option<Situation>,
        message: &str,
        summary: &BTreeMap<String, u64>,
    ) -> Result<()> {
        let mut frame = json!({"v":1,"type":"result","ok":stands.is_none(),"message":message,"summary":summary});
        if let Some(situation) = stands {
            frame["situation"] = situation.name().into();
        }
        self.write_frame(&frame, Instant::now() + Duration::from_secs(5))
            .await
    }
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rustix::io::dup;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    fn duplex() -> (Arc<NativePipe>, tokio::net::UnixStream) {
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = dup(&engine).unwrap();
        let engine = NativePipe::from_descriptors(engine.into(), output).unwrap();
        (engine, tokio::net::UnixStream::from_std(native).unwrap())
    }
    async fn read(reader: &mut BufReader<tokio::net::UnixStream>) -> Value {
        let mut text = String::new();
        reader.read_line(&mut text).await.unwrap();
        serde_json::from_str(&text).unwrap()
    }
    async fn reply(reader: &mut BufReader<tokio::net::UnixStream>, frame: &Value, value: &str) {
        let bytes=serde_json::to_vec(&json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":value})).unwrap();
        reader.get_mut().write_all(&bytes).await.unwrap();
        reader.get_mut().write_all(b"\n").await.unwrap();
    }
    #[tokio::test]
    async fn download_configuration_and_browser_protocol_reject_removed_capabilities() {
        for removed_field in [false, true] {
            let (pipe, mut native) = duplex();
            let mut frame = json!({"v":1,"type":"config","agent_name":"download_fixture"});
            if removed_field {
                frame["post_likes"] = Value::Null;
            }
            let mut bytes = serde_json::to_vec(&frame).unwrap();
            bytes.push(b'\n');
            let (sent, result) = tokio::join!(native.write_all(&bytes), pipe.configuration());
            sent.unwrap();
            if removed_field {
                assert_eq!(result.err().unwrap().kind, Kind::Pipe);
            } else {
                let configuration = result.unwrap();
                assert_eq!(
                    configuration.agent_name.as_deref(),
                    Some("download_fixture")
                );
                assert!(configuration.enrollment_code.is_none());
            }
        }

        let (pipe, native) = duplex();
        let peer = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let request = read(&mut reader).await;
            assert_eq!(request["op"], "begin");
            assert_eq!(request["args"]["profile"], "download_fixture");
            reply(&mut reader, &request, "ready").await;
            request
        });
        let generation = pipe.next_generation();
        assert_eq!(
            pipe.request(generation, "post_like_permission", json!({}), 0.1)
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
        assert_eq!(pipe.next_id.load(Ordering::SeqCst), 0);
        assert_eq!(
            pipe.request(
                generation,
                "begin",
                json!({"profile":"download_fixture"}),
                1.0
            )
            .await
            .unwrap(),
            "ready"
        );
        assert_eq!(peer.await.unwrap()["id"], 1);
    }
    #[tokio::test]
    async fn pinned_folder_survives_progress_updates_and_invalid_folder_is_omitted() {
        let (pipe, native) = duplex();
        let mut reader = BufReader::new(native);
        pipe.begin_progress("fixture_profile", Some("뷰티 사진"))
            .await
            .unwrap();
        let initial = read(&mut reader).await;
        assert_eq!(initial["snapshot"]["folder"], "뷰티 사진");
        pipe.progress(Update::Phase(crate::progress::Phase::Posts))
            .await
            .unwrap();
        let posts = read(&mut reader).await;
        assert_eq!(posts["snapshot"]["folder"], "뷰티 사진");

        for unavailable in [
            Some("/Volumes/private"),
            Some("  사진"),
            Some("e\u{301}"),
            None,
        ] {
            pipe.begin_progress("other_profile", unavailable)
                .await
                .unwrap();
            let reset = read(&mut reader).await;
            assert_eq!(reset["snapshot"]["profile"], "other_profile");
            assert!(reset["snapshot"].get("folder").is_none());
        }
    }
    #[tokio::test]
    async fn only_outbound_profiles_admit_large_frames() {
        let (pipe, native) = duplex();
        let mut reader = BufReader::new(native);
        let folder = "가".repeat(85);
        assert_eq!(folder.len(), 255);
        let profiles: Vec<_> = (1..=10_000)
            .map(|i| {
                json!({"id":i,"username":format!("fixture_profile_name__{i:08}"),"folder":folder})
            })
            .collect();
        let (sent, frame) = tokio::join!(
            pipe.profiles(
                json!(profiles),
                Value::Null,
                json!([]),
                false,
                CooldownReadiness::Blocked,
            ),
            async {
                let mut line = String::new();
                timeout_at(
                    Instant::now() + Duration::from_secs(6),
                    reader.read_line(&mut line),
                )
                .await
                .unwrap()
                .unwrap();
                line
            }
        );
        sent.unwrap();
        assert!(frame.len() > MAX_FRAME && frame.len() <= MAX_PROFILES_FRAME);
        let frame = serde_json::from_str::<Value>(&frame).unwrap();
        assert_eq!(frame["profiles"].as_array().unwrap().len(), 10_000);
        assert_eq!(frame["profiles"][9_999]["folder"], folder);

        let (pipe, _native) = duplex();
        let oversized = json!({"v":1,"type":"result","message":"a".repeat(MAX_FRAME)});
        assert_eq!(
            pipe.write_frame(&oversized, Instant::now() + Duration::from_secs(1))
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
        let (pipe, _native) = duplex();
        let oversized = json!({"v":1,"type":"profiles","profiles":"a".repeat(MAX_PROFILES_FRAME)});
        assert_eq!(
            pipe.write_frame(&oversized, Instant::now() + Duration::from_secs(1))
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
        let (pipe, mut native) = duplex();
        let input = "a".repeat(MAX_FRAME);
        let (sent, rejected) =
            tokio::join!(native.write_all(input.as_bytes()), pipe.configuration());
        sent.unwrap();
        assert_eq!(rejected.err().unwrap().kind, Kind::Pipe);
    }
    #[tokio::test]
    async fn analysis_operational_failures_preserve_cancellation_and_protocol_guards() {
        for (op, code, corruption, expected) in [
            ("analyze_image", "processing_failed", 0, Kind::Analysis),
            ("analyze_image", "timeout", 0, Kind::Analysis),
            ("analyze_image", "command_timeout", 0, Kind::Analysis),
            ("analyze_image", "cancelled", 0, Kind::Stopped),
            ("processing_readiness", "processing_failed", 0, Kind::Pipe),
            ("analyze_image", "processing_failed", 1, Kind::Pipe),
            ("analyze_image", "processing_failed", 2, Kind::Pipe),
        ] {
            let (engine, native) = duplex();
            let peer = tokio::spawn(async move {
                let mut reader = BufReader::new(native);
                let request = read(&mut reader).await;
                let mut frame = json!({"v":1,"type":"response","id":request["id"],"generation":0,"ok":false,"code":code});
                if corruption == 1 {
                    frame["id"] = json!(999);
                }
                if corruption == 2 {
                    frame["unexpected"] = json!(true);
                }
                let mut bytes = serde_json::to_vec(&frame).unwrap();
                bytes.push(b'\n');
                reader.get_mut().write_all(&bytes).await.unwrap();
            });
            assert_eq!(
                engine
                    .request(0, op, json!({}), 1.0)
                    .await
                    .unwrap_err()
                    .kind,
                expected
            );
            if corruption != 0 {
                assert!(engine.broken.load(Ordering::SeqCst));
            }
            peer.await.unwrap();
        }
    }
    #[tokio::test]
    async fn analysis_deadline_retains_late_response_fencing() {
        let (engine, native) = duplex();
        let peer = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let first = read(&mut reader).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            reply(&mut reader, &first, "late-analysis").await;
            let next = read(&mut reader).await;
            reply(&mut reader, &next, "current-readiness").await;
        });
        assert_eq!(
            engine
                .request(0, "analyze_image", json!({}), 0.1)
                .await
                .unwrap_err()
                .kind,
            Kind::Analysis
        );
        assert_eq!(
            crate::browser::workflow::recoverable(&Error::new(Kind::Analysis)),
            Some(("analysis", "analysis_failed"))
        );
        assert_eq!(
            engine
                .request(0, "processing_readiness", json!({}), 1.0)
                .await
                .unwrap(),
            "current-readiness"
        );
        peer.await.unwrap();
    }
    #[tokio::test]
    async fn trace_request_join_matches_the_real_primary_request_without_exporting_args() {
        let (primary, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let (diagnostic, trace_reader) = std::os::unix::net::UnixStream::pair().unwrap();
        trace_reader.set_nonblocking(true).unwrap();
        let sink = crate::trace::TraceSink::from_descriptor(diagnostic.into()).unwrap();
        let output = dup(&primary).unwrap();
        let pipe = NativePipe::over(
            transport::Transport::descriptors(primary.into(), output).unwrap(),
            Some(sink),
        );
        let identity = uuid::Uuid::new_v4();
        pipe.trace_context(
            json!({"campaign_id":identity,"job_id":identity,"run_id":identity,"profile":"fixture"}),
        );
        pipe.trace_post("FixtureOne", Some(3));
        let peer = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let request = read(&mut reader).await;
            assert_eq!(request["args"]["script"], "PRIVATE_SCRIPT_CANARY");
            reply(&mut reader, &request, "primary_result").await;
            request
        });
        assert_eq!(
            pipe.request(
                2,
                "evaluate",
                json!({"script":"PRIVATE_SCRIPT_CANARY"}),
                1.0
            )
            .await
            .unwrap(),
            "primary_result"
        );
        let request = peer.await.unwrap();
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(trace_reader).unwrap());
        let diagnostic = tokio::time::timeout(Duration::from_secs(1), read(&mut reader))
            .await
            .unwrap();
        assert_eq!(diagnostic["type"], "trace");
        assert_eq!(diagnostic["context"]["request_id"], request["id"]);
        assert_eq!(diagnostic["context"]["generation"], request["generation"]);
        assert_eq!(diagnostic["context"]["run_id"], identity.to_string());
        assert_eq!(diagnostic["context"]["shortcode"], "FixtureOne");
        assert_eq!(diagnostic["context"]["slide"], 3);
        assert_eq!(diagnostic["facts"]["operation"], "evaluate");
        assert_eq!(diagnostic["facts"]["phase"], "request");
        assert_eq!(diagnostic["facts"]["budget_ms"], 1000);
        let bytes = serde_json::to_string(&diagnostic).unwrap();
        assert!(
            !bytes.contains("PRIVATE")
                && !bytes.contains("script")
                && !bytes.contains("primary_result")
        );
    }
    #[tokio::test]
    async fn known_late_ack_cannot_satisfy_next_request() {
        let (engine, native) = duplex();
        let native = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let first = read(&mut reader).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            reply(&mut reader, &first, "late").await;
            let next = read(&mut reader).await;
            reply(&mut reader, &next, "current").await;
        });
        assert_eq!(
            engine
                .request(1, "evaluate", json!({"script":"first"}), 0.1)
                .await
                .unwrap_err()
                .kind,
            Kind::PipeTimeout
        );
        assert_eq!(
            engine
                .request(1, "evaluate", json!({"script":"second"}), 1.0)
                .await
                .unwrap(),
            "current"
        );
        native.await.unwrap();
    }
    #[tokio::test]
    async fn malformed_known_late_identity_is_refused() {
        let (engine, native) = duplex();
        let native = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let first = read(&mut reader).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            let bytes = serde_json::to_vec(
                &json!({"v":0,"type":"invalid","id":first["id"],"generation":first["generation"]}),
            )
            .unwrap();
            reader.get_mut().write_all(&bytes).await.unwrap();
            reader.get_mut().write_all(b"\n").await.unwrap();
        });
        assert_eq!(
            engine
                .request(1, "evaluate", json!({"script":"first"}), 0.1)
                .await
                .unwrap_err()
                .kind,
            Kind::PipeTimeout
        );
        assert_eq!(
            engine
                .request(1, "evaluate", json!({"script":"second"}), 1.0)
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
        native.await.unwrap();
    }
    #[tokio::test]
    async fn partial_frame_timeout_poisoning_prevents_another_mutation() {
        let (engine, _native) = duplex();
        let error = engine
            .request(1, "evaluate", json!({"script":"x".repeat(800000)}), 0.1)
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Pipe);
        assert_eq!(
            engine
                .request(1, "close", json!({}), 0.1)
                .await
                .unwrap_err()
                .kind,
            Kind::Pipe
        );
    }
    #[tokio::test]
    async fn diagnostics_refuse_secret_shaped_text() {
        let (engine, _native) = duplex();
        for text in [
            "download https://signed.example/?secret",
            "Authorization Bearer test",
            "cookie=private",
            "iga1.private",
        ] {
            assert!(engine.event(text, false).await.is_err());
        }
    }
}
