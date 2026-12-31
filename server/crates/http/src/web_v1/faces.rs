//! The small picture that stands for each profile on the screens of the apps, the same on every
//! computer. An app asks which photos these are, and then only for the pictures that it does not
//! have. They are drawn from the archive once and kept in memory: a few hundred of ten thousand
//! bytes each.
use super::{ApiResult, library::AppLibrary, profiles::body};
use axum::{
    Json,
    extract::{Request, State},
    http::HeaderMap,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use muselens_core::{
    Error, ErrorKind,
    contracts::web::{FACES_AT_ONCE, FacePicture, FacePictures, Faces, FacesWanted},
    services::control::AuthenticationMode,
};
use muselens_media::storage::thumbnails::face;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Mutex;

/// More than anybody has profiles. Beyond it they are drawn anew.
const KEPT: usize = 1000;

/// The pictures by the numbers of their photos, whose bytes never change. Whoever draws one holds
/// the lock, so several apps that begin together have each photo read once.
#[derive(Clone, Default)]
pub struct FacesDrawn(Arc<Mutex<HashMap<i64, String>>>);

pub(super) async fn list(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<Faces>> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    let archive = app.originals()?.archive();
    Ok(Json(app.library.faces(archive).await?))
}

pub(super) async fn pictures(
    State(app): State<AppLibrary>,
    request: Request,
) -> ApiResult<Json<FacePictures>> {
    let (parts, content) = request.into_parts();
    app.computer(&parts.headers, AuthenticationMode::ReadOnly)
        .await?;
    let FacesWanted { photos } = body(&parts.headers, content).await?;
    if photos.is_empty() || photos.len() > FACES_AT_ONCE {
        return Err(Error::invalid("The number of photos is out of range.").into());
    }
    let mut pictures = Vec::with_capacity(photos.len());
    for photo in photos {
        match picture(&app, photo).await {
            Ok(jpeg) => pictures.push(FacePicture { photo, jpeg }),
            // One that is gone or cannot be read does not keep the others.
            Err(error) if error.kind == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Json(FacePictures { pictures }))
}

async fn picture(app: &AppLibrary, photo: i64) -> muselens_core::Result<String> {
    let mut drawn = app.faces.0.lock().await;
    if let Some(jpeg) = drawn.get(&photo) {
        return Ok(jpeg.clone());
    }
    let originals = app.originals()?;
    let missing = || Error::not_found("The library has no such photo.");
    let kept = app.library.kept_photo(originals.archive(), photo).await?;
    let kept = kept.ok_or_else(missing)?;
    let bytes = originals.read(kept.identity, kept.places).await?;
    let jpeg = tokio::task::spawn_blocking(move || face(&bytes))
        .await
        .map_err(|_| Error::internal("The photo could not be read."))?
        .map_err(|_| missing())?;
    let jpeg = STANDARD.encode(jpeg);
    if drawn.len() >= KEPT {
        drawn.clear();
    }
    drawn.insert(photo, jpeg.clone());
    Ok(jpeg)
}
