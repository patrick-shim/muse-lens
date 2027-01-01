mod bottom;
mod checks;
mod depth;
mod diagnostics;
mod entry;
mod hints;
mod link_search;
mod media;
mod membership;
mod missing_links;
mod new_posts;
mod observations;
mod ownership;
mod pacing;
mod publication;
mod readiness;
mod scrolling;
mod worklist_entry;
mod worklist_owner;
mod worklist_recovery;
use super::*;
use std::sync::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROFILE: &str = "fixture_profile";
const PROFILE_URL: &str = "https://www.instagram.com/fixture_profile/";

struct Reply {
    value: std::result::Result<String, &'static str>,
    delay: Duration,
}

impl Reply {
    fn text(value: impl Into<String>) -> Self {
        Self {
            value: Ok(value.into()),
            delay: Duration::ZERO,
        }
    }
    fn json(mut value: Value) -> Self {
        // Existing browser fixtures describe genuine verified grids. Supply
        // their new explicit primary fields without altering refusal cases.
        if value["kind"] == "grid" {
            let object = value.as_object_mut().unwrap();
            object
                .entry("unresolvedMembers")
                .or_insert_with(|| json!([]));
            object.entry("coverageIncomplete").or_insert(json!(false));
            if let Some(observations) = object.get_mut("observations").and_then(Value::as_array_mut)
            {
                for (index, observation) in observations.iter_mut().enumerate() {
                    if let Some(record) = observation.as_object_mut() {
                        record.entry("position").or_insert(json!(index + 1));
                    }
                }
            }
        }
        Self::text(value.to_string())
    }
    fn timeout() -> Self {
        Self {
            value: Err("command_timeout"),
            delay: Duration::ZERO,
        }
    }
}

/// Real descriptor-backed NDJSON, retaining the complete request trace for mutation counts.
struct Driver {
    pipe: Arc<NativePipe>,
    requests: Arc<Mutex<Vec<Value>>>,
    events: Arc<Mutex<Vec<String>>>,
    /// The reasons that were written into the log as warnings.
    warnings: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Driver {
    fn new(handler: impl FnMut(&Value) -> Option<Reply> + Send + 'static) -> Self {
        Self::answering("200", handler)
    }
    /// With the HTTP status of every document.
    fn answering(
        http: &'static str,
        mut handler: impl FnMut(&Value) -> Option<Reply> + Send + 'static,
    ) -> Self {
        crate::waiting::wake::testing::count_turns();
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let input = engine.try_clone().unwrap();
        let (log, log_lines) = std::os::unix::net::UnixStream::pair().unwrap();
        let pipe =
            NativePipe::from_descriptors_with_log(input.into(), engine.into(), log.into()).unwrap();
        let native = tokio::net::UnixStream::from_std(native).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured_events = events.clone();
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let captured_warnings = warnings.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let lines = std::io::BufReader::new(log_lines).lines();
            for line in lines.map_while(|line| line.ok()) {
                let line: Value = serde_json::from_str(&line).unwrap();
                if line["level"] == "warning"
                    && let Some(reason) = line["facts"]["reason"].as_str()
                {
                    captured_warnings.lock().unwrap().push(reason.to_owned());
                }
            }
        });
        let task = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] != "request" {
                    if frame["type"] == "event" {
                        captured_events
                            .lock()
                            .unwrap()
                            .push(frame["message"].as_str().unwrap().to_owned());
                    }
                    continue;
                }
                // Its own answer keeps the recorded traces about the browser work.
                let measuring = frame["args"]["script"] == scripts::DOCUMENT_STATUS;
                if !measuring {
                    captured.lock().unwrap().push(frame.clone());
                }
                if scripts::counts(&frame) {
                    crate::pace::permits::tests::spend();
                }
                let reply = if measuring {
                    Some(Reply::text(http))
                } else if frame["args"]["script"]
                    .as_str()
                    .is_some_and(|script| script.contains("Why a profile shows no posts"))
                {
                    Some(Reply::text("unknown"))
                } else {
                    handler(&frame)
                };
                let reply = reply.unwrap_or_else(|| {
                    Reply::text(match frame["op"].as_str() {
                        Some("begin") => "ready",
                        Some("navigate") => "started",
                        Some("reload") => "reload_scheduled",
                        Some("replace") => "replaced",
                        Some("close") => "closed",
                        _ => panic!("unexpected browser fixture command"),
                    })
                });
                tokio::time::sleep(reply.delay).await;
                let response = match reply.value {
                    Ok(value) => {
                        json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":value})
                    }
                    Err(code) => {
                        json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":false,"code":code})
                    }
                };
                let mut bytes = serde_json::to_vec(&response).unwrap();
                bytes.push(b'\n');
                if reader.get_mut().write_all(&bytes).await.is_err() {
                    break;
                }
            }
        });
        Self {
            pipe,
            requests,
            events,
            warnings,
            task,
        }
    }
    fn count_op(&self, op: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request["op"] == op)
            .count()
    }
    fn count_script(&self, script: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request["args"]["script"] == script)
            .count()
    }
    /// Whether the log says `reason` as a warning. It is written beside the work, so a little later.
    async fn warned(&self, reason: &str) -> bool {
        for _ in 0..100 {
            if self
                .warnings
                .lock()
                .unwrap()
                .iter()
                .any(|word| word == reason)
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }
    fn messages(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.task.abort();
        if !std::thread::panicking() {
            crate::pace::permits::tests::assert_all_permitted();
        }
    }
}

