//! Server-rendered administration with database sessions and session-bound CSRF.
pub(crate) mod database;
mod database_service;
mod form;
mod jobs;
mod login;
mod operations;
mod pages;
mod photos;
mod profiles;
mod queue_cancel;
mod session;
use crate::{
    HttpError, HttpResult,
    base::routers::Routes,
    boundary,
    sign_in::{
        Addresses, Attempt, FORM_SECONDS, Holder, LoginAdmission, LoginLimiter, SignIn, cookie,
        forbidden, retry_after_seconds,
    },
};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use bytes::Bytes;
use chrono::{DateTime, Datelike, Utc};
use hmac::{Hmac, Mac};
use minijinja::Environment;
use muselens_core::{
    Error, ErrorKind,
    base::security::{self, LOGIN_CSRF_COOKIE, SESSION_COOKIE},
    contracts::decode_json_value,
    services::control::*,
    setup::configuration::{ValidatedConfiguration, default_configuration},
};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration as StdDuration, Instant},
};
use uuid::Uuid;

use form::*;
use jobs::*;
use login::*;
use operations::*;
pub use pages::templates;
use pages::*;
use profiles::*;
use queue_cancel::*;
use session::*;

#[derive(Clone)]
pub struct WebState {
    pub photos: Arc<dyn muselens_core::photos::photo_catalog::PhotoCatalog>,
    pub profiles: Arc<dyn Profiles>,
    pub configurations: Arc<dyn Configurations>,
    pub agents: Arc<dyn AgentAdministration>,
    pub archives: Arc<dyn Archives>,
    pub administration: Arc<dyn Administration>,
    pub jobs: Arc<dyn JobAdministration>,
    pub templates: Arc<Environment<'static>>,
    pub max_json_bytes: usize,
    pub sign_in: Arc<SignIn>,
    pub addresses: Addresses,
}

pub fn router(state: WebState) -> Router {
    routes().with_state(state)
}
/// The present server-rendered pages, each a named handler.
pub(crate) fn routes() -> Routes<WebState> {
    let routes = Routes::new()
        .get("/login", login_page)
        .post("/login", login)
        .post("/logout", logout)
        .get("/", dashboard)
        .get("/profiles", profiles)
        .post("/profiles", profile_create)
        .post("/profiles/delete/confirm", profile_delete_confirmation)
        .post("/profiles/delete", profile_delete)
        .post("/profiles/{profile_id}/settings", profile_settings)
        .post("/profiles/{profile_id}/archive", profile_archive)
        .get("/configuration", configuration)
        .post("/configuration", configuration_create)
        .post(
            "/configuration/{revision_id}/activate",
            configuration_activate,
        )
        .get("/clients", clients)
        .post("/clients/enrollment", enrollment)
        .post("/clients/{agent_id}/revoke", agent_revoke)
        .get("/storage", storage)
        .post("/storage", storage_register)
        .get("/jobs", jobs)
        .post("/jobs/queue-cancel/confirm", queue_cancel_confirmation)
        .post("/jobs/queue-cancel", queue_cancel)
        .post("/jobs/{job_id}/cancel", job_cancel)
        .get("/audit", audit)
        .get("/static/style.css", style)
        .get("/static/app.js", script);

    routes.get("/photos", photos::page)
}
fn invalid() -> HttpError {
    Error::invalid("Form validation failed.").into()
}

#[cfg(test)]
mod compact_http;
#[cfg(test)]
mod tests;
