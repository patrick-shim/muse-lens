//! Owner-operated archive follower, separate from the browser and its journal.
// It writes beside the app, so no window opens for it.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod caption_routes;
use caption_routes::{
    Computers, Router,
    arrivals::Arrivals,
    book::Book,
    desk::{self, ServerDesk},
    history::History,
    judge::PersonGate,
    pass::{Chosen, Pass, Writers},
    report::{self, Report, Retry},
};
use muselens_caption_engine::{ARCHIVE_LOCAL, Failure, Provider, Recipe, Settings, Watch};
#[cfg(test)]
use muselens_client_engine::base::hash::hash_bytes;
use muselens_client_engine::{
    app::bootstrap,
    captions::{caption_home::CAPTIONS, caption_server::CaptionServer},
    platform::{Current, Directory, FileLock, KeyStore, NativeLock, Platform, PrivateDirectory},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::time::timeout;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Config {
    archive: Uuid,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    keyed: bool,
    model: String,
    digest: String,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    approved: Option<String>,
}
impl Config {
    fn kind(&self) -> Result<Provider> {
        Ok(match self.provider.as_deref().unwrap_or("ollama") {
            "ollama" => Provider::Ollama,
            "openai" | "claude" | "open_ai_compatible" => Provider::OpenAiCompatible,
            "foundry" => Provider::Foundry,
            _ => return Err("provider".into()),
        })
    }
    fn account(&self) -> String {
        hex::encode(Sha256::digest(format!(
            "{}\n{}\n{}",
            self.provider.as_deref().unwrap_or("ollama"),
            self.origin.as_deref().unwrap_or(ARCHIVE_LOCAL),
            self.model
        )))
    }
    fn origin(&self) -> Result<&str> {
        let origin = self.origin.as_deref().unwrap_or(ARCHIVE_LOCAL);
        let provider = self.kind()?;
        let url = url::Url::parse(origin)?;
        let local = matches!(url.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback())
            || matches!(url.host(),Some(url::Host::Ipv6(ip)) if ip.is_loopback());
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str().is_none()
            || !(url.scheme() == "https"
                || url.scheme() == "http"
                    && (local
                        || !self.keyed
                            && matches!(url.host(),Some(url::Host::Ipv4(ip)) if ip.is_private())))
            || (provider == Provider::Ollama
                && (self.keyed || url.path() != "/" || origin.ends_with('/')))
            || (provider != Provider::Ollama
                && (!origin.ends_with(if self.wire() == "claude" {
                    "/messages"
                } else {
                    "/chat/completions"
                }) || self.digest != self.account()))
            || self.model.is_empty()
            || self.model.len() > 128
            || !self
                .model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".:_-/".contains(&b))
        {
            return Err("destination".into());
        }
        let required = (!local).then(|| format!("{}/{}", self.account(), self.digest));
        if self.approved != required {
            return Err("approval".into());
        }
        Ok(origin)
    }
}

