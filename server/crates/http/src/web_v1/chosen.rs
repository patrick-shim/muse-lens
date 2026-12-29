//! The profiles that a computer collects from by itself, for the computer that asks.
use super::{ApiResult, profiles::body};
use crate::api::authenticated;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::HeaderMap,
    routing::{get, post, put},
};
use muselens_core::{
    collection::chosen::ChosenStore,
    contracts::chosen::{Chosen, ChosenChange, ChosenLeft, ChosenNow, ChosenPassed},
    services::control::{Agents, AuthenticationMode},
};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppChosen {
    pub agents: Arc<dyn Agents>,
    pub store: Arc<dyn ChosenStore>,
}
/// Open at home only like all of `/api/v1`. The computer is known by its key alone.
pub fn chosen_router(state: AppChosen) -> Router {
    Router::new()
        .route("/api/v1/chosen", get(show).put(change))
        .route("/api/v1/chosen/left", post(left))
        .route("/api/v1/chosen/passed", post(passed))
        .route("/api/v1/chosen/now", put(picked))
        .with_state(state)
}

async fn show(State(app): State<AppChosen>, headers: HeaderMap) -> ApiResult<Json<Chosen>> {
    // It asks three times a minute, so this tells that its app runs.
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &headers, None, mode).await?;
    Ok(Json(app.store.chosen(Some(computer.id)).await?))
}
async fn change(State(app): State<AppChosen>, request: Request) -> ApiResult<Json<Chosen>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let change: ChosenChange = body(&parts.headers, content).await?;
    Ok(Json(app.store.choose(computer.id, &change).await?))
}
async fn left(State(app): State<AppChosen>, request: Request) -> ApiResult<Json<Chosen>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let one: ChosenLeft = body(&parts.headers, content).await?;
    Ok(Json(app.store.left(computer.id, &one).await?))
}
async fn passed(State(app): State<AppChosen>, request: Request) -> ApiResult<Json<Chosen>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let one: ChosenPassed = body(&parts.headers, content).await?;
    Ok(Json(app.store.passed(computer.id, &one).await?))
}
async fn picked(State(app): State<AppChosen>, request: Request) -> ApiResult<Json<Chosen>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let now: ChosenNow = body(&parts.headers, content).await?;
    Ok(Json(app.store.picked(computer.id, &now).await?))
}
