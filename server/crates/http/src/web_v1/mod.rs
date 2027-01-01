//! The profile and progress screens under `/app`, and their JSON under `/web/v1`. Every
//! `/web/v1` route needs an administrator session, and a change also its CSRF token and a
//! request ID.
mod archive_check;
mod chosen;
mod cleanup;
mod computers;
mod faces;
mod gallery;
mod jobs;
mod library;
mod operator;
mod own_computer;
mod pages;
mod password;
mod phones;
mod profiles;
mod progress;
mod records_check;
mod rota;
mod settings;
mod speed;
mod update;

pub use archive_check::ArchiveCheckState;
pub(crate) use archive_check::routes as archive_check_routes;
pub use chosen::{AppChosen, chosen_router};
pub use cleanup::CleanupState;
pub(crate) use cleanup::routes as cleanup_routes;
pub use computers::ComputersState;
pub(crate) use computers::routes as computer_routes;
pub use faces::FacesDrawn;
pub use gallery::{GalleryState, Pictures};
pub(crate) use gallery::{Ready, routes as gallery_routes};
pub use library::{AppLibrary, Originals, library_router};
pub use operator::OperatorState;
pub(crate) use operator::routes as operator_routes;
pub use own_computer::{OwnComputer, own_computer_router};
pub use profiles::{AppProfiles, app_router};
pub use records_check::RecordsCheckState;
pub(crate) use records_check::routes as records_check_routes;
pub(crate) use rota::routes as rota_routes;
pub use rota::{AppRota, RotaDesk, rota_router};
pub use settings::{AppsOwnSettings, settings_router};
pub use speed::SpeedDesk;
pub(crate) use speed::routes as speed_routes;

use crate::{
    HttpError,
    base::{pages::SCREENS, routers::Routes, updates::Updates},
    phones::Phones,
    sign_in::{Addresses, Holder, SignIn},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use muselens_core::{
    Error, ErrorKind,
    computers::app_settings::AppSettingsStore,
    contracts::web::{ErrorBody, Session},
    services::web_views::{MaintenanceDesk, ProfileDirectory, ProgressReader},
};
use std::sync::Arc;
use tokio::sync::{Semaphore, watch};

/// Event streams open at once: a phone, a few browser tabs and reconnections.
const STREAMS: usize = 16;

#[derive(Clone)]
pub struct WebV1State {
    pub sign_in: Arc<SignIn>,
    pub addresses: Addresses,
    pub profiles: Arc<dyn ProfileDirectory>,
    pub progress: Arc<dyn ProgressReader>,
    pub settings: Arc<dyn AppSettingsStore>,
    pub updates: Updates,
    pub maintenance: Arc<dyn MaintenanceDesk>,
    pub phones: Arc<Phones>,
    /// Becomes true when the service stops, which ends the event streams.
    pub stop: watch::Receiver<bool>,
    streams: Arc<Semaphore>,
    /// The last reading of the fingerprints, shared by the open streams.
    reading: progress::Reading,
}

/// Where the screens get what they show.
pub(crate) struct Sources {
    pub profiles: Arc<dyn ProfileDirectory>,
    pub progress: Arc<dyn ProgressReader>,
    pub settings: Arc<dyn AppSettingsStore>,
    pub updates: Updates,
    pub maintenance: Arc<dyn MaintenanceDesk>,
    pub phones: Arc<Phones>,
}

impl WebV1State {
    pub(crate) fn new(
        web: &crate::web::WebState,
        from: Sources,
        stop: watch::Receiver<bool>,
    ) -> Self {
        Self {
            sign_in: Arc::clone(&web.sign_in),
            addresses: web.addresses.clone(),
            profiles: from.profiles,
            progress: from.progress,
            settings: from.settings,
            updates: from.updates,
            maintenance: from.maintenance,
            phones: from.phones,
            stop,
            streams: Arc::new(Semaphore::new(STREAMS)),
            reading: Default::default(),
        }
    }
}

/// A refusal or failure as `ErrorBody`.
pub(crate) struct ApiError(HttpError);
pub(crate) type ApiResult<T> = std::result::Result<T, ApiError>;

impl ApiError {
    /// Says of an outage that it is the one of the database.
    fn of_the_database(mut self) -> Self {
        if self.0.status == StatusCode::SERVICE_UNAVAILABLE {
            self.0.error.code = Error::DATABASE_AWAY.into();
        }
        self
    }
}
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
            status => (status, error.code.clone()),
        };
        let response = (
            status,
            Json(ErrorBody {
                code,
                message: error.message.clone(),
                retryable: error.kind == ErrorKind::Unavailable
                    || crate::boundary::worth_another_try(status),
            }),
        )
            .into_response();
        crate::Refused::noted(response, &error)
    }
}

pub(crate) async fn signed_in(s: &WebV1State, h: &HeaderMap) -> ApiResult<Holder> {
    Ok(s.sign_in.holder(h).await?)
}

/// A session, the page's own origin and the session's CSRF token.
pub(crate) async fn changing(s: &WebV1State, h: &HeaderMap) -> ApiResult<Holder> {
    let admin = signed_in(s, h).await?;
    s.addresses.same_origin(h)?;
    let sent = h.get("x-csrf-token").and_then(|value| value.to_str().ok());
    admin.proves(sent.unwrap_or_default())?;
    Ok(admin)
}

async fn session(State(s): State<WebV1State>, headers: HeaderMap) -> ApiResult<Json<Session>> {
    let admin = signed_in(&s, &headers).await?;
    Ok(Json(Session {
        gallery: s.addresses.opens_all(&headers),
        username: admin.username,
        csrf_token: admin.csrf,
    }))
}

/// The routes that open at home and outside.
pub(crate) fn routes() -> Routes<WebV1State> {
    type Page = WebV1State;
    SCREENS
        .into_iter()
        .fold(Routes::new(), |routes, screen| {
            routes.get(screen, pages::page)
        })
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
        .get("/web/v1/maintenance", update::maintenance)
        .post("/web/v1/maintenance", update::change_maintenance)
        .get("/app/phone.js", pages::phone_program)
        .get("/app/phone.webmanifest", pages::phone_manifest)
        .get("/web/v1/phones", phones::list)
        .post("/web/v1/phones", phones::add)
        .post("/web/v1/phones/{id}/remove", phones::remove)
        .post("/web/v1/phones/{id}/try", phones::attempt)
}

/// The routes that open at home only.
pub(crate) fn home_routes() -> Routes<WebV1State> {
    Routes::new()
        .get("/web/v1/app-settings", settings::show)
        .post("/web/v1/app-settings", settings::change)
        .get("/web/v1/app-settings/history", settings::history)
        .post("/web/v1/password", password::change)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::NoBoard;
