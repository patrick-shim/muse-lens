//! What a connected app shows and sets for the whole library: how many captions are missing,
//! and which photos are saved. It comes in with the key of its computer. An app never opens
//! the archive itself: a photo of it goes out here, after the server has checked its bytes.
//! The computers that write captions get their work here too.
use super::{
    ApiError, ApiResult,
    faces::{self, FacesDrawn},
    profiles::body,
};
use crate::{api::authenticated, base::updates::Updates};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State, rejection::PathRejection, rejection::QueryRejection},
    http::{HeaderMap, HeaderName, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use muselens_core::{
    Error, ErrorKind,
    computers::board::ComputerBoard,
    contracts::captions::{
        CaptionClaimWish, CaptionClaimed, CaptionFinish, CaptionFinished, CaptionOffers,
    },
    contracts::web::{
        CaptionCounts, ComputersNow, PhotoChoiceChange, PhotoChoiceState, PhotoSample,
        ServerHealth, SpeedChange, SpeedState,
    },
    photos::media::ByteIdentity,
    services::{
        control::{Agents, AuthenticationMode},
        web_views::{CaptionWork, HealthReader, LibraryOverview},
    },
};
use muselens_media::storage::FilesystemArchive;
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::Semaphore;
use uuid::Uuid;

/// Photos read from the archive at once. A further request waits for its turn.
const READS: usize = 4;
const LARGEST_SAMPLE: u16 = 3000;

/// The archive as this process sees it. Only this side of the server's contract knows it.
#[derive(Clone)]
pub struct Originals {
    files: Arc<FilesystemArchive>,
    turns: Arc<Semaphore>,
}
impl Originals {
    pub(super) fn archive(&self) -> Uuid {
        self.files.archive_uuid
    }
    pub fn new(files: FilesystemArchive) -> Self {
        Self {
            files: Arc::new(files),
            turns: Arc::new(Semaphore::new(READS)),
        }
    }
    pub(super) async fn read(
        &self,
        identity: ByteIdentity,
        places: Vec<(String, String)>,
    ) -> muselens_core::Result<Vec<u8>> {
        let turn = Arc::clone(&self.turns).acquire_owned().await;
        let files = Arc::clone(&self.files);
        tokio::task::spawn_blocking(move || {
            // Held until the disk has answered, also when the app went away.
            let _turn = turn;
            let mut away = false;
            for (folder, name) in &places {
                match files.photo_bytes(folder, name, &identity) {
                    Ok(bytes) => return Ok(bytes),
                    Err(error) => away |= error.kind == ErrorKind::Unavailable,
                }
            }
            Err(if away {
                Error::new(
                    ErrorKind::Unavailable,
                    "photos_unavailable",
                    "The photo archive cannot be read now.",
                )
            } else {
                Error::new(
                    ErrorKind::NotFound,
                    "photo_changed",
                    "The archive no longer holds this photo as it was recorded.",
                )
            })
        })
        .await
        .map_err(|_| Error::internal("The photo could not be read."))?
    }
}

#[derive(Clone)]
pub struct AppLibrary {
    pub agents: Arc<dyn Agents>,
    pub library: Arc<dyn LibraryOverview>,
    pub captions: Arc<dyn CaptionWork>,
    /// What the computers say of themselves.
    pub board: Arc<dyn ComputerBoard>,
    /// How the server itself does.
    pub health: Arc<dyn HealthReader>,
    pub updates: Updates,
    /// `None`: this process has no archive.
    pub originals: Option<Originals>,
    pub faces: FacesDrawn,
}

impl AppLibrary {
    /// The number of the computer that asks.
    pub(super) async fn computer(
        &self,
        headers: &HeaderMap,
        mode: AuthenticationMode,
    ) -> ApiResult<Uuid> {
        let agent = authenticated(self.agents.as_ref(), headers, None, mode).await?;
        Ok(agent.id)
    }
    /// No caption begins shortly before the server replaces itself. One that has begun may end.
    async fn admits_captions(&self) -> muselens_core::Result<()> {
        self.updates
            .admits_captions()
            .await?
            .then_some(())
            .ok_or_else(|| Error::unavailable("The server is about to be updated."))
    }
    pub(super) fn originals(&self) -> muselens_core::Result<&Originals> {
        self.originals
            .as_ref()
            .ok_or_else(|| Error::unavailable("This server has no photo archive."))
    }
}

/// Open at home only like all of `/api/v1`.
pub fn library_router(state: AppLibrary) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/computers", get(computers))
        .route("/api/v1/captions", get(captions))
        .route("/api/v1/captions/waiting", get(waiting))
        .route("/api/v1/photos/{id}/caption/claim", post(claim))
        .route("/api/v1/photos/{id}/caption/finish", post(finish))
        .route("/api/v1/photo-choice", get(choice).put(choose))
        .route("/api/v1/speed", get(speed).put(change_speed))
        .route("/api/v1/photos/sample", get(sample))
        .route("/api/v1/photos/{id}/file", get(file))
        .route("/api/v1/faces", get(faces::list))
        .route("/api/v1/faces/pictures", post(faces::pictures))
        .with_state(state)
}

