//! Versioned client routes. Transport parsing, authentication and response mapping only.
mod apps;
mod connections;
mod exchange;
mod jobs;
mod logs;
mod server_key;
mod uploads;
use crate::{HttpError, HttpResult, base::updates::Updates};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, RawQuery, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use bytes::Bytes;
use futures_util::StreamExt;
use muselens_core::{
    Error,
    base::{contract::Contract, security},
    contracts::{Validate, agents::*, discovery::*, jobs::*, media::*, pace::*},
    photos::{
        media::{AssetDescriptor, ByteIdentity, ProcessingReport},
        processing::LeaseContext,
    },
    services::control::*,
};
use muselens_media::storage::{StagingStore, UploadPreparation};
use serde_json::{Value, json};
use std::{str::FromStr, sync::Arc};
use tokio::sync::mpsc;
use uuid::Uuid;

use apps::*;
pub use connections::{ConnectionsState, connections_router};
pub(crate) use exchange::authenticated;
use exchange::*;
use jobs::*;
pub use logs::{LogsState, logs_router};
pub use server_key::{ServerKeyState, server_key_router};
use uploads::*;

/// Each dependency exposes one capability; tests can substitute it without SQL or a filesystem.
#[derive(Clone)]
pub struct ApiState {
    pub agents: Arc<dyn Agents>,
    pub profiles: Arc<dyn Profiles>,
    pub jobs: Arc<dyn Jobs>,
    pub pace: Arc<dyn Pace>,
    pub discovery: Arc<dyn Discovery>,
    pub posts: Arc<dyn Posts>,
    pub uploads: Arc<dyn Uploads>,
    pub receipts: Arc<dyn AnalysisReceipts>,
    pub staging: Arc<StagingStore>,
    pub updates: Updates,
    pub protocol_version: i64,
    pub max_json_bytes: usize,
    pub max_upload_bytes: i64,
}
pub const ROUTES: &[(&str, &str)] = &[
    ("POST", "/api/v1/agents/enroll"),
    ("POST", "/api/v1/connections"),
    ("GET", "/api/v1/connections/{id}"),
    ("DELETE", "/api/v1/connections/{id}"),
    ("POST", "/api/v1/server-key"),
    ("GET", "/api/v1/agents/{agent_id}/status"),
    ("GET", "/api/v1/agents/{agent_id}/profiles"),
    ("POST", "/api/v1/agents/{agent_id}/heartbeat"),
    ("POST", "/api/v1/idempotency/reconcile"),
    ("POST", "/api/v1/logs"),
    ("GET", "/api/v1/photos/sample"),
    ("GET", "/api/v1/photos/{id}/file"),
    ("GET", "/api/v1/profiles"),
    ("POST", "/api/v1/profiles"),
    ("PUT", "/api/v1/profiles/{id}"),
    ("POST", "/api/v1/profiles/{id}/pause"),
    ("POST", "/api/v1/profiles/{id}/resume"),
    ("POST", "/api/v1/profiles/{id}/archive"),
    ("POST", "/api/v1/profiles/{id}/restore"),
    ("POST", "/api/v1/profiles/{id}/priority"),
    ("GET", "/api/v1/updates"),
    ("GET", "/api/v1/updates/{build}/{file}"),
    ("POST", "/api/v1/pace/ask"),
    ("POST", "/api/v1/pace/slow-down"),
    ("POST", "/api/v1/pace/go-on"),
    ("POST", "/api/v1/jobs/claim"),
    ("POST", "/api/v1/jobs/{job_id}/discoveries"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/inspect"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/resume"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/seal"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/defer"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/skip"),
    ("POST", "/api/v1/jobs/{job_id}/assets/preflight"),
    ("POST", "/api/v1/jobs/{job_id}/processing-upgrade"),
    ("POST", "/api/v1/jobs/{job_id}/assets/{asset_id}/analysis"),
    ("GET", "/api/v1/jobs/{job_id}/asset-receipts/{receipt_id}"),
    ("POST", "/api/v1/jobs/{job_id}/uploads/init"),
    ("PUT", "/api/v1/uploads/{upload_id}/content"),
    ("POST", "/api/v1/jobs/{job_id}/heartbeat"),
    ("POST", "/api/v1/jobs/{job_id}/worklist"),
    ("GET", "/api/v1/jobs/{job_id}/status"),
    ("POST", "/api/v1/jobs/{job_id}/complete"),
    ("POST", "/api/v1/jobs/{job_id}/fail"),
    ("POST", "/api/v1/jobs/{job_id}/release"),
    ("POST", "/api/v1/jobs/{job_id}/events"),
];
pub fn router(state: ApiState) -> Router {
    Router::new()
        .route(
            "/api/v1/jobs/{job_id}/processing-upgrade",
            post(processing_upgrade),
        )
        .route("/api/v1/agents/enroll", post(enroll))
        .route("/api/v1/agents/{agent_id}/status", get(agent_status))
        .route("/api/v1/agents/{agent_id}/profiles", get(agent_profiles))
        .route("/api/v1/agents/{agent_id}/heartbeat", post(agent_heartbeat))
        .route("/api/v1/idempotency/reconcile", post(reconcile))
        .route("/api/v1/updates", get(app_updates))
        .route("/api/v1/updates/{build}/{file}", get(app_package))
        .route("/api/v1/pace/ask", post(pace_ask))
        .route("/api/v1/pace/slow-down", post(pace_slow_down))
        .route("/api/v1/pace/go-on", post(pace_go_on))
        .route("/api/v1/jobs/claim", post(claim))
        .route("/api/v1/jobs/{job_id}/discoveries", post(discover))
        .route(
            "/api/v1/jobs/{job_id}/posts/{shortcode}/inspect",
            post(inspect),
        )
        .route(
            "/api/v1/jobs/{job_id}/posts/{shortcode}/resume",
            post(resume),
        )
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/seal", post(seal))
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/defer", post(defer))
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/skip", post(skip))
        .route("/api/v1/jobs/{job_id}/assets/preflight", post(preflight))
        .route(
            "/api/v1/jobs/{job_id}/assets/{asset_id}/analysis",
            post(analysis),
        )
        .route(
            "/api/v1/jobs/{job_id}/asset-receipts/{receipt_id}",
            get(receipt_status),
        )
        .route("/api/v1/jobs/{job_id}/uploads/init", post(upload_init))
        .route("/api/v1/uploads/{upload_id}/content", put(upload_content))
        .route("/api/v1/jobs/{job_id}/heartbeat", post(heartbeat))
        .route("/api/v1/jobs/{job_id}/worklist", post(worklist))
        .route("/api/v1/jobs/{job_id}/status", get(job_status))
        .route("/api/v1/jobs/{job_id}/complete", post(complete))
        .route("/api/v1/jobs/{job_id}/fail", post(fail))
        .route("/api/v1/jobs/{job_id}/release", post(release))
        .route("/api/v1/jobs/{job_id}/events", post(events))
        .with_state(state)
}
#[cfg(test)]
mod pagination_tests;
#[cfg(test)]
mod tests;
