//! The gallery: lists of photos, one photo with its captions, and the pictures themselves.
//! Open at home only, as nothing of it may leave the house.
mod ready;
pub(crate) use ready::Ready;

use super::{ApiResult, Originals, WebV1State, changing, pages, profiles::body_up_to, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, Path, RawQuery, Request, State, rejection::PathRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use muselens_core::{
    Error, ErrorKind, Result,
    archive::gallery::{CaptionOutcome, Gallery, GalleryQuestion, LARGEST_PAGE, PhotoFile},
    base::limits::OWNER_CAPTION_BYTES,
    captions::clip,
    contracts::gallery::{
        CaptionAsk, CaptionChanged, CaptionChoose, CaptionLength, CaptionMeasure, CaptionSave,
        CaptionsMissing, GalleryCounts, GalleryFolders, GalleryPage, GalleryView, PhotoDetail,
    },
};
use muselens_media::storage::thumbnails::{Size, Thumbnails, smaller};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use tokio::sync::Semaphore;
use uuid::Uuid;

/// Photos made smaller at once. Each takes a processor and the memory of its pixels.
const DRAWN: usize = 3;
const PAGE: u16 = 60;
/// A letter can take six bytes in JSON.
const CAPTION_BODY: usize = OWNER_CAPTION_BYTES * 6 + 1024;

/// The pictures of the gallery, from the archive or from the small copies.
#[derive(Clone)]
pub struct Pictures {
    originals: Originals,
    thumbnails: Arc<Thumbnails>,
    turns: Arc<Semaphore>,
}
impl Pictures {
    pub fn new(originals: Originals, thumbnails: Thumbnails) -> Self {
        Self {
            originals,
            thumbnails: Arc::new(thumbnails),
            turns: Arc::new(Semaphore::new(DRAWN)),
        }
    }
    async fn original(&self, photo: PhotoFile) -> Result<Vec<u8>> {
        let identity = photo.identity.ok_or_else(unseen)?;
        if photo.places.is_empty() {
            return Err(Error::not_found("The photo is no longer in the archive."));
        }
        self.originals.read(identity, photo.places).await
    }
    async fn has(&self, sha256: &str, size: Size) -> bool {
        let (kept, name) = (Arc::clone(&self.thumbnails), sha256.to_owned());
        away(move || Ok(kept.has(&name, size)))
            .await
            .unwrap_or(false)
    }
    async fn small(&self, photo: PhotoFile, size: Size) -> Result<Vec<u8>> {
        let sha256 = photo.sha256.clone();
        let (kept, name) = (Arc::clone(&self.thumbnails), sha256.clone());
        // Also of a photo that is gone: so the owner sees what was removed.
        if let Some(bytes) = away(move || Ok(kept.kept(&name, size))).await? {
            return Ok(bytes);
        }
        let gone = photo.places.is_empty();
        let original = match self.original(photo).await {
            // Of a photo that is gone the small copy is all there is.
            Err(_) if gone && size == Size::Large => {
                let (kept, name) = (Arc::clone(&self.thumbnails), sha256.clone());
                let small = away(move || Ok(kept.kept(&name, Size::Small))).await?;
                return small.ok_or_else(unseen);
            }
            other => other?,
        };
        let turn = Arc::clone(&self.turns).acquire_owned().await;
        let thumbnails = Arc::clone(&self.thumbnails);
        away(move || {
            let _turn = turn;
            let bytes = smaller(&original, size).map_err(|_| unseen())?;
            thumbnails.keep(&sha256, size, &bytes);
            Ok(bytes)
        })
        .await
    }
}
fn unseen() -> Error {
    Error::new(
        ErrorKind::NotFound,
        "photo_unreadable",
        "This photo cannot be shown.",
    )
}
/// Away from the requests that wait, as the disk and the pixels take their time.
async fn away<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::internal("The photo could not be read."))?
}

#[derive(Clone)]
pub struct GalleryState {
    pub page: WebV1State,
    pub library: Arc<dyn Gallery>,
    /// `None`: this process has no archive.
    pub pictures: Option<Pictures>,
}
impl GalleryState {
    fn pictures(&self) -> Result<&Pictures> {
        self.pictures
            .as_ref()
            .ok_or_else(|| Error::unavailable("This server has no photo archive."))
    }
}
impl FromRef<GalleryState> for WebV1State {
    fn from_ref(state: &GalleryState) -> Self {
        state.page.clone()
    }
}

pub(crate) fn routes() -> Routes<GalleryState> {
    Routes::new()
        .get("/app/gallery", pages::page)
        .get("/web/v1/photos", list)
        .get("/web/v1/photos/counts", counts)
        .get("/web/v1/photos/folders", folders)
        .get("/web/v1/photos/{id}", show)
        .get("/web/v1/photos/{id}/thumb/{size}", thumb)
        .get("/web/v1/photos/{id}/original", original)
        .put("/web/v1/photos/{id}/caption", save)
        .put("/web/v1/photos/{id}/caption/current", choose)
        .get("/web/v1/captions/missing", captions_missing)
        .post("/web/v1/captions/length", measure)
        .post("/web/v1/photos/{id}/caption/job", ask)
        .post("/web/v1/photos/{id}/caption/job/cancel", call_off)
}

fn missing() -> Error {
    Error::not_found("The library has no such photo.")
}
fn number(id: std::result::Result<Path<i64>, PathRejection>) -> Result<i64> {
    id.map(|Path(id)| id).map_err(|_| missing())
}

