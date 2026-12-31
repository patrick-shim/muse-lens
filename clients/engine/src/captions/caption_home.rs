//! The first setup of the program that writes captions: which archive the server has, which
//! models this computer has for it, and that the system starts the program by itself.
use crate::{
    app::bootstrap::{self, Bootstrap},
    captions::caption_server::CaptionServer,
    platform::{Beside, Current, Platform},
};
use muselens_core::{base::situations::Situation, computers::app_folder};
use serde::Serialize;
use serde_json::{Value, json};
use std::{env::consts::EXE_EXTENSION, io, path::Path, time::Duration};
use uuid::Uuid;

/// By this name the system starts the program that writes captions, and the keychain keeps its
/// keys.
pub const CAPTIONS: &str = "kr.co.neostation.MuseLens.captions";
/// The program in its folder.
const PROGRAM: &str = "muselens-captions";

/// The program ends when nothing is left to write. The app wakes it for new photos, and this
/// finds what came while the app was closed.
const EVERY: Duration = Duration::from_secs(300);
/// Asking each model takes a moment, and nobody has more that see.
const MODELS: usize = 64;
const LARGEST: usize = 4 * 1024 * 1024;

#[derive(Debug, PartialEq, Serialize)]
pub struct Home {
    /// Left out while the server does not tell it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive: Option<Uuid>,
    /// Why the archive is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<&'static str>,
    /// Whether an Ollama runs here.
    pub ollama: bool,
    /// Its own models that can see.
    pub models: Vec<Model>,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct Model {
    pub name: String,
    pub bytes: u64,
}

/// `ollama` is where one would listen on this computer.
pub async fn look(folder: &Path, ollama: &str) -> Home {
    let (archive, models) = tokio::join!(archive(folder), models(ollama));
    if let Err((_, Some(reason))) = &archive {
        let fields = json!({"code": "caption_home", "message": reason});
        let _ = muselens_logs::append(&app_folder::logs(folder), "captions", "WARN", fields);
    }
    Home {
        trouble: archive.as_ref().err().map(|(why, _)| why.name()),
        archive: archive.ok(),
        ollama: models.is_some(),
        models: models.unwrap_or_default(),
    }
}

/// What the owner is told, and what the log says about it.
type Trouble = (Situation, Option<String>);

async fn archive(folder: &Path) -> Result<Uuid, Trouble> {
    let unreadable = |error| {
        (
            Situation::FilesUnreadable,
            Some(format!("connection: {error}")),
        )
    };
    let server = CaptionServer::enrolled(&connection(folder)?).map_err(unreadable)?;
    // Without a photo before the first one it only tells whose photos they are.
    let offers = server.waiting(1).await;
    let away = |refusal| (Situation::CaptionsNoServer, Some(format!("{refusal}")));
    Ok(offers.map_err(away)?.archive)
}
/// Before the app is connected there is no file, and nothing is wrong. One that is there and
/// cannot be opened is something else than a server that does not answer.
fn connection(folder: &Path) -> Result<Bootstrap, Trouble> {
    let path = app_folder::connection(folder);
    bootstrap::load(&path).map_err(|error| match std::fs::File::open(&path) {
        Err(missing) if missing.kind() == io::ErrorKind::NotFound => {
            (Situation::CaptionsNoServer, None)
        }
        Err(refused) => (
            Situation::FilesUnreadable,
            Some(format!("{}: {error} {refused}", path.display())),
        ),
        Ok(_) => (
            Situation::FilesUnreadable,
            Some(format!("{}: {error}", path.display())),
        ),
    })
}

/// Nothing when no Ollama answers.
async fn models(origin: &str) -> Option<Vec<Model>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    let tags = ask(client.get(format!("{origin}/api/tags"))).await?;
    let mut found = Vec::new();
    for model in tags["models"].as_array()?.iter().take(MODELS) {
        let Some(name) = model["name"].as_str() else {
            continue;
        };
        // One of a cloud would send the photos away.
        if !model["remote_host"].is_null()
            || !model["remote_model"].is_null()
            || name.to_ascii_lowercase().contains("cloud")
        {
            continue;
        }
        let show = client
            .post(format!("{origin}/api/show"))
            .header("Content-Type", "application/json")
            .body(json!({ "model": name }).to_string());
        let sees = ask(show).await.is_some_and(|facts| {
            facts["capabilities"]
                .as_array()
                .is_some_and(|all| all.iter().any(|one| one == "vision"))
        });
        if sees {
            found.push(Model {
                name: name.to_owned(),
                bytes: model["size"].as_u64().unwrap_or_default(),
            });
        }
    }
    Some(found)
}
async fn ask(request: reqwest::RequestBuilder) -> Option<Value> {
    let mut answer = request.send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        if bytes.len() + chunk.len() > LARGEST {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

/// The system knows only the program of the installed app, and never that of a test.
fn installed(folder: &Path) -> bool {
    app_folder::installed().is_some_and(|ours| ours == folder)
}
/// The system starts the program now and from now on, and this tells whether it does. Nothing
/// for the folder of a test.
pub fn keep(folder: &Path) -> io::Result<Option<bool>> {
    if !installed(folder) {
        return Ok(None);
    }
    let program = folder
        .join("Captions")
        .join(PROGRAM)
        .with_extension(EXE_EXTENSION);
    if !program.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    <Current as Platform>::Beside::keep(CAPTIONS, &program, &["--follow"], EVERY).map(Some)
}
/// The app is removed from this computer. Its folder stays.
pub fn forget(folder: &Path) -> io::Result<bool> {
    if !installed(folder) {
        return Ok(false);
    }
    <Current as Platform>::Beside::forget(CAPTIONS)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{Peer, Reply};

    #[tokio::test]
    async fn only_own_models_that_see_are_offered() {
        let peer = Peer::answering(Uuid::new_v4(), |asked| {
            let one = |name: &str| json!({"name": name, "size": 7});
            Reply::Json(
                200,
                match asked.path.as_str() {
                    "/api/tags" => {
                        json!({"models": [one("sees:1b"), one("blind:1b"), one("big-cloud"),
                        {"name": "far", "remote_host": "https://elsewhere"}]})
                    }
                    _ if asked.body["model"] == "sees:1b" => json!({"capabilities": ["vision"]}),
                    _ => json!({"capabilities": ["completion"]}),
                },
            )
        })
        .await;
        let found = models(&peer.origin).await;
        let name = "sees:1b".into();
        assert_eq!(found, Some(vec![Model { name, bytes: 7 }]));
        assert_eq!(peer.observed.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn without_an_ollama_there_is_no_answer() {
        let peer = Peer::start(vec![Reply::Disconnect], Uuid::new_v4()).await;
        assert_eq!(models(&peer.origin).await, None);
    }

    /// On every system, with the folder as the app passes it.
    #[tokio::test]
    async fn the_connection_of_the_app_leads_to_its_archive() {
        let base = tempfile::tempdir().unwrap();
        let folder = base.path().canonicalize().unwrap().join("App");
        // Windows gives the long form of a path here, and the app passes the short one.
        let folder = std::path::PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
        let logged = || app_folder::logs(&folder).exists();
        assert_eq!(
            archive(&folder).await,
            Err((Situation::CaptionsNoServer, None))
        );
        assert!(!logged());

        let agent = Uuid::new_v4();
        let peer = Peer::answering(agent, |_| Reply::Json(503, json!({}))).await;
        let path = app_folder::connection(&folder);
        bootstrap::private_directory(path.parent().unwrap(), true).unwrap();
        let text = format!(
            "bootstrap_version = 1\n\n[control_plane]\napi_url = \"{}\"\nagent_id = \"{agent}\"\ntoken_file = \"agent.token\"\n",
            peer.origin
        );
        bootstrap::atomic_private(&path, text.as_bytes(), false).unwrap();
        assert_eq!(connection(&folder).unwrap().control_plane.agent_id, agent);

        // Its key is missing, so the app has to connect anew, whatever the server does.
        let home = look(&folder, "http://127.0.0.1:9").await;
        assert_eq!(home.trouble, Some("files_unreadable"));
        assert!(logged());
        assert!(peer.observed.lock().unwrap().is_empty());

        bootstrap::atomic_private(&path, b"no connection", true).unwrap();
        let (situation, reason) = connection(&folder).err().unwrap();
        assert_eq!(situation, Situation::FilesUnreadable);
        assert!(reason.unwrap().contains("bootstrap.toml"));
    }

    #[test]
    fn the_system_never_hears_of_a_folder_of_a_test() {
        assert_eq!(keep(&std::env::temp_dir()).unwrap(), None);
        assert!(!forget(&std::env::temp_dir()).unwrap());
    }
}
