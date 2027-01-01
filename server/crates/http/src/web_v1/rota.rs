//! The five profiles that the server draws for each computer: an app asks what comes next, and
//! the administrator looks at all of it and turns it on or off.
use super::{ApiResult, WebV1State, cleanup::asked, profiles::body, signed_in};
use crate::{api::authenticated, base::routers::Routes};
use axum::{
    Json, Router,
    extract::{FromRef, Request, State},
    http::HeaderMap,
    routing::post,
};
use muselens_core::{
    collection::rota::RotaStore,
    contracts::rota::{ChangeRota, RotaAsk, RotaNext, RotaState},
    services::control::{Agents, AuthenticationMode},
};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppRota {
    pub agents: Arc<dyn Agents>,
    pub store: Arc<dyn RotaStore>,
}
/// Open at home only like all of `/api/v1`. The computer is known by its key alone.
pub fn rota_router(state: AppRota) -> Router {
    Router::new()
        .route("/api/v1/rota/next", post(next))
        .with_state(state)
}

async fn next(State(app): State<AppRota>, request: Request) -> ApiResult<Json<RotaNext>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let ask: RotaAsk = body(&parts.headers, content).await?;
    Ok(Json(app.store.next(computer.id, &ask).await?))
}

#[derive(Clone)]
pub struct RotaDesk {
    pub page: WebV1State,
    pub store: Arc<dyn RotaStore>,
}
impl FromRef<RotaDesk> for WebV1State {
    fn from_ref(state: &RotaDesk) -> Self {
        state.page.clone()
    }
}
/// For the administrator, at home only.
pub(crate) fn routes() -> Routes<RotaDesk> {
    Routes::new()
        .get("/web/v1/rota", show)
        .post("/web/v1/rota", change)
}

async fn show(State(s): State<RotaDesk>, headers: HeaderMap) -> ApiResult<Json<RotaState>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.store.state().await?))
}
async fn change(State(s): State<RotaDesk>, request: Request) -> ApiResult<Json<RotaState>> {
    let (who, input) = asked(&s.page, request, |input: &ChangeRota| input.request_id).await?;
    Ok(Json(s.store.switch(input.change.on, &who).await?))
}
