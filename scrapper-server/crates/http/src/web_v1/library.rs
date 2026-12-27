//! What a connected app shows and sets for the whole library: how many captions are missing,
//! and which photos are saved. It comes in with the key of its computer.
use super::{ApiResult, profiles::body};
use crate::api::authenticated;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::HeaderMap,
    routing::get,
};
use scrapper_core::{
    contracts::web::{CaptionCounts, PhotoChoiceChange, PhotoChoiceState},
    control::{Agents, AuthenticationMode},
    web_views::LibraryOverview,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppLibrary {
    pub agents: Arc<dyn Agents>,
    pub library: Arc<dyn LibraryOverview>,
}

impl AppLibrary {
    /// The number of the computer that asks.
    async fn computer(&self, headers: &HeaderMap, mode: AuthenticationMode) -> ApiResult<String> {
        let agent = authenticated(self.agents.as_ref(), headers, None, mode).await?;
        Ok(agent.id.to_string())
    }
}

/// Open at home only like all of `/api/v1`.
pub fn library_router(state: AppLibrary) -> Router {
    Router::new()
        .route("/api/v1/captions", get(captions))
        .route("/api/v1/photo-choice", get(choice).put(choose))
        .with_state(state)
}

async fn captions(
    State(app): State<AppLibrary>,
    headers: HeaderMap,
) -> ApiResult<Json<CaptionCounts>> {
    app.computer(&headers, AuthenticationMode::ReadOnly).await?;
    Ok(Json(app.library.caption_counts().await?))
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
        app.library.choose_photos(change.choice, &actor).await?,
    ))
}
