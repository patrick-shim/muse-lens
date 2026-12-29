//! What holds for all computers, for the administrator: how fast and at which hours they collect,
//! and which photos they save. Open at home only.
use super::{ApiResult, WebV1State, cleanup::asked, library::changes, pages, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, Request, State},
    http::HeaderMap,
};
use muselens_core::{
    contracts::web::{ChangePhotoChoice, ChangeSpeed, PhotoChoiceState, SpeedState},
    services::web_views::LibraryOverview,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct SpeedDesk {
    pub page: WebV1State,
    pub library: Arc<dyn LibraryOverview>,
}
impl FromRef<SpeedDesk> for WebV1State {
    fn from_ref(state: &SpeedDesk) -> Self {
        state.page.clone()
    }
}

pub(crate) fn routes() -> Routes<SpeedDesk> {
    Routes::new()
        .get("/app/settings", pages::page)
        .get("/web/v1/speed", show)
        .post("/web/v1/speed", change)
        .get("/web/v1/photo-choice", choice)
        .post("/web/v1/photo-choice", choose)
}

async fn show(State(s): State<SpeedDesk>, headers: HeaderMap) -> ApiResult<Json<SpeedState>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.speed().await?))
}
async fn change(State(s): State<SpeedDesk>, request: Request) -> ApiResult<Json<SpeedState>> {
    let (who, input) = asked(&s.page, request, |input: &ChangeSpeed| input.request_id).await?;
    changes(&input.change)?;
    Ok(Json(s.library.change_speed(&input.change, &who).await?))
}

async fn choice(
    State(s): State<SpeedDesk>,
    headers: HeaderMap,
) -> ApiResult<Json<PhotoChoiceState>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.library.photo_choice().await?))
}
async fn choose(State(s): State<SpeedDesk>, request: Request) -> ApiResult<Json<PhotoChoiceState>> {
    let (who, input) = asked(&s.page, request, |input: &ChangePhotoChoice| {
        input.request_id
    })
    .await?;
    Ok(Json(s.library.choose_photos(&input.change, &who).await?))
}
