//! What the app shows of this program: the photo it is at, the text as far as it is written
//! and the last results. Nothing of the work depends on it. Photos are named by their SHA-256.
use super::{desk, history::History, *};
use muselens_client_engine::captions::caption_server::Refusal;
use std::time::{SystemTime, UNIX_EPOCH};

const NAME: &str = "recent.json";
/// The app writes something else into it when it has saved new photos.
const NEWS: &str = "new-photos";
const KEPT: usize = 200;
/// Enough of a refused text to see what is wrong with it.
const REFUSED: usize = 600;
/// A caption grows with every word. The screen does not need each of them.
const OFTEN: Duration = Duration::from_millis(400);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| u64::try_from(time.as_millis()).ok())
        .unwrap_or_default()
}

pub(crate) struct Report<'a> {
    dir: &'a Path,
    written: i64,
    now: Option<Value>,
    done: Vec<Value>,
    given_up: Vec<Value>,
    given_up_total: i64,
    /// Those of them that have no caption at all.
    given_up_without: i64,
    told: Instant,
    /// The folder with the log of the app.
    logs: Option<PathBuf>,
}
impl<'a> Report<'a> {
    pub fn open(dir: &'a Path, written: i64, logs: Option<PathBuf>) -> Self {
        let done = bootstrap::read_regular(&dir.join(NAME), 1024 * 1024, true)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|report| report["done"].as_array().cloned())
            .unwrap_or_default();
        Self {
            dir,
            written,
            now: None,
            done,
            given_up: Vec::new(),
            given_up_total: 0,
            given_up_without: 0,
            told: Instant::now(),
            logs,
        }
    }
    fn tell(&mut self) {
        self.told = Instant::now();
        let report = json!({"v":1,"at":now_ms(),"written":self.written,"now":self.now,"done":self.done,
            "given_up":self.given_up,"given_up_total":self.given_up_total,
            "given_up_without":self.given_up_without});
        if let Ok(bytes) = serde_json::to_vec(&report) {
            let _ = bootstrap::atomic_private(&self.dir.join(NAME), &bytes, true);
        }
    }
    pub fn begin(&mut self, sha256: &str, slot: usize) {
        self.now = Some(json!({"sha256":sha256,"slot":slot,"since":now_ms(),"text":""}));
        self.tell();
    }
    pub fn text(&mut self, text: &str) {
        let Some(now) = &mut self.now else { return };
        now["text"] = text.into();
        if self.told.elapsed() >= OFTEN {
            self.tell();
        }
    }
    /// `reason` is empty when the server has the caption. Otherwise the text is the refused one,
    /// which is returned as far as it is known.
    pub fn end(&mut self, sha256: &str, slot: usize, text: &str, ms: u64, reason: &str) -> String {
        let written = self.now.take();
        let text: String = if reason.is_empty() {
            text.into()
        } else {
            let refused = written.as_ref().and_then(|now| now["text"].as_str());
            refused.unwrap_or_default().chars().take(REFUSED).collect()
        };
        self.done.retain(|entry| entry["sha256"] != sha256);
        self.done.insert(
            0,
            json!({"sha256":sha256,"slot":slot,"at":now_ms(),"ms":ms,"reason":reason,"text":text}),
        );
        self.done.truncate(KEPT);
        if reason.is_empty() {
            self.written += 1;
        }
        self.tell();
        text
    }
    /// The photos that only the owner can help to their caption.
    pub fn given_up(&mut self, history: &History) -> Result<()> {
        let (list, total) = history.given_up(KEPT)?;
        self.given_up = list
            .into_iter()
            .map(|p| json!({"id":p.id,"sha256":p.sha256,"reason":p.reason,"text":p.text,"at":p.at * 1000}))
            .collect();
        self.given_up_total = total;
        self.given_up_without = history.given_up_without()?;
        self.tell();
        Ok(())
    }
    /// What the app shows of the computer that is used.
    pub fn state(&self, state: &Value, speed: Option<Value>) -> Result<()> {
        let mut state = state.clone();
        state["speed"] = speed.clone().unwrap_or_default();
        let path = self.dir.join("worker.json");
        bootstrap::atomic_private(&path, &serde_json::to_vec(&state)?, true)?;
        if let Some(speed) = speed {
            bootstrap::atomic_private(
                &self.dir.join(format!("speed-{}.json", state["slot"])),
                &serde_json::to_vec(&json!({"route":state["route"],"speed":speed}))?,
                true,
            )?;
        }
        Ok(())
    }
    /// One line in the log of the app. A caption or a refused text never goes there.
    pub fn log(&self, level: &str, fields: Value) {
        if let Some(logs) = &self.logs {
            let _ = muselens_logs::append(logs, "captions", level, fields);
        }
    }
}
impl Drop for Report<'_> {
    /// Nothing is written any more, also when a pass ends in the middle of a photo.
    fn drop(&mut self) {
        if self.now.take().is_some() {
            self.tell();
        }
    }
}

