//! What the service answers while something it needs is away.
use super::*;
use crate::{
    HttpError,
    base::pages::{self, Notice},
};

const AWAY: &str = "service_unavailable";
fn waiting_message(reason: &Error) -> String {
    format!(
        "{} The service connects by itself when this is resolved.",
        reason.message
    )
}
fn unavailable_api(
    reason: &Error,
    code: &'static str,
) -> impl Fn() -> std::future::Ready<Response> + Clone + Send + Sync + 'static {
    let message = waiting_message(reason);
    move || {
        std::future::ready(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(serde_json::json!({
                    "code":code,
                    "message":message
                })),
            )
                .into_response(),
        )
    }
}
pub(super) fn unavailable_administration_routes(reason: &Error) -> axum::Router {
    let message = waiting_message(reason);
    let administration = move || {
        let page = Notice {
            title: "Waiting for a required service",
            message: &message,
            more: "If the connection settings are wrong, correct them in Database setup, then restart the service.",
            button: "Open Database setup",
            leads: "/storage/database",
        }
        .page()
        .map_err(HttpError::from);
        std::future::ready((StatusCode::SERVICE_UNAVAILABLE, page))
    };
    let unavailable = unavailable_api(reason, AWAY);
    let mut router = axum::Router::new()
        .route("/healthz", get(unavailable.clone()))
        .route("/readyz", get(unavailable.clone()))
        .merge(pages::files().with_state(()));
    for path in web_v1::SCREENS.into_iter().chain(["/", "/login"]) {
        router = router.route(path, get(administration.clone()));
    }
    router.fallback(unavailable)
}
pub(super) fn waiting_administration(
    settings: &ProfileProcessSettings,
    database_setup: Option<axum::Router>,
    reason: &Error,
) -> Result<axum::Router> {
    by_address(
        settings,
        Screens {
            shared: vec![unavailable_administration_routes(reason)],
            home_only: Vec::new(),
            outside_only: database_setup.into_iter().collect(),
        },
    )
}
pub(super) fn waiting_api(settings: &ApiProcessSettings, reason: &Error) -> Result<axum::Router> {
    // The apps that are installed know one code for every outage. Only who asks how the server
    // does learns that it is the database.
    let health = match reason.code.as_str() {
        Error::DATABASE_AWAY => Error::DATABASE_AWAY,
        _ => AWAY,
    };
    Ok(boundary::protect(
        axum::Router::new()
            .route("/api/v1/health", get(unavailable_api(reason, health)))
            // The first question of an app, and none that was installed before knows it.
            .route("/api/v1/server-key", post(unavailable_api(reason, health)))
            .fallback(unavailable_api(reason, AWAY)),
        Ingress::new(
            &settings.base_url,
            None,
            settings.max_json_bytes,
            settings.max_upload_bytes,
            Duration::from_secs(u64::from(settings.request_timeout_seconds)),
            Duration::from_secs(u64::from(settings.upload_timeout_seconds)),
        )?,
    ))
}
