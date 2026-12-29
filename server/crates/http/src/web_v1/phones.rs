//! The phones that are notified. They are added and removed from the address that a phone opens,
//! which is also the one outside.
use super::{ApiResult, WebV1State, changing, profiles::body, signed_in};
use axum::{
    Json,
    extract::{Path, Request, State},
    http::HeaderMap,
};
use muselens_core::{
    Error,
    contracts::phones::{PhoneAdd, PhoneChange, Phones},
};
use uuid::Uuid;

fn known(request: Uuid) -> muselens_core::Result<()> {
    if request.is_nil() {
        return Err(Error::invalid("Request validation failed."));
    }
    Ok(())
}

pub(super) async fn list(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Json<Phones>> {
    signed_in(&s, &headers).await?;
    Ok(Json(s.phones.shown().await?))
}

pub(super) async fn add(State(s): State<WebV1State>, request: Request) -> ApiResult<Json<Phones>> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s, &parts.headers).await?;
    let wish: PhoneAdd = body(&parts.headers, content).await?;
    known(wish.request_id)?;
    s.phones.add(wish, &admin.username).await?;
    Ok(Json(s.phones.shown().await?))
}

pub(super) async fn remove(
    State(s): State<WebV1State>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Phones>> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s, &parts.headers).await?;
    let wish: PhoneChange = body(&parts.headers, content).await?;
    known(wish.request_id)?;
    s.phones.remove(id, &admin.username).await?;
    Ok(Json(s.phones.shown().await?))
}

pub(super) async fn attempt(
    State(s): State<WebV1State>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Phones>> {
    let (parts, content) = request.into_parts();
    changing(&s, &parts.headers).await?;
    let wish: PhoneChange = body(&parts.headers, content).await?;
    known(wish.request_id)?;
    s.phones.attempt(id).await?;
    Ok(Json(s.phones.shown().await?))
}