/// The last news of the app about new photos.
pub(crate) fn news(dir: &Path) -> Option<Vec<u8>> {
    bootstrap::read_regular(&dir.join(NEWS), 64, true).ok()
}

/// The photos that the owner wants to be tried again: some of them, or all that were given up.
pub(crate) enum Retry {
    Photos(Vec<i64>),
    All,
}
/// The app writes a list of numbers into it, or null for all.
const RETRY: &str = "retry";
/// It is taken away first, so that a request of the same moment is not lost.
pub(crate) fn retry(dir: &Path) -> Option<Retry> {
    let taken = dir.join("retry.taken");
    // One is left when this program was stopped in the middle.
    if !taken.exists() {
        std::fs::rename(dir.join(RETRY), &taken).ok()?;
    }
    let asked = bootstrap::read_regular(&taken, 64 * 1024, true)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Option<Vec<i64>>>(&bytes).ok());
    if asked.is_none() {
        let _ = std::fs::remove_file(&taken);
    }
    Some(asked?.map_or(Retry::All, Retry::Photos))
}
pub(crate) fn retried(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("retry.taken"));
}

/// The app shows it while this file is there.
const NO_SERVER: &str = "no-server.json";
/// Whether the server answers, with the reason when it does not.
pub(crate) fn server(dir: &Path, away: Option<&str>) {
    let path = dir.join(NO_SERVER);
    match away {
        Some(reason) => {
            let told = json!({"v":1,"at":now_ms(),"reason":reason}).to_string();
            let _ = bootstrap::atomic_private(&path, told.as_bytes(), true);
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Why a pass ended early, in the log of the app. The report of the state keeps only the last one.
pub(crate) fn ended(error: &(dyn std::error::Error + 'static)) {
    let Some(logs) = logs() else { return };
    let _ = muselens_logs::append(&logs, "captions", "WARN", end(error));
}
/// The message stays on this computer. The central log takes the field that could not be read.
fn end(error: &(dyn std::error::Error + 'static)) -> Value {
    let reason: String = error.to_string().chars().take(500).collect();
    if let Some(Refusal::Unread(place)) = error.downcast_ref() {
        return json!({"code":"answer_unread","misfit":place,"message":reason});
    }
    let code = desk::away(error).map_or("pass_ended", |_| "no_server");
    json!({"code":code,"message":reason})
}
/// The folder with the log of the app.
pub(crate) fn logs() -> Option<PathBuf> {
    Some(muselens_core::computers::app_folder::logs(&home()?))
}

/// What a code means, without any text of a model.
pub(crate) fn why(code: &str) -> &'static str {
    match code {
        "format_missing_period" => "Caption has no final period. Completeness is uncertain.",
        "format_repeated_period" => "Caption ends with multiple periods.",
        "format_length_limit" => {
            "The model stopped at its output limit. The fragment was rejected."
        }
        "format_ending" => "Caption has a missing or repeated final period.",
        "format_long" => "Caption exceeds 60 words.",
        "format_short" => "Caption has fewer than 20 words.",
        "format_charset" => "Caption includes unsupported characters.",
        "format_markup" => "Caption includes a prohibited symbol or markup.",
        "format_initial" => "Caption must start with a capital letter.",
        "format_repeat" => "Caption repeats a sentence.",
        "format_tokens" => "Caption exceeds the 65 CLIP token budget.",
        "format_sentence" => "A subject or setting sentence is malformed.",
        "format_pair" => "The subject and setting failed the combined caption check.",
        "format_prose" => "Caption failed the training text check.",
        "analysis_error" => "Person detection failed. No caption was requested.",
        "incompatible" => "The model response was incomplete or incompatible.",
        "model" => "The inference request failed.",
        "format_empty" => "The model answered without any text.",
        "not_sent" => "The photo did not reach the model.",
        "not_fetched" => "The connection ended while the photo was fetched.",
        "late" => "Fetching the photo took too long.",
        "unconfirmed" => "The server did not take the caption.",
        _ => "",
    }
}
/// The state of the computers and what a code means.
pub(crate) fn reason(routes: &[String], code: &str) -> String {
    let message = why(code);
    routes
        .iter()
        .map(String::as_str)
        .chain((!message.is_empty()).then_some(message))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The folder `Contents` of the app that looks for people in photos. The app names itself.
pub(crate) fn app_contents(dir: &Path) -> PathBuf {
    bootstrap::read_regular(&dir.join("app-contents"), 1024, true)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.join(Current::PROCESSOR).is_file())
        .unwrap_or_else(|| PathBuf::from("/Applications/MuseLens.app/Contents"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn an_answer_that_could_not_be_read_is_no_server_that_is_away() {
        let place = "CaptionFinished.ended:required";
        let told = end(&Refusal::Unread(place.into()));
        assert_eq!(
            (&told["code"], &told["misfit"]),
            (&json!("answer_unread"), &json!(place))
        );
        for (error, code) in [
            (Refusal::Away("no_answer"), "no_server"),
            (Refusal::Rests, "pass_ended"),
        ] {
            let told = end(&error);
            assert_eq!(told["code"], code);
            assert!(told.get("misfit").is_none());
        }
    }

    #[test]
    fn the_app_reads_what_is_written_now_and_what_became_of_it() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(temporary.path()).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let read = || -> Value {
            serde_json::from_slice(&std::fs::read(dir.join(NAME)).unwrap()).unwrap()
        };
        {
            let mut report = Report::open(&dir, 7, None);
            report.begin("a", 1);
            assert_eq!(read()["now"]["sha256"], "a");
            report.told = Instant::now() - OFTEN;
            report.text("A blue");
            assert_eq!(read()["now"]["text"], "A blue");
            report.end("a", 1, "A blue wall.", 2800, "");
            report.begin("b", 0);
            report.text("A refused");
            assert_eq!(report.end("b", 0, "", 100, "format_long"), "A refused");
            assert_eq!(read()["done"][0]["text"], "A refused");
            report.begin("c", 0);
        }
        // The pass was broken off, so nothing is written now. The results stay.
        let seen = read();
        assert_eq!((&seen["now"], &seen["written"]), (&Value::Null, &json!(8)));
        let mut report = Report::open(&dir, 8, None);
        report.end("b", 0, "A green wall.", 90, "");
        let seen = read();
        assert_eq!(seen["done"].as_array().unwrap().len(), 2);
        assert_eq!(seen["done"][0]["text"], "A green wall.");
        assert_eq!(seen["done"][1]["text"], "A blue wall.");
    }

    #[test]
    fn a_wish_of_the_owner_is_taken_once_and_survives_a_stop() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(temporary.path()).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let ask = |text: &str| bootstrap::atomic_private(&dir.join(RETRY), text.as_bytes(), true);
        assert!(retry(&dir).is_none());
        ask("[3,1]").unwrap();
        for _ in 0..2 {
            assert!(matches!(retry(&dir), Some(Retry::Photos(ids)) if ids == [3, 1]));
        }
        retried(&dir);
        assert!(retry(&dir).is_none());
        ask("null").unwrap();
        assert!(matches!(retry(&dir), Some(Retry::All)));
        retried(&dir);
        ask("something").unwrap();
        assert!(retry(&dir).is_none() && retry(&dir).is_none());
    }
    #[test]
    fn reports_only_bounded_caption_causes_and_route_status() {
        let routes = vec!["#2 unavailable".to_string()];
        assert_eq!(reason(&routes, "private rejected output"), "#2 unavailable");
        assert!(reason(&[], "format_missing_period").contains("no final period"));
        assert!(reason(&[], "format_repeated_period").contains("multiple periods"));
        assert!(reason(&routes, "format_length_limit").contains("output limit"));
        assert!(reason(&[], "").is_empty());
    }
}
