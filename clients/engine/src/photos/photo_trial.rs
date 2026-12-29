//! Shows an owner what a line for doubtful photos would keep: photos that the server hands
//! out are judged on this computer and drawn small for the screen. Nothing of them is saved
//! or changed on the server, and the archive itself is never opened from here.
use crate::{
    app::bootstrap,
    base::{
        error::{Error, Kind, Result},
        hash::hash_bytes,
        shown,
    },
    photos::detector::Detector,
    platform::{Directory, FileLock, NativeLock, PrivateDirectory},
    server::api::ApiClient,
};
use futures_util::StreamExt;
use muselens_caption_engine::image_mime;
use muselens_core::{
    base::retry::Backoff,
    photos::media::{AnalysisPolicy, PersonFilter},
    setup::configuration::OWNER_UNCERTAIN_THRESHOLD,
};
use reqwest::Method;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Photos on their way at once, so the detector never waits for the network.
const AHEAD: usize = 3;
const TRIES: u32 = 4;
/// So many photos in a row without an answer are not the fault of the photos.
const FAILURES: u32 = 5;
/// The longer side of a picture for the screen.
const SIDE: u32 = 720;
const SCRATCH: &str = "judged.part";
const LOCK: &str = "trial.lock";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub bootstrap: PathBuf,
    /// How many photos to look at.
    pub count: u16,
    pub processor: PathBuf,
    pub resources: PathBuf,
    /// The private folder for the pictures. What an earlier trial left there goes first.
    pub folder: PathBuf,
}

/// Why a trial ended early, by the names of `muselens_core::base::situations::Trial`.
pub type Why = &'static str;

/// `tell` hears one object for each step: `found` with the number of photos, then `photo`
/// with its score and the name of its picture, or `skipped`.
pub async fn run(request: &Request, tell: &mut impl FnMut(Value)) -> std::result::Result<(), Why> {
    let client = bootstrap::load(&request.bootstrap)
        .and_then(|bootstrap| ApiClient::enrolled(&bootstrap))
        .map_err(|_| "app_not_connected")?;
    trial(Arc::new(client), request, tell).await
}

async fn trial(
    client: Arc<ApiClient>,
    request: &Request,
    tell: &mut impl FnMut(Value),
) -> std::result::Result<(), Why> {
    let _alone = room(&request.folder).map_err(|_| "failed")?;
    let ids = sample(&client, request.count).await?;
    tell(json!({"type": "found", "all": ids.len()}));
    // The line decides nothing here, only the score is told. So it is the usual one.
    let policy = AnalysisPolicy::create_with_uncertain(PersonFilter {
        uncertain_threshold: Some(OWNER_UNCERTAIN_THRESHOLD),
        ..PersonFilter::default()
    })
    .map_err(|_| "failed")?;
    let mut photos = futures_util::stream::iter(ids)
        .map(|id| {
            let client = client.clone();
            async move {
                let photo = tokio::spawn(async move { fetch(&client, id).await }).await;
                (id, photo.unwrap_or(Err("failed")))
            }
        })
        .buffered(AHEAD);
    let mut detector = None;
    let mut failures = 0;
    let mut unanswered = 0;
    while let Some((id, photo)) = photos.next().await {
        let photo = match photo? {
            Fetched::Photo(photo) => photo,
            Fetched::Unusable => {
                tell(json!({"type": "skipped", "id": id}));
                continue;
            }
            Fetched::Failed => {
                unanswered += 1;
                if unanswered == FAILURES {
                    return Err("server_away");
                }
                tell(json!({"type": "skipped", "id": id}));
                continue;
            }
        };
        unanswered = 0;
        let score = match judge(&mut detector, request, &photo, &policy).await {
            Ok(score) => score,
            // Only a program that still answers can be asked about the next photo.
            Err(error) => {
                if error.kind != Kind::Analysis {
                    detector = None;
                }
                failures += 1;
                if failures == FAILURES {
                    return Err("detector_broken");
                }
                tell(json!({"type": "skipped", "id": id}));
                continue;
            }
        };
        failures = 0;
        let file = format!("{id}.jpg");
        bootstrap::atomic_private(&request.folder.join(&file), &photo.picture, true)
            .map_err(|_| "failed")?;
        tell(json!({"type": "photo", "id": id, "score": score, "file": file}));
    }
    Ok(())
}

