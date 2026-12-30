//! The connected computers, and those that ask to be connected. Open at home only: outside
//! nobody can stand before the new computer and compare its number.
use super::{ApiResult, WebV1State, cleanup::asked, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, Path, Request, State},
    http::HeaderMap,
    response::Response,
};
use muselens_core::{
    Error,
    collection::chosen::Leaves,
    computers::{
        board::{Asker, ComputerBoard},
        connecting::ComputerDesk,
    },
    contracts::computers::{
        AcceptComputer, ComputerAction, Computers, DisconnectComputer, NameComputer,
    },
    contracts::orders::OrderComputer,
    services::control::AgentAdministration,
};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct ComputersState {
    pub page: WebV1State,
    pub desk: Arc<dyn ComputerDesk>,
    pub agents: Arc<dyn AgentAdministration>,
    pub board: Arc<dyn ComputerBoard>,
}
impl FromRef<ComputersState> for WebV1State {
    fn from_ref(state: &ComputersState) -> Self {
        state.page.clone()
    }
}
impl ComputersState {
    async fn now(&self) -> ApiResult<Json<Computers>> {
        let (waiting, mut computers) = self.desk.computers().await?;
        for computer in computers.iter_mut().filter(|one| one.connected) {
            computer.said = self.board.said(computer.id);
            computer.ordered = self.board.last_order(computer.id);
        }
        Ok(Json(Computers {
            address: self.page.addresses.home.clone(),
            waiting,
            computers,
            installers: self.page.updates.installers(),
        }))
    }
}

pub(crate) fn routes() -> Routes<ComputersState> {
    Routes::new()
        .get("/app/computers", super::pages::page)
        .get("/web/v1/computers", list)
        .get("/web/v1/computers/installers/{file}", installer)
        .post("/web/v1/computers/requests/{id}/accept", accept)
        .post("/web/v1/computers/requests/{id}/decline", decline)
        .post("/web/v1/computers/{id}/disconnect", disconnect)
        .post("/web/v1/computers/{id}/name", name)
        .post("/web/v1/computers/{id}/order", order)
}

async fn list(State(s): State<ComputersState>, headers: HeaderMap) -> ApiResult<Json<Computers>> {
    signed_in(&s.page, &headers).await?;
    s.now().await
}
/// A computer without the app gets it from here, so that the address of the server is enough.
async fn installer(
    State(s): State<ComputersState>,
    Path(file): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    signed_in(&s.page, &headers).await?;
    Ok(s.page.updates.installer(&file, &headers).await?)
}
async fn accept(
    State(s): State<ComputersState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Computers>> {
    let (who, input) = asked(&s.page, request, |input: &AcceptComputer| input.request_id).await?;
    s.desk.accept(id, input.same, &who).await?;
    s.now().await
}
async fn decline(
    State(s): State<ComputersState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Computers>> {
    let (who, _) = asked(&s.page, request, |input: &ComputerAction| input.request_id).await?;
    s.desk.decline(id, &who).await?;
    s.now().await
}
async fn disconnect(
    State(s): State<ComputersState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Computers>> {
    let (who, input) = asked(&s.page, request, |input: &DisconnectComputer| {
        input.request_id
    })
    .await?;
    let sets = match (input.sets_to, input.sets_end) {
        (None, false) => Leaves::Stay,
        (None, true) => Leaves::End,
        (Some(to), false) if to != id => Leaves::To(to),
        _ => return Err(Error::invalid("The sets cannot go there.").into()),
    };
    s.agents.revoke_agent(id, sets, &who).await?;
    s.now().await
}
async fn name(
    State(s): State<ComputersState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Computers>> {
    let (who, input) = asked(&s.page, request, |input: &NameComputer| input.request_id).await?;
    s.agents.name_agent(id, &input.name, &who).await?;
    s.now().await
}
/// The answer shows the order. What became of it is there with a later look.
async fn order(
    State(s): State<ComputersState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Computers>> {
    let (who, input) = asked(&s.page, request, |input: &OrderComputer| input.request_id).await?;
    s.board
        .order(id, input.request_id, input.order, Asker::Owner(&who))
        .await?;
    s.now().await
}
