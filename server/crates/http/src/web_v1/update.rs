//! The version of the server and its next one, and the word of the owner that all work stands
//! still.
use super::{ApiResult, WebV1State, changing, profiles::body, signed_in};
use axum::{
    Json,
    extract::{Request, State},
    http::HeaderMap,
};
use muselens_core::Error;
use muselens_core::contracts::maintenance::{Maintenance, MaintenanceChange};
use muselens_core::contracts::updates::{AgreeToUpdate, ServerUpdate};

pub(super) async fn show(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Json<ServerUpdate>> {
    signed_in(&s, &headers).await?;
    Ok(Json(s.updates.for_owner()))
}

pub(super) async fn agree(
    State(s): State<WebV1State>,
    request: Request,
) -> ApiResult<Json<ServerUpdate>> {
    let (parts, content) = request.into_parts();
    changing(&s, &parts.headers).await?;
    let answer: AgreeToUpdate = body(&parts.headers, content).await?;
    if answer.request_id.is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    s.updates.agree(answer.build)?;
    Ok(Json(s.updates.for_owner()))
}

pub(super) async fn maintenance(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Json<Maintenance>> {
    signed_in(&s, &headers).await?;
    Ok(Json(s.maintenance.maintenance().await?))
}

pub(super) async fn change_maintenance(
    State(s): State<WebV1State>,
    request: Request,
) -> ApiResult<Json<Maintenance>> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s, &parts.headers).await?;
    let wish: MaintenanceChange = body(&parts.headers, content).await?;
    if wish.request_id.is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    if wish.stop {
        s.maintenance.stop(&admin.username).await?;
    } else {
        s.maintenance.start(&admin.username).await?;
    }
    Ok(Json(s.maintenance.maintenance().await?))
}
