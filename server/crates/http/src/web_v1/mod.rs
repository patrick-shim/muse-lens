//! The profile and progress screens under `/app`, and their JSON under `/web/v1`. Every
//! `/web/v1` route needs an administrator session, and a change also its CSRF token and a
//! request ID.
mod library;
mod pages;
mod profiles;
mod progress;
mod update;

pub use library::{AppLibrary, Originals, library_router};
pub use profiles::{AppProfiles, app_router};

use crate::{
    HttpError,
    routers::Routes,
    updates::Updates,
    web::{cookie, current_admin_session, repository_session_token, same_origin},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use muselens_core::{
    Error, ErrorKind,
    contracts::web::{ErrorBody, Session},
    control::AdminSessions,
    security::{self, SESSION_COOKIE},
    web_views::{ProfileDirectory, ProgressReader},
};
use std::sync::Arc;
use tokio::sync::{Semaphore, watch};

/// Event streams open at once: a phone, a few browser tabs and reconnections.
const STREAMS: usize = 16;

#[derive(Clone)]
pub struct WebV1State {
    pub sessions: Arc<dyn AdminSessions>,
    pub username: String,
    pub password: Arc<String>,
    pub session_secret: Arc<Vec<u8>>,
    pub private_origin: String,
    pub public_origin: Option<String>,
    pub profiles: Arc<dyn ProfileDirectory>,
    pub progress: Arc<dyn ProgressReader>,
    pub updates: Updates,
    /// Becomes true when the service stops, which ends the event streams.
    pub stop: watch::Receiver<bool>,
    streams: Arc<Semaphore>,
    /// The last reading of the fingerprints, shared by the open streams.
    reading: progress::Reading,
}

impl WebV1State {
    pub(crate) fn new(
        web: &crate::web::WebState,
        profiles: Arc<dyn ProfileDirectory>,
        progress: Arc<dyn ProgressReader>,
        updates: Updates,
        stop: watch::Receiver<bool>,
    ) -> Self {
        Self {
            sessions: Arc::clone(&web.sessions),
            username: web.username.clone(),
            password: Arc::clone(&web.password),
            session_secret: Arc::clone(&web.session_secret),
            private_origin: web.private_origin.clone(),
            public_origin: web.public_origin.clone(),
            profiles,
            progress,
            updates,
            stop,
            streams: Arc::new(Semaphore::new(STREAMS)),
            reading: Default::default(),
        }
    }
}

/// A refusal or failure as `ErrorBody`.
pub(crate) struct ApiError(HttpError);
pub(crate) type ApiResult<T> = std::result::Result<T, ApiError>;

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        Self(error.into())
    }
}
impl From<HttpError> for ApiError {
    fn from(error: HttpError) -> Self {
        Self(error)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let HttpError { status, error } = self.0;
        // A page asks for data, so a missing session is never a redirect.
        let (status, code) = match status {
            StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED => {
                (StatusCode::UNAUTHORIZED, "unauthorized".to_owned())
            }
            status => (status, error.code),
        };
        (
            status,
            Json(ErrorBody {
                code,
                message: error.message,
                retryable: error.kind == ErrorKind::Unavailable
                    || crate::boundary::worth_another_try(status),
            }),
        )
            .into_response()
    }
}

pub(crate) struct SignedIn {
    pub(crate) username: String,
    /// The identity of the session as the database knows it.
    pub(crate) session_token: String,
    csrf: String,
}

pub(crate) async fn signed_in(s: &WebV1State, h: &HeaderMap) -> ApiResult<SignedIn> {
    let token = cookie(h, SESSION_COOKIE).ok_or_else(HttpError::redirect_login)?;
    let session_token =
        repository_session_token(&s.session_secret, &s.username, &s.password, &token)?;
    let session = current_admin_session(s.sessions.as_ref(), &s.username, &session_token)
        .await?
        .ok_or_else(HttpError::redirect_login)?;
    Ok(SignedIn {
        username: session.username,
        session_token,
        csrf: security::csrf_for_session(&s.session_secret, &token),
    })
}

/// A session, the page's own origin and the session's CSRF token.
pub(crate) async fn changing(s: &WebV1State, h: &HeaderMap) -> ApiResult<SignedIn> {
    let admin = signed_in(s, h).await?;
    same_origin(&s.private_origin, s.public_origin.as_deref(), h)?;
    let sent = h
        .get("x-csrf-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !security::constant_time_text(sent, &admin.csrf) {
        return Err(HttpError::protocol(
            StatusCode::FORBIDDEN,
            "invalid_csrf",
            "The form expired or its origin is invalid. Reload the page.",
        )
        .into());
    }
    Ok(admin)
}

async fn session(State(s): State<WebV1State>, headers: HeaderMap) -> ApiResult<Json<Session>> {
    let admin = signed_in(&s, &headers).await?;
    Ok(Json(Session {
        username: admin.username,
        csrf_token: admin.csrf,
    }))
}

/// The routes that open at home and outside.
pub(crate) fn routes() -> Routes<WebV1State> {
    type Page = WebV1State;
    Routes::new()
        .get("/app", pages::page)
        .get("/app/profiles", pages::page)
        .get("/app/progress", pages::page)
        .get("/app/assets/{name}", pages::asset)
        .get("/web/v1/session", session)
        .get("/web/v1/profiles", profiles::list::<Page>)
        .post("/web/v1/profiles", profiles::create::<Page>)
        .put("/web/v1/profiles/{id}", profiles::update::<Page>)
        .post("/web/v1/profiles/{id}/pause", profiles::pause::<Page>)
        .post("/web/v1/profiles/{id}/resume", profiles::resume::<Page>)
        .post("/web/v1/profiles/{id}/archive", profiles::archive::<Page>)
        .post("/web/v1/profiles/{id}/restore", profiles::restore::<Page>)
        .post(
            "/web/v1/profiles/{id}/priority",
            profiles::prioritize::<Page>,
        )
        .get("/web/v1/profiles/{id}/skipped", profiles::skipped::<Page>)
        .post(
            "/web/v1/profiles/{id}/skipped/retry",
            profiles::retry::<Page>,
        )
        .get("/web/v1/progress", progress::progress)
        .get("/web/v1/events", progress::events)
        .get("/web/v1/update", update::show)
        .post("/web/v1/update/agree", update::agree)
}

#[cfg(test)]
mod tests;
