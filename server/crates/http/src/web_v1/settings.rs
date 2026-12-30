//! The settings of the apps: for the computer that asks, and for the administrator.
use super::{ApiResult, WebV1State, changing, profiles::body, signed_in};
use crate::api::authenticated;
use axum::{
    Json, Router,
    extract::{Query, Request, State, rejection::QueryRejection},
    http::HeaderMap,
    routing::get,
};
use muselens_core::{
    Error,
    computers::app_settings::AppSettingsStore,
    contracts::app_settings::{
        AppSettingHistory, AppSettings, AppSettingsChange, SettingsChange, SettingsOfComputers,
    },
    services::control::{Agents, AuthenticationMode},
};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct AppsOwnSettings {
    pub agents: Arc<dyn Agents>,
    pub settings: Arc<dyn AppSettingsStore>,
}
/// Open at home only like all of `/api/v1`. The computer is known by its key alone.
pub fn settings_router(state: AppsOwnSettings) -> Router {
    Router::new()
        .route("/api/v1/settings", get(own).put(change_own))
        .with_state(state)
}

async fn own(
    State(app): State<AppsOwnSettings>,
    headers: HeaderMap,
) -> ApiResult<Json<AppSettings>> {
    let mode = AuthenticationMode::ReadOnly;
    let computer = authenticated(app.agents.as_ref(), &headers, None, mode).await?;
    Ok(Json(app.settings.of(computer.id).await?))
}

async fn change_own(
    State(app): State<AppsOwnSettings>,
    request: Request,
) -> ApiResult<Json<AppSettings>> {
    let (parts, content) = request.into_parts();
    let mode = AuthenticationMode::RecordUse;
    let computer = authenticated(app.agents.as_ref(), &parts.headers, None, mode).await?;
    let change: AppSettingsChange = body(&parts.headers, content).await?;
    Ok(Json(app.settings.sent(computer.id, &change).await?))
}

pub(super) async fn show(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Json<SettingsOfComputers>> {
    signed_in(&s, &headers).await?;
    Ok(Json(s.settings.overview().await?))
}

pub(super) async fn change(
    State(s): State<WebV1State>,
    request: Request,
) -> ApiResult<Json<SettingsOfComputers>> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s, &parts.headers).await?;
    let change: SettingsChange = body(&parts.headers, content).await?;
    if change.request_id.is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    let place = change.computer.into();
    let now = s
        .settings
        .set(place, &change.settings, change.request_id, &admin.username)
        .await?;
    crate::speech::speak_as(&now);
    Ok(Json(now))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Which {
    name: String,
    computer: Option<Uuid>,
}

pub(super) async fn history(
    State(s): State<WebV1State>,
    headers: HeaderMap,
    which: Result<Query<Which>, QueryRejection>,
) -> ApiResult<Json<AppSettingHistory>> {
    signed_in(&s, &headers).await?;
    let Query(which) = which.map_err(|_| Error::invalid("The question is not known."))?;
    let changes = s
        .settings
        .history(which.computer.into(), &which.name)
        .await?;
    Ok(Json(AppSettingHistory { changes }))
}
