//! Caption setup answers for the app: one JSON request on stdin, one line back.
use muselens_client_engine::{
    caption_home, caption_routing,
    error::{Error, Kind},
    strict_json,
};
use serde_json::json;
use std::{ffi::OsString, io::Read, path::PathBuf};

/// `caption-home <folder>` tells what is there to write captions with, and `caption-home <folder>
/// keep` has the system start the program beside the app.
#[tokio::main(flavor = "current_thread")]
pub async fn home(arguments: impl Iterator<Item = OsString>) -> i32 {
    let words: Vec<_> = arguments.collect();
    let (folder, answer) = match &words[..] {
        [folder] => (folder, None),
        [folder, word] if word == "keep" => (folder, Some(())),
        _ => return 1,
    };
    let folder = PathBuf::from(folder);
    let answer = match answer {
        None => json!(caption_home::look(&folder).await),
        Some(()) => match caption_home::keep(&folder) {
            Ok(kept) => json!({ "kept": kept }),
            Err(error) => json!({ "kept": false, "why": error.to_string() }),
        },
    };
    println!("{answer}");
    0
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
pub async fn plan() -> i32 {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        dir: PathBuf,
        targets: Vec<caption_routing::Target>,
        threshold: Option<u32>,
    }
    if std::env::args().count() != 2 {
        return 1;
    }
    let mut bytes = Vec::new();
    if std::io::stdin()
        .take(32769)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > 32768
    {
        return 1;
    }
    let Ok(mut input) = strict_json::parse(&bytes, 32768)
        .and_then(|v| serde_json::from_value::<Input>(v).map_err(|_| Error::new(Kind::Protocol)))
    else {
        return 1;
    };
    if input.targets.len() > 3
        || input.targets.iter().any(|t| t.id > 2)
        || input.dir.is_relative()
        || !input.dir.is_dir()
    {
        return 1;
    }
    // Fresh setup may inspect only the known loopback model; remote digests
    // always come from the user's validated configuration.
    for target in &mut input.targets {
        if target.digest.is_empty()
            && target.origin == "http://127.0.0.1:11434"
            && target.model == "qwen4:35b-a3b"
            && let Some(digest) = model_digest("http://127.0.0.1:11434", "qwen4:35b-a3b").await
        {
            target.digest = digest;
        }
    }
    let plan = caption_routing::discover(&input.dir, &input.targets, input.threshold).await;
    match serde_json::to_string(
        &json!({ "order": plan.order, "observations": plan.observations, "targets": input.targets }),
    ) {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(_) => 1,
    }
}
#[tokio::main(flavor = "current_thread")]
pub async fn model() -> i32 {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        origin: String,
        model: String,
    }
    if std::env::args().count() != 2 {
        return 1;
    }
    let mut bytes = Vec::new();
    if std::io::stdin().take(4097).read_to_end(&mut bytes).is_err() || bytes.len() > 4096 {
        return 1;
    }
    let Ok(value) = strict_json::parse(&bytes, 4096) else {
        return 1;
    };
    let Ok(input) = serde_json::from_value::<Input>(value) else {
        return 1;
    };
    match model_digest(&input.origin, &input.model).await {
        Some(digest) => {
            println!("{}", json!({ "digest": digest }));
            0
        }
        None => 1,
    }
}
async fn model_digest(origin: &str, model_name: &str) -> Option<String> {
    let url = url::Url::parse(origin).ok()?;
    if url.origin().ascii_serialization() != origin
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.scheme(), "http" | "https")
        || !matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback() || ip.is_private())
        || model_name.is_empty()
        || model_name.len() > 128
        || model_name.chars().any(char::is_control)
    {
        return None;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .ok()?;
    let mut response = client.get(url.join("/api/tags").ok()?).send().await.ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > 262144) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 262144 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let model = value
        .get("models")?
        .as_array()?
        .iter()
        .find(|m| m.get("name").and_then(serde_json::Value::as_str) == Some(model_name))?;
    let digest = model.get("digest")?.as_str()?;
    let hash = digest.strip_prefix("sha256:").unwrap_or(digest);
    (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| digest.to_owned())
}