fn settings() -> Settings {
    let mut value = Settings::fixture();
    value.action_pacing =
        crate::pace::pacing::ActionPacing::asking(crate::pace::permits::tests::generous());
    value.automation = 1.0;
    value.navigation = 0.5;
    value.media = 0.5;
    value.poll = 0.002;
    value
}

/// For the tests that count every reading of the grid. The shared pace reads it again
/// before each scroll.
fn unpaced() -> Settings {
    let mut value = settings();
    value.action_pacing = crate::pace::pacing::ActionPacing::disabled();
    crate::pace::permits::tests::unpaced();
    value
}

fn status(path: &str) -> Value {
    json!({"ready":"complete","origin":"https://www.instagram.com","path":path,
        "state":"ok","reason":"","asksAlone":false,"hasMain":true,"hasArticle":false,"visibility":"visible",
        "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,
        "styleSheetCount":1,"resourceCount":4,"htmlLength":1000000})
}

fn grid(scroll: f64) -> Value {
    json!({"kind":"grid","links":[],"observations":[],"unresolvedMembers":[],"coverageIncomplete":false,"postObservationCount":0,"profilePostCount":null,
        "height":2000,"scrollY":scroll,"viewport":800,"maxScroll":1200,"bottom":scroll>=1190.0})
}

fn sized_grid(scroll: f64, height: f64) -> Value {
    let max_scroll = (height - 800.0).max(0.0);
    json!({"kind":"grid","links":[],"observations":[],"unresolvedMembers":[],"coverageIncomplete":false,"postObservationCount":0,
        "profilePostCount":null,"height":height,"scrollY":scroll,"viewport":800,
        "maxScroll":max_scroll,"bottom":scroll>=max_scroll-10.0})
}

fn owned_worklist_media(owner: &str) -> Value {
    json!({"kind":"video","signature":json!({"v":2,"kind":"video",
        "strong":["/fixture-video"],"fallback":[]}).to_string(),
        "owners":[owner],"next":false,"nextCount":0})
}

fn media() -> Value {
    json!({"kind":"photo","signature":json!({"v":2,"kind":"photo","strong":["/fixture-original.jpg"],"fallback":[]}).to_string(),
        "owners":[PROFILE],"next":false,"nextCount":0,"url":"https://cdn.example.test/fixture-original.jpg"})
}
