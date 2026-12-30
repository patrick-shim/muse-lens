//! What a connected computer changes about itself at the server: its name, and that it is
//! connected at all. It comes in with its own key, so it can do neither to another one.
use super::{ApiResult, profiles::body};
use crate::api::authenticated;
use axum::{
    Json, Router,
    extract::{Request, State},
    routing::{post, put},
};
use muselens_core::{
    collection::chosen::Leaves,
    contracts::computers::{LeaveServer, OwnName, ServerLeft},
    services::control::{AgentAdministration, Agents, AuthenticationMode},
};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct OwnComputer {
    pub agents: Arc<dyn Agents>,
    pub computers: Arc<dyn AgentAdministration>,
}

/// Open at home only like all of `/api/v1`.
pub fn own_computer_router(state: OwnComputer) -> Router {
    Router::new()
        .route("/api/v1/computers/own/name", put(name))
        .route("/api/v1/computers/own/disconnect", post(disconnect))
        .with_state(state)
}

/// Which computer asks, and for what.
async fn asked<T: DeserializeOwned>(app: &OwnComputer, request: Request) -> ApiResult<(Uuid, T)> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    Ok((computer.id, body(&parts.headers, content).await?))
}

async fn name(State(app): State<OwnComputer>, request: Request) -> ApiResult<Json<OwnName>> {
    let (own, wish): (_, OwnName) = asked(&app, request).await?;
    let name = app
        .computers
        .name_agent(own, &wish.name, &own.to_string())
        .await?;
    Ok(Json(OwnName { name }))
}

async fn disconnect(
    State(app): State<OwnComputer>,
    request: Request,
) -> ApiResult<Json<ServerLeft>> {
    let (own, LeaveServer {}) = asked(&app, request).await?;
    app.computers
        .revoke_agent(own, Leaves::Stay, &own.to_string())
        .await?;
    Ok(Json(ServerLeft { disconnected: true }))
}
