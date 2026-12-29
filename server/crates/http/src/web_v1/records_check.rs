//! Whether the records keep what they promise. Open at home only.
use super::{ApiResult, WebV1State, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, State},
    http::HeaderMap,
};
use muselens_core::{
    archive::records_check::RecordsReader, contracts::records_check::RecordsCheck,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct RecordsCheckState {
    pub page: WebV1State,
    pub records: Arc<dyn RecordsReader>,
}
impl FromRef<RecordsCheckState> for WebV1State {
    fn from_ref(state: &RecordsCheckState) -> Self {
        state.page.clone()
    }
}

pub(crate) fn routes() -> Routes<RecordsCheckState> {
    Routes::new().get("/web/v1/records-check", check)
}

async fn check(
    State(s): State<RecordsCheckState>,
    headers: HeaderMap,
) -> ApiResult<Json<RecordsCheck>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.records.check().await?))
}
