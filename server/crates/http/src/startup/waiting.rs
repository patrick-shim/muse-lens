//! What the service answers while something it needs is away.
use super::*;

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
fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub(super) fn unavailable_administration_routes(reason: &Error) -> axum::Router {
    let message = waiting_message(reason);
    let setup = "<p>If the connection settings are wrong, correct them in Database setup, then restart the service.</p><a class=\"button\" href=\"/storage/database\">Open Database setup</a>";
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Waiting for a required service</title><link rel=\"stylesheet\" href=\"/static/style.css\"><main class=\"auth\"><h1>Waiting for a required service</h1><p role=\"alert\">{}</p>{setup}</main></html>",
        escape_html(&message)
    );
    let administration = move || {
        let page = page.clone();
        async move { (StatusCode::SERVICE_UNAVAILABLE, axum::response::Html(page)) }
    };
    let unavailable = unavailable_api(reason, AWAY);
    let mut router = axum::Router::new()
        .route("/healthz", get(unavailable.clone()))
        .route("/readyz", get(unavailable.clone()))
        .route(
            "/static/style.css",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../../static/style.css"),
                )
            }),
        )
        .route(
            "/static/app.js",
            get(|| async {
                (
                    [(
                        axum::http::header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    )],
                    include_str!("../../static/app.js"),
                )
            }),
        );
    for path in [
        "/",
        "/app",
        "/app/cleanup",
        "/app/computers",
        "/app/gallery",
        "/app/profiles",
        "/app/progress",
        "/app/settings",
        "/login",
        "/profiles",
        "/photos",
        "/configuration",
        "/clients",
        "/storage",
        "/jobs",
        "/audit",
    ] {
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