fn question(query: Option<&str>) -> Result<GalleryQuestion> {
    let wrong = || Error::invalid("The question is not known.");
    let mut question = GalleryQuestion {
        limit: PAGE,
        ..GalleryQuestion::default()
    };
    let mut seen = Vec::new();
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        if value.len() > 1024 || seen.contains(&key) {
            return Err(wrong());
        }
        match key.as_ref() {
            "view" => {
                question.view = serde_json::from_value::<GalleryView>(value.as_ref().into())
                    .map_err(|_| wrong())?;
            }
            "folder" if !value.contains('\0') => question.folder = Some(value.into_owned()),
            "q" => question.words = GalleryQuestion::words(&value)?,
            "reason"
                if (1..=64).contains(&value.len())
                    && value.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') =>
            {
                question.reason = Some(value.into_owned());
            }
            "cursor" => question.cursor = Some(value.parse()?),
            "limit" => {
                question.limit = value
                    .parse()
                    .ok()
                    .filter(|limit| (1..=LARGEST_PAGE).contains(limit))
                    .ok_or_else(wrong)?;
            }
            _ => return Err(wrong()),
        }
        seen.push(key);
    }
    if question.reason.is_some() && question.view != GalleryView::WithoutCaption {
        return Err(wrong());
    }
    Ok(question)
}

async fn list(
    State(s): State<GalleryState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<GalleryPage>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.page(&question(query.as_deref())?).await?))
}

async fn counts(
    State(s): State<GalleryState>,
    headers: HeaderMap,
) -> ApiResult<Json<GalleryCounts>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.counts().await?))
}

async fn captions_missing(
    State(s): State<GalleryState>,
    headers: HeaderMap,
) -> ApiResult<Json<CaptionsMissing>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.missing().await?))
}

async fn folders(
    State(s): State<GalleryState>,
    headers: HeaderMap,
) -> ApiResult<Json<GalleryFolders>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.folders().await?))
}

async fn show(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    headers: HeaderMap,
) -> ApiResult<Json<PhotoDetail>> {
    signed_in(&s.page, &headers).await?;
    let photo = s.library.photo(number(id)?).await?;
    Ok(Json(photo.ok_or_else(missing)?))
}

async fn thumb(
    State(s): State<GalleryState>,
    which: std::result::Result<Path<(i64, String)>, PathRejection>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    signed_in(&s.page, &headers).await?;
    let Path((id, size)) = which.map_err(|_| missing())?;
    let size = Size::named(&size).ok_or_else(missing)?;
    let photo = s.library.file(id).await?.ok_or_else(missing)?;
    let bytes = s.pictures()?.small(photo, size).await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response())
}

/// To keep it, never to be drawn by the page.
async fn original(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    signed_in(&s.page, &headers).await?;
    let photo = s.library.file(number(id)?).await?.ok_or_else(missing)?;
    let name = photo.places.first().map(|(_, name)| name.clone());
    let bytes = s.pictures()?.original(photo).await?;
    // Any language, as RFC 6266 writes it.
    let name: String = name
        .unwrap_or_default()
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename*=UTF-8''{name}"),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Who asks, checked before the body is read, and what they ask for.
async fn asked<T: DeserializeOwned>(
    s: &GalleryState,
    request: Request,
    id: impl Fn(&T) -> Uuid,
) -> ApiResult<(String, T)> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s.page, &parts.headers).await?;
    let input = body_up_to(&parts.headers, content, CAPTION_BODY).await?;
    if id(&input).is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    Ok((admin.username, input))
}

fn answer(outcome: Option<CaptionOutcome>) -> ApiResult<Response> {
    match outcome.ok_or_else(missing)? {
        CaptionOutcome::Done(photo) => Ok(Json(*photo).into_response()),
        CaptionOutcome::Changed(photo) => Ok((
            StatusCode::CONFLICT,
            Json(CaptionChanged {
                code: "caption_changed".into(),
                message: "The caption or its photo changed elsewhere.".into(),
                retryable: false,
                photo: *photo,
            }),
        )
            .into_response()),
    }
}

/// How long a text of the owner is for training. It only informs: every text can be saved.
async fn measure(
    State(s): State<GalleryState>,
    request: Request,
) -> ApiResult<Json<CaptionLength>> {
    let (_, input) = asked(&s, request, |input: &CaptionMeasure| input.request_id).await?;
    let tokens = clip::tokens(input.text.trim());
    Ok(Json(CaptionLength {
        tokens: u32::try_from(tokens).ok(),
        most: clip::MOST,
    }))
}

async fn save(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Response> {
    let (_, input) = asked(&s, request, |input: &CaptionSave| input.request_id).await?;
    let text = input.text.trim();
    answer(
        s.library
            .save_caption(number(id)?, input.shown, text)
            .await?,
    )
}

async fn choose(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Response> {
    let (_, input) = asked(&s, request, |input: &CaptionChoose| input.request_id).await?;
    answer(
        s.library
            .choose_caption(number(id)?, input.shown, input.caption)
            .await?,
    )
}

async fn ask(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Response> {
    let (who, _) = asked(&s, request, |input: &CaptionAsk| input.request_id).await?;
    answer(s.library.ask_caption(number(id)?, &who).await?)
}

async fn call_off(
    State(s): State<GalleryState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> ApiResult<Response> {
    let _ = asked(&s, request, |input: &CaptionAsk| input.request_id).await?;
    answer(s.library.call_off_caption(number(id)?).await?)
}
