//! The check of the whole archive: when it runs, what it found, and the answer to its
//! question. Open at home only, as the names of files are in it.
use super::{ApiResult, WebV1State, cleanup::asked, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, Request, State},
    http::HeaderMap,
};
use muselens_core::{
    archive::library_check::ArchiveCheckDesk,
    contracts::archive_check::{AnswerCheck, ArchiveCheck, ChangeCheckSchedule, RunCheck},
};
use std::sync::Arc;

#[derive(Clone)]
pub struct ArchiveCheckState {
    pub page: WebV1State,
    pub desk: Arc<dyn ArchiveCheckDesk>,
}
impl FromRef<ArchiveCheckState> for WebV1State {
    fn from_ref(state: &ArchiveCheckState) -> Self {
        state.page.clone()
    }
}

pub(crate) fn routes() -> Routes<ArchiveCheckState> {
    Routes::new()
        .get("/web/v1/archive-check", status)
        .post("/web/v1/archive-check/run", run)
        .post("/web/v1/archive-check/answer", answer)
        .post("/web/v1/archive-check/schedule", schedule)
}

async fn status(
    State(s): State<ArchiveCheckState>,
    headers: HeaderMap,
) -> ApiResult<Json<ArchiveCheck>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.desk.status().await?))
}
async fn run(
    State(s): State<ArchiveCheckState>,
    request: Request,
) -> ApiResult<Json<ArchiveCheck>> {
    let (who, input) = asked(&s.page, request, |input: &RunCheck| input.request_id).await?;
    s.desk.run(input.kind, &who).await?;
    Ok(Json(s.desk.status().await?))
}
async fn answer(
    State(s): State<ArchiveCheckState>,
    request: Request,
) -> ApiResult<Json<ArchiveCheck>> {
    let (who, input) = asked(&s.page, request, |input: &AnswerCheck| input.request_id).await?;
    s.desk.answer(&input.until, input.yes, &who).await?;
    Ok(Json(s.desk.status().await?))
}
async fn schedule(
    State(s): State<ArchiveCheckState>,
    request: Request,
) -> ApiResult<Json<ArchiveCheck>> {
    let (who, input) = asked(&s.page, request, |input: &ChangeCheckSchedule| {
        input.request_id
    })
    .await?;
    s.desk.schedule(input.schedule, &who).await?;
    Ok(Json(s.desk.status().await?))
}
