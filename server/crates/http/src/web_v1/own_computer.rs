//! What a connected computer says of itself and changes about itself at the server: how its work
//! stands, its name, and that it is connected at all. It comes in with its own key, so it can do
//! none of it to another one. That one it can only ask for what its owner can press there.
use super::{ApiResult, profiles::body};
use crate::api::authenticated;
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    routing::{post, put},
};
use muselens_core::{
    collection::chosen::Leaves,
    computers::board::{Asker, ComputerBoard},
    contracts::computers::{LeaveServer, OwnName, ServerLeft},
    contracts::orders::{GivenOrder, OrderComputer, SayState, StateHeard},
    services::control::{AgentAdministration, Agents, AuthenticationMode},
};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct OwnComputer {
    pub agents: Arc<dyn Agents>,
    pub computers: Arc<dyn AgentAdministration>,
    pub board: Arc<dyn ComputerBoard>,
}

/// Open at home only like all of `/api/v1`.
pub fn own_computer_router(state: OwnComputer) -> Router {
    Router::new()
        .route("/api/v1/computers/own/name", put(name))
        .route("/api/v1/computers/own/disconnect", post(disconnect))
        .route("/api/v1/computers/own/state", put(state_of))
        .route("/api/v1/computers/{id}/order", post(order))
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

async fn state_of(State(app): State<OwnComputer>, request: Request) -> ApiResult<Json<StateHeard>> {
    let (own, said): (_, SayState) = asked(&app, request).await?;
    let order = app.board.say(own, said).await?;
    Ok(Json(StateHeard { order }))
}

async fn order(
    State(app): State<OwnComputer>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<StateHeard>> {
    let (own, wish): (_, OrderComputer) = asked(&app, request).await?;
    app.board
        .order(id, wish.request_id, wish.order, Asker::Computer(own))
        .await?;
    Ok(Json(StateHeard {
        order: Some(GivenOrder {
            id: wish.request_id,
            order: wish.order,
        }),
    }))
}
