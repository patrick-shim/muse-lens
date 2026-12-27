//! The first setup of the program that writes captions: which archive the server has, which
//! models this computer has for it, and that the system starts the program by itself.
use crate::{
    bootstrap,
    caption_server::CaptionServer,
    captions::ARCHIVE_LOCAL,
    former::{CAPTIONS, PROGRAM},
    platform::{Beside, Current, Platform},
};
use muselens_core::app_folder::AppFolder;
use serde::Serialize;
use serde_json::{Value, json};
use std::{io, path::Path, time::Duration};
use uuid::Uuid;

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

pub async fn look(folder: &Path) -> Home {
    let (archive, models) = tokio::join!(archive(folder), models(ARCHIVE_LOCAL));
    Home {
        archive,
        ollama: models.is_some(),
        models: models.unwrap_or_default(),
    }
}

async fn archive(folder: &Path) -> Option<Uuid> {
    let connection = bootstrap::load(&folder.join("data/client/bootstrap.toml")).ok()?;
    let server = CaptionServer::enrolled(&connection).ok()?;
    // Without a photo before the first one it only tells whose photos they are.
    Some(server.waiting(1).await.ok()?.archive)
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

/// False for a folder of a test: the system knows only the program of the installed app.
pub fn keep(folder: &Path) -> io::Result<bool> {
    let installed = AppFolder::of_this_computer().is_some_and(|ours| ours.own == folder);
    if !installed {
        return Ok(false);
    }
    let program = folder.join("Captions").join(PROGRAM[0]);
    if !program.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    <Current as Platform>::Beside::keep(CAPTIONS, &program, &["--follow"], EVERY)?;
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

    #[test]
    fn the_system_never_hears_of_a_folder_of_a_test() {
        assert!(!keep(&std::env::temp_dir()).unwrap());
    }
}