async fn health(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<ServerHealth>> {
    let told = async {
        app.computer(&headers, AuthenticationMode::ReadOnly).await?;
        Ok(Json(app.health.health().await?))
    };
    // Both read nothing but the database. Everywhere else an outage has one code, as the
    // apps that are installed know no other.
    told.await.map_err(ApiError::of_the_database)
}

async fn computers(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<ComputersNow>> {
    let asking = app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    let mut now = app.library.computers(asking).await?;
    for computer in &mut now.computers {
        computer.said = app.board.said(computer.id);
        computer.ordered = app.board.last_order(computer.id);
    }
    Ok(Json(now))
}

async fn captions(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<CaptionCounts>> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    Ok(Json(app.library.caption_counts().await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitingQuery {
    #[serde(default = "newest")]
    before: i64,
    #[serde(default)]
    asked: bool,
}
fn newest() -> i64 {
    i64::MAX
}

async fn waiting(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
    query: Result<Query<WaitingQuery>, QueryRejection>,
) -> ApiResult<Json<CaptionOffers>> {
    let computer = app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    let Query(query) = query.map_err(|_| Error::invalid("The page of photos is not known."))?;
    app.admits_captions().await?;
    let archive = app.originals()?.archive();
    let photos = app
        .captions
        .waiting(computer, archive, query.before, query.asked)
        .await?;
    Ok(Json(CaptionOffers { archive, photos }))
}

fn missing() -> Error {
    Error::not_found("The library has no such photo.")
}

async fn claim(
    State(app): State<AppLibrary>,
    id: Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Json<CaptionClaimed>> {
    let (parts, content) = request.into_parts();
    let computer = app
        .computer(&parts.headers, AuthenticationMode::RecordUse)
        .await?;
    let Path(photo) = id.map_err(|_| missing())?;
    let writer: CaptionClaimWish = body(&parts.headers, content).await?;
    writer.validate()?;
    app.admits_captions().await?;
    let ticket = app.captions.claim(computer, photo, &writer).await?;
    Ok(Json(CaptionClaimed { ticket }))
}

async fn finish(
    State(app): State<AppLibrary>,
    id: Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Json<CaptionFinished>> {
    let (parts, content) = request.into_parts();
    let computer = app
        .computer(&parts.headers, AuthenticationMode::RecordUse)
        .await?;
    let Path(photo) = id.map_err(|_| missing())?;
    let CaptionFinish { ticket, outcome } = body(&parts.headers, content).await?;
    let ended = app
        .captions
        .finish(computer, photo, ticket, &outcome)
        .await?;
    Ok(Json(CaptionFinished { ended }))
}

async fn choice(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<PhotoChoiceState>> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    Ok(Json(app.library.photo_choice().await?))
}

async fn choose(
    State(app): State<AppLibrary>,
    request: Request,
) -> ApiResult<Json<PhotoChoiceState>> {
    let (parts, content) = request.into_parts();
    let actor = app
        .computer(&parts.headers, AuthenticationMode::RecordUse)
        .await?;
    let change: PhotoChoiceChange = body(&parts.headers, content).await?;
    Ok(Json(
        app.library
            .choose_photos(&change, &actor.to_string())
            .await?,
    ))
}

async fn speed(State(app): State<AppLibrary>, headers: HeaderMap) -> ApiResult<Json<SpeedState>> {
    let asking = app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    Ok(Json(app.library.speed(Some(asking)).await?))
}

async fn change_speed(
    State(app): State<AppLibrary>,
    request: Request,
) -> ApiResult<Json<SpeedState>> {
    let (parts, content) = request.into_parts();
    let actor = app
        .computer(&parts.headers, AuthenticationMode::RecordUse)
        .await?;
    let change: SpeedChange = body(&parts.headers, content).await?;
    changes(&change)?;
    Ok(Json(
        app.library
            .change_speed(&change, &actor.to_string(), Some(actor))
            .await?,
    ))
}

/// Somebody who asks for nothing made a mistake.
pub(super) fn changes(change: &SpeedChange) -> muselens_core::Result<()> {
    if *change == SpeedChange::default() {
        return Err(Error::invalid("The change is empty."));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleQuery {
    count: u16,
}

async fn sample(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
    query: Result<Query<SampleQuery>, QueryRejection>,
) -> ApiResult<Json<PhotoSample>> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    let count = query
        .ok()
        .map(|query| query.count)
        .filter(|count| (1..=LARGEST_SAMPLE).contains(count))
        .ok_or_else(|| Error::invalid("The number of photos is out of range."))?;
    let archive = app.originals()?.archive();
    Ok(Json(app.library.photo_sample(archive, count).await?))
}

/// The bytes exactly as they are kept. What kind of picture they are is for the app to see.
async fn file(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
    id: Result<Path<i64>, PathRejection>,
) -> ApiResult<Response> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    let Path(id) = id.map_err(|_| missing())?;
    let originals = app.originals()?;
    let photo = app
        .library
        .kept_photo(originals.archive(), id)
        .await?
        .ok_or_else(missing)?;
    let sha256 = photo.identity.sha256.clone();
    let bytes = originals.read(photo.identity, photo.places).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
            (header::ETAG, format!("\"{sha256}\"")),
            (HeaderName::from_static("x-content-sha256"), sha256),
        ],
        bytes,
    )
        .into_response())
}
