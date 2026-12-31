//! One bounded inherited pipe stream, with explicit acknowledgement ownership.
pub mod alive;
use crate::{
    app::progress::{Progress, Update},
    base::{
        cooldown::CooldownReadiness,
        error::{Error, Kind, Result},
        strict_json,
    },
    waiting::wake::{self, Instant, timeout_at},
};
use chrono::{DateTime, Utc};
use muselens_core::{
    base::situations::{News, Situation},
    contracts::updates::SERVER_UPDATING,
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
    trace: Option<crate::base::trace::TraceSink>,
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
    pub fn inherited(
        cancellation: crate::waiting::cancellation::Cancellation,
    ) -> Result<Arc<Self>> {
        Ok(Self::over(
            transport::Transport::inherited(cancellation)?,
            crate::base::trace::TraceSink::inherited(),
        ))
    }
    #[cfg(all(test, unix))]
    pub fn from_descriptors(
        input: std::os::fd::OwnedFd,
        output: std::os::fd::OwnedFd,
    ) -> Result<Arc<Self>> {
        Ok(Self::over(
            transport::Transport::descriptors(input, output)?,
            None,
        ))
    }
    /// With a log beside it, as the app gives one.
    #[cfg(all(test, unix))]
    pub fn from_descriptors_with_log(
        input: std::os::fd::OwnedFd,
        output: std::os::fd::OwnedFd,
        log: std::os::fd::OwnedFd,
    ) -> Result<Arc<Self>> {
        Ok(Self::over(
            transport::Transport::descriptors(input, output)?,
            crate::base::trace::TraceSink::from_descriptor(log),
        ))
    }
    fn over(io: transport::Transport, trace: Option<crate::base::trace::TraceSink>) -> Arc<Self> {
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
                .is_some_and(|v| v.is_empty() || v.len() > 256)
            || config
                .enrollment_code
                .as_ref()
                .is_some_and(|v| !(1..=1024).contains(&v.len()) || v.chars().any(char::is_control))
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
                // Sent on to a page that is not of Instagram, such as a check of the account.
                "other_site" => Kind::Restriction,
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
            || regex::Regex::new(r"(?i)https?://|iga[12]\.|bearer\s|cookie\s*[=:]")
                .map_err(crate::base::error::protocol)?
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
    pub async fn show_photo(&self, photo: &crate::base::shown::Photo<'_>) {
        let _ = self
            .write_frame(&photo.frame(), Instant::now() + Duration::from_secs(5))
            .await;
    }
    /// See [`alive`].
    pub(crate) async fn alive(&self) {
        let _ = self
            .write_frame(
                &json!({"v":1,"type":"alive"}),
                Instant::now() + Duration::from_secs(5),
            )
            .await;
    }
    /// The number that the owner compares with the one on the server.
    pub(crate) async fn connecting(&self, digits: &str) -> Result<()> {
        self.write_frame(
            &json!({"v":1,"type":"connecting","digits":digits}),
            Instant::now() + Duration::from_secs(5),
        )
        .await
    }
    /// `list`: it is the list of the profile that rests, which has limits of its own.
    pub async fn show_pause(
        &self,
        reason: crate::base::shown::Pause,
        list: bool,
        length: Duration,
    ) {
        let mut frame = json!({"v":1,"type":"pause","reason":reason.as_str(),"seconds":length.as_secs_f64().ceil() as u64});
        if list {
            frame["list"] = json!(true);
        }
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
                    | "own_run_ending"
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
        settings: Option<&muselens_core::photos::media::PersonFilter>,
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
    /// See [`crate::app::progress::Snapshot::posts`].
    pub async fn posts(&self) -> Option<(u64, u64)> {
        self.progress.lock().await.as_ref()?.snapshot().posts()
    }
    /// See [`crate::app::progress::Snapshot::judged`].
    pub async fn photos_judged(&self) -> u64 {
        let progress = self.progress.lock().await;
        progress
            .as_ref()
            .map_or(0, |progress| progress.snapshot().judged())
    }
    /// See [`crate::app::progress::Snapshot::read_nothing_of`].
    pub async fn read_nothing_of(&self, posts: u64) -> bool {
        let progress = self.progress.lock().await;
        progress
            .as_ref()
            .is_some_and(|progress| progress.snapshot().read_nothing_of(posts))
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
        misfit: Option<&str>,
        summary: &BTreeMap<String, u64>,
    ) -> Result<()> {
        let mut frame = json!({"v":1,"type":"result","ok":stands.is_none(),"message":message,"summary":summary});
        if let Some(situation) = stands {
            frame["situation"] = situation.name().into();
        }
        if let Some(place) = misfit {
            frame["misfit"] = place.into();
        }
        self.write_frame(&frame, Instant::now() + Duration::from_secs(5))
            .await
    }
}
#[cfg(all(test, unix))]
mod tests;
