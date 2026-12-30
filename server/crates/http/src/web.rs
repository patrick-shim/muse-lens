//! The pages that the server itself writes: signing in, and the setup of the database. The
//! screens are under `/app`.
pub(crate) mod database;
mod database_service;
mod form;
mod login;
mod pages;
mod session;
use crate::{
    HttpError, HttpResult,
    base::routers::Routes,
    boundary,
    sign_in::{
        Addresses, Attempt, FORM_SECONDS, LoginAdmission, LoginLimiter, SignIn, cookie, forbidden,
        retry_after_seconds,
    },
};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use chrono::Utc;
use hmac::{Hmac, Mac};
use minijinja::Environment;
use muselens_core::{
    Error,
    base::security::{self, LOGIN_CSRF_COOKIE, SESSION_COOKIE},
};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration as StdDuration, Instant},
};

use form::*;
use login::*;
pub use pages::templates;
use pages::*;
use session::*;

#[derive(Clone)]
pub struct WebState {
    pub templates: Arc<Environment<'static>>,
    pub max_json_bytes: usize,
    pub sign_in: Arc<SignIn>,
    pub addresses: Addresses,
}

pub fn router(state: WebState) -> Router {
    routes().with_state(state)
}
pub(crate) fn routes() -> Routes<WebState> {
    FORMER
        .into_iter()
        .fold(Routes::new(), |routes, (path, now)| {
            routes.get(path, move || async move { Redirect::to(now) })
        })
        .get("/", || async { Redirect::to(FIRST) })
        .get("/login", login_page)
        .post("/login", login)
        .post("/logout", logout)
        .get("/static/style.css", style)
}
/// The screen that opens by itself.
const FIRST: &str = "/app";
/// Where the pages of earlier versions went. Somebody may have kept a link to one.
const FORMER: [(&str, &str); 7] = [
    ("/audit", "/app/server?view=changes"),
    ("/clients", "/app/computers"),
    ("/configuration", "/app/settings?view=range"),
    ("/jobs", "/app/collections"),
    ("/photos", "/app/gallery?view=all"),
    ("/profiles", "/app/profiles"),
    ("/storage", "/app/server?view=storage"),
];

fn invalid() -> HttpError {
    Error::invalid("Form validation failed.").into()
}

#[cfg(test)]
mod tests;