fn installed(doc: &Value, c: &Config) -> bool {
    doc["models"].as_array().is_some_and(|items| {
        items.iter().any(|m| {
            m["name"] == c.model
                && m["digest"] == c.digest
                && m["remote_model"].is_null()
                && m["remote_host"].is_null()
                && c.digest.len() == 64
                && c.digest.bytes().all(|b| b.is_ascii_hexdigit())
                && !c.model.to_ascii_lowercase().contains("cloud")
        })
    })
}
async fn response(request: reqwest::RequestBuilder) -> Result<Value> {
    read(request.send().await?).await
}
async fn read(res: reqwest::Response) -> Result<Value> {
    let mut res = res.error_for_status()?;
    if !res.status().is_success() {
        return Err("redirect".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err("model metadata".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}
async fn check_model(client: &reqwest::Client, c: &Config) -> Result<()> {
    let host = c.origin()?;
    if c.kind()? != Provider::Ollama {
        return Ok(());
    }
    let tags = response(client.get(format!("{host}/api/tags"))).await?;
    if !installed(&tags, c) {
        return Err("local model".into());
    }
    let info = response(
        client
            .post(format!("{host}/api/show"))
            .header("Content-Type", "application/json")
            .body(json!({"model":c.model}).to_string()),
    )
    .await?;
    if !info["remote_host"].is_null()
        || !info["remote_model"].is_null()
        || !info["capabilities"]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v == "vision"))
    {
        return Err("local vision".into());
    }
    Ok(())
}
/// After an error the next pass waits longer.
const AFTER_AN_ERROR: Duration = Duration::from_secs(20);

/// True when new photos came meanwhile. They are the first of the next pass.
async fn run() -> Result<bool> {
    let began = Instant::now();
    let limit = match std::env::args().nth(1).as_deref() {
        Some(mode @ ("--store-key" | "--test-route")) => {
            use std::io::Read;
            let mut data = Vec::new();
            std::io::stdin().take(16385).read_to_end(&mut data)?;
            if data.len() > 16384 {
                return Err("input".into());
            }
            let (config, key): (Config, String) = serde_json::from_slice(&data)?;
            config.origin()?;
            if mode == "--test-route" {
                if config.kind()? == Provider::Ollama || (!key.is_empty() && !config.keyed) {
                    return Err("provider".into());
                }
                let token = if !key.is_empty() {
                    Some(key)
                } else if config.keyed {
                    Some(caption_key(&config.account())?)
                } else {
                    None
                };
                let test = config.infer(
                    token.as_deref(),
                    include_bytes!("../../../shared/Tests/Fixtures/object-fruits.jpg"),
                    Recipe::Original,
                    None,
                );
                timeout(Duration::from_secs(40), test)
                    .await?
                    .map_err(|_| "vision")?;
                return Ok(false);
            }
            if !config.keyed
                || key.is_empty()
                || key.len() > 4096
                || !key.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err("key".into());
            }
            <Current as Platform>::Keys::store(CAPTIONS, &config.account(), key.as_bytes())?;
            return Ok(false);
        }
        Some("--ready" | "--discover") => 0,
        Some("--one") => 1,
        Some("--follow") => 128,
        _ => return Err("mode".into()),
    };
    let home = home().ok_or("home")?;
    let b = bootstrap::load(&muselens_core::computers::app_folder::connection(&home))?;
    let client = b.control_plane.agent_id;
    let dir = home.join("Captions");
    let book = Book::load(&dir)?;
    let archive = book.archive();
    if std::env::args().nth(1).as_deref() == Some("--discover") {
        println!(
            "{}",
            serde_json::to_string(&Router::survey(&dir, &book).await)?
        );
        return Ok(false);
    }
    if limit == 0 {
        let mut computers = Computers::new(&dir, book)?;
        if let Chosen::Computer(slot) = computers.choose(&[0, 1, 2, 3]).await {
            println!("ready #{}", slot + 1);
            return Ok(false);
        }
        println!("{}", computers.reasons().join(", "));
        return Err("offline".into());
    }
    let history = History::open(&dir, client, archive)?;
    let news = report::news(&dir);
    let mut told = Report::open(&dir, history.written()?, report::logs());
    if let Some(asked) = report::retry(&dir) {
        let count = history.forget(match &asked {
            Retry::Photos(ids) => Some(ids),
            Retry::All => None,
        })?;
        report::retried(&dir);
        told.log("INFO", json!({"code":"retry","photos":count,"message":"The owner wants these photos to be tried again."}));
    }
    let server = CaptionServer::enrolled(&b)?;
    let line = server.photo_choice().await?.any_trace_from;
    let desk = ServerDesk::open(server, archive).await?;
    report::server(&dir, None);
    let arrivals = Arrivals::since(
        began,
        news,
        desk.queue().on_this_page(),
        desk.queue().requests(),
    );
    let gate = PersonGate::new(&dir, line)?;
    let done = Pass {
        desk,
        judge: &gate,
        writers: &mut Computers::new(&dir, book)?,
        history: &history,
        told: &mut told,
        clock: &|| chrono::Utc::now().timestamp(),
        stop: &|| arrivals.told(&dir),
        limit,
    }
    .run()
    .await?;
    println!("processed={} saved={}", done.processed, done.saved);
    if limit == 1 {
        return Ok(false);
    }
    Ok(arrivals.wait(&dir, &CaptionServer::enrolled(&b)?).await)
}
/// The key of a caption service.
fn caption_key(account: &str) -> Result<String> {
    Ok(String::from_utf8(<Current as Platform>::Keys::stored(
        CAPTIONS, account,
    )?)?)
}
/// The folder of the app.
fn home() -> Option<PathBuf> {
    // The app of tests/soak has a folder of its own, also on a system without an installed app.
    #[cfg(feature = "soak")]
    return std::env::var_os("MUSELENS_APP_DATA").map(PathBuf::from);
    #[cfg(not(feature = "soak"))]
    muselens_core::computers::app_folder::installed()
}
fn main() -> std::process::ExitCode {
    muselens_client_engine::platform::with_room(work)
}
#[tokio::main(flavor = "current_thread")]
async fn work() -> std::process::ExitCode {
    loop {
        let began = Instant::now();
        let dir = home().map(|home| home.join("Captions"));
        let news = dir.as_deref().and_then(report::news);
        match run().await {
            Ok(true) => (),
            Ok(false) => return std::process::ExitCode::SUCCESS,
            Err(error) => {
                let away = desk::away(error.as_ref());
                if let (Some(reason), Some(dir)) = (away, &dir) {
                    report::server(dir, Some(reason));
                }
                report::ended(error.as_ref());
                eprintln!("Caption pass interrupted: {error}");
                // The app starts it again at once, but not while it still runs.
                if std::env::args().nth(1).as_deref() == Some("--follow") {
                    tokio::time::sleep(AFTER_AN_ERROR.saturating_sub(began.elapsed())).await;
                    if dir.as_deref().and_then(report::news) != news {
                        continue;
                    }
                }
                return std::process::ExitCode::FAILURE;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const LAN: &str = "http://192.168.0.20:11434";
    #[test]
    fn remote_or_changed_model_refused() {
        let mut c = Config {
            provider: None,
            keyed: false,
            origin: None,
            approved: None,
            archive: Uuid::new_v4(),
            model: "test".into(),
            digest: "a".repeat(64),
        };
        assert_eq!(c.origin().unwrap(), ARCHIVE_LOCAL);
        c.origin = Some(LAN.into());
        assert!(c.origin().is_err());
        c.approved = Some(format!("{}/{}", c.account(), c.digest));
        assert_eq!(c.origin().unwrap(), LAN);
        c.model = "other".into();
        assert!(c.origin().is_err());
        c.model = "test".into();
        c.origin = Some("http://192.168.0.31:11434".into());
        assert!(c.origin().is_err());
        c.approved = Some(format!("{}/{}", c.account(), c.digest));
        assert!(c.origin().is_ok());
        c.origin = Some("http://203.0.113.3:11434".into());
        c.approved = Some(format!("{}/{}", c.account(), c.digest));
        assert!(c.origin().is_err());
        c.provider = Some("openai".into());
        c.origin = Some("https://api.openai.com/v1/chat/completions".into());
        c.keyed = true;
        c.digest = c.account();
        c.approved = Some(format!("{}/{}", c.account(), c.digest));
        assert!(c.origin().is_ok());
        c.origin = Some("https://example.com/v1/chat/completions".into());
        assert!(c.origin().is_err());
        c.digest = c.account();
        c.approved = Some(format!("{}/{}", c.account(), c.digest));
        assert!(c.origin().is_ok());
        let mut tags = json!({"models":[{"name":"test","digest":c.digest}]});
        assert!(installed(&tags, &c));
        tags["models"][0]["remote_host"] = json!("external");
        assert!(!installed(&tags, &c));
        tags["models"][0] = json!({"name":"test","digest":"b".repeat(64)});
        assert!(!installed(&tags, &c));
    }
}