/// The folder without the pictures of the trial before, for this trial alone.
fn room(folder: &Path) -> Result<NativeLock> {
    bootstrap::private_directory(folder, true)?;
    let directory = Directory::open(folder, false)?;
    let lock = NativeLock::acquire(
        directory.open_file(LOCK.as_ref(), true, true)?,
        Duration::ZERO,
    )?;
    for name in directory.entries(100_000)? {
        if name != LOCK {
            bootstrap::remove_private(&folder.join(name))?;
        }
    }
    Ok(lock)
}

async fn sample(client: &ApiClient, count: u16) -> std::result::Result<Vec<i64>, Why> {
    let path = format!("/api/v1/photos/sample?count={count}");
    let (status, body) = patiently(|| client.relay(Method::GET, &path, None)).await?;
    match status {
        200 => serde_json::from_value(body["photos"].clone()).map_err(|_| "failed"),
        // A server from before these routes.
        404 => Err("server_too_old"),
        status => Err(refused(status)),
    }
}

struct Photo {
    bytes: Arc<Vec<u8>>,
    mime: &'static str,
    picture: Vec<u8>,
}

enum Fetched {
    Photo(Photo),
    /// Gone or not to be drawn, which says nothing about the rest.
    Unusable,
    /// The server fails with this one, and perhaps with all.
    Failed,
}

async fn fetch(client: &ApiClient, id: i64) -> std::result::Result<Fetched, Why> {
    let path = format!("/api/v1/photos/{id}/file");
    let (status, bytes) = patiently(|| client.photo(&path)).await?;
    match status {
        200 => {}
        404 => return Ok(Fetched::Unusable),
        500 => return Ok(Fetched::Failed),
        status => return Err(refused(status)),
    }
    let Some(mime) = image_mime(&bytes) else {
        return Ok(Fetched::Unusable);
    };
    let bytes = Arc::new(bytes);
    let picture = shown::picture_within(bytes.clone(), SIDE).await;
    Ok(picture.map_or(Fetched::Unusable, |picture| {
        Fetched::Photo(Photo {
            bytes,
            mime,
            picture,
        })
    }))
}

/// Asks again for a while when the server or its archive does not answer.
async fn patiently<T, F: Future<Output = Result<(u16, T)>>>(
    mut ask: impl FnMut() -> F,
) -> std::result::Result<(u16, T), Why> {
    let mut waits = Backoff::new(Duration::from_secs(1), Duration::from_secs(8));
    loop {
        let answer = ask().await;
        let fails = answer.as_ref().map_or(true, |(status, _)| *status >= 500);
        if !fails {
            return answer.map_err(|_| "failed");
        }
        let wait = waits.next_delay();
        if waits.failures() == TRIES {
            return answer.map_err(|_| "server_away");
        }
        tokio::time::sleep(wait).await;
    }
}

fn refused(status: u16) -> Why {
    match status {
        401 | 403 => "app_refused",
        503 => "storage_away",
        500.. => "server_away",
        _ => "failed",
    }
}

async fn judge(
    detector: &mut Option<Detector>,
    request: &Request,
    photo: &Photo,
    policy: &AnalysisPolicy,
) -> Result<f64> {
    let identity = hash_bytes(&photo.bytes)?;
    let scratch = request.folder.join(SCRATCH);
    bootstrap::atomic_private(&scratch, &photo.bytes, true)?;
    let program = match detector {
        Some(program) => program,
        None => detector.insert(Detector::start(&request.processor, &request.resources)?),
    };
    let judged = program.judge(&scratch, photo.mime, &identity, policy).await;
    bootstrap::remove_private(&scratch)?;
    judged?.score.ok_or_else(|| Error::new(Kind::Protocol))
}

#[cfg(test)]
#[path = "photo_trial_tests.rs"]
mod tests;
