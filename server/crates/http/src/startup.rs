//! Runtime composition. Concrete adapters are chosen here, outside request handlers.
use crate::web_v1;
use crate::{
    api::{self, ApiState},
    boundary::{self, Ingress},
    health::WithHealth,
    routers::{self, Screens},
    web::{self, WebState},
};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use muselens_core::{
    Error, Result,
    control::Readiness,
    retry::Backoff,
    settings::{ApiProcessSettings, ProfileProcessSettings, logs_folder},
};
use muselens_postgres::{
    self as pg,
    connection::{
        DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig, connect_pool, read_protected_text,
    },
};
use std::{collections::BTreeMap, ffi::OsString, future::Future, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
};
use tower::ServiceExt;

struct ApiReadiness {
    database: pg::readiness::ReadinessRepository,
    staging: Arc<muselens_media::storage::StagingStore>,
}

#[async_trait::async_trait]
impl Readiness for ApiReadiness {
    async fn ready(&self) -> Result<()> {
        self.database.ready().await?;
        let staging = Arc::clone(&self.staging);
        tokio::task::spawn_blocking(move || staging.verify_readiness())
            .await
            .map_err(|_| Error::unavailable("Staging readiness worker stopped unexpectedly."))?
    }
}

/// Keep a log file too, except for a health check, which another process does.
fn start_logs(
    service: &str,
    level: &str,
    values: &BTreeMap<String, String>,
    check: bool,
) -> Result<()> {
    let folder = logs_folder(values)?.filter(|_| !check);
    muselens_logs::start(service, level, folder.as_deref())
        .map_err(|_| Error::internal("Service tracing could not be initialized."))
}
fn muselens_environment(
    values: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (key, value) in values {
        let key = match key.into_string() {
            Ok(key) => key,
            Err(key) if key.to_string_lossy().starts_with("MUSELENS_") => {
                return Err(Error::invalid(
                    "A service configuration name is not valid UTF-8.",
                ));
            }
            Err(_) => continue,
        };
        if key.starts_with("MUSELENS_") {
            let value = value
                .into_string()
                .map_err(|_| Error::invalid("A service configuration value is not valid UTF-8."))?;
            result.insert(key, value);
        }
    }
    Ok(result)
}
fn command_arguments(values: impl IntoIterator<Item = OsString>) -> Result<Vec<String>> {
    values
        .into_iter()
        .map(|value| {
            value
                .into_string()
                .map_err(|_| Error::invalid("A service command argument is not valid UTF-8."))
        })
        .collect()
}
/// Compose the client API using validated role settings and concrete adapters.
pub async fn api_application(settings: &ApiProcessSettings) -> Result<axum::Router> {
    pg::schema::verify_database_selection(&settings.database.database)?;
    let config = ProtectedDatabaseConfig::from_secret_file(
        &settings.database.dsn_file,
        DatabasePolicy::from(&settings.database),
        DatabaseRole::Runtime,
    )?;
    let pool = connect_pool(&config, 12).await?;
    let capacity = pg::schema::verify_browser_capacity(&pool).await?;
    let key = read_protected_text(&settings.token_derivation_secret_file, 32, 4096)?.into_bytes();
    let pace_key = key.clone();
    let staging = Arc::new(muselens_media::storage::StagingStore::new(
        settings.staging_root.clone(),
        settings.max_upload_bytes,
    ));
    staging.verify_readiness()?;
    let jobs =
        pg::jobs::JobRepository::new(pool.clone(), i64::from(settings.lease_seconds), key.clone())?
            .with_capacity(capacity);
    let jobs = jobs.with_archive_check();
    let state = ApiState {
        agents: Arc::new(pg::agents::AgentRepository::new(
            pool.clone(),
            i64::from(settings.protocol_version),
            key,
        )?),
        profiles: Arc::new(pg::profiles::ProfileRepository::new(pool.clone())),
        jobs: Arc::new(jobs),
        pace: Arc::new(pg::pace::PaceRepository::new(pool.clone(), pace_key)?),
        discovery: Arc::new(pg::discovery::DiscoveryRepository::new(pool.clone())),
        posts: Arc::new(pg::posts::PostRepository::new(pool.clone())),
        uploads: Arc::new(pg::uploads::UploadRepository::new(pool.clone())),
        receipts: Arc::new(pg::analysis_receipts::AnalysisReceiptRepository::new(
            pool.clone(),
            settings.max_upload_bytes as i64,
        )),
        staging: Arc::clone(&staging),
        updates: crate::updates::Updates::new(settings.updates.as_deref()),
        protocol_version: i64::from(settings.protocol_version),
        max_json_bytes: settings.max_json_bytes,
        max_upload_bytes: settings.max_upload_bytes as i64,
    };
    let profiles = web_v1::app_router(web_v1::AppProfiles {
        agents: Arc::clone(&state.agents),
        profiles: Arc::new(pg::profiles::ProfileRepository::new(pool.clone())),
    })
    .merge(web_v1::library_router(web_v1::AppLibrary {
        agents: Arc::clone(&state.agents),
        library: Arc::new(pg::web_library::LibraryRepository::new(pool.clone())),
        captions: Arc::new(pg::caption_claims::CaptionRepository::new(pool.clone())),
        updates: state.updates.clone(),
        originals: settings.archive.clone().map(|archive| {
            web_v1::Originals::new(muselens_media::storage::FilesystemArchive {
                staging_root: settings.staging_root.clone(),
                archive_root: archive.root,
                archive_uuid: archive.uuid,
                require_mount: true,
            })
        }),
    }));
    let router = api::router(state)
        .merge(profiles)
        .merge(boundary::health_routes(Arc::new(ApiReadiness {
            database: pg::readiness::ReadinessRepository::new(pool),
            staging,
        })));
    Ok(boundary::protect(
        router,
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
/// Compose the administration UI using validated role settings and concrete adapters.
pub async fn web_application(settings: &ProfileProcessSettings) -> Result<axum::Router> {
    // Nothing ends event streams here: the service's own composition passes its signal.
    let (stop, stopped) = watch::channel(false);
    let router = administration(settings, database_setup(settings)?, stopped).await?;
    Ok(router.layer(axum::Extension(Arc::new(stop))))
}
/// Database setup is composed once for the life of the process, so that its limit on
/// sign-in attempts survives a changed waiting page.
fn database_setup(settings: &ProfileProcessSettings) -> Result<Option<axum::Router>> {
    Ok(Some(web::database::router(settings)?))
}
/// The home and outside routers, each answering its own host only.
fn by_address(settings: &ProfileProcessSettings, screens: Screens) -> Result<axum::Router> {
    let timeout = Duration::from_secs(u64::from(settings.request_timeout_seconds));
    let ingress =
        |origin: &str| Ingress::new(origin, None, settings.max_json_bytes, 0, timeout, timeout);
    let outside = url::Url::parse(&settings.admin_public_url)
        .map_err(|_| Error::invalid("The ingress origin is invalid."))?;
    let outside = boundary::authority(&outside)?;
    let (home_router, outside_router) = screens.routers();
    Ok(routers::by_address(
        outside,
        boundary::protect(home_router, ingress(&settings.base_url)?),
        boundary::protect(outside_router, ingress(&settings.admin_public_url)?),
    ))
}
async fn administration(
    settings: &ProfileProcessSettings,
    database_setup: Option<axum::Router>,
    stop: watch::Receiver<bool>,
) -> Result<axum::Router> {
    pg::schema::verify_database_selection(&settings.database.database)?;
    let config = ProtectedDatabaseConfig::from_secret_file(
        &settings.database.dsn_file,
        DatabasePolicy::from(&settings.database),
        DatabaseRole::Runtime,
    )?;
    let pool = connect_pool(&config, 8).await?;
    pg::schema::verify(&pool).await?;
    let state = WebState {
        photos: Arc::new(pg::administration::AdministrationReadRepository::new(
            pool.clone(),
        )),
        sessions: Arc::new(pg::admin_sessions::AdminSessionRepository::new(
            pool.clone(),
        )),
        profiles: Arc::new(pg::profiles::ProfileRepository::new(pool.clone())),
        configurations: Arc::new(pg::configurations::ConfigurationRepository::new(
            pool.clone(),
        )),
        agents: Arc::new(pg::agents::AgentAdministrationRepository::new(pool.clone())),
        archives: Arc::new(pg::archives::ArchiveRegistryRepository::new(pool.clone())),
        administration: Arc::new(pg::administration::AdministrationReadRepository::new(
            pool.clone(),
        )),
        jobs: Arc::new(pg::jobs::JobAdministrationRepository::new(pool.clone())),
        templates: Arc::new(web::templates()?),
        username: settings.admin_username.clone(),
        password: Arc::new(read_protected_text(
            &settings.admin_password_file,
            12,
            4096,
        )?),
        session_secret: Arc::new(
            read_protected_text(&settings.session_secret_file, 32, 4096)?.into_bytes(),
        ),
        session_hours: i64::from(settings.session_hours),
        remember_days: i64::from(settings.remember_session_days),
        max_json_bytes: settings.max_json_bytes,
        private_origin: settings.base_url.clone(),
        public_origin: Some(settings.admin_public_url.clone()),
        login_limiter: Arc::new(web::LoginLimiter::new(
            settings.login_attempt_limit,
            Duration::from_secs(u64::from(settings.login_window_seconds)),
            Duration::from_secs(u64::from(settings.login_block_seconds)),
        )?),
    };
    let pages = web_v1::routes().with_state(web_v1::WebV1State::new(
        &state,
        Arc::new(pg::profiles::ProfileRepository::new(pool.clone())),
        Arc::new(WithHealth::start(
            Arc::new(pg::web_progress::ProgressRepository::new(pool.clone())),
            DatabasePolicy::from(&settings.database),
        )),
        crate::updates::Updates::new(settings.updates.as_deref()),
        stop,
    ));
    by_address(
        settings,
        Screens {
            shared: vec![
                web::router(state),
                pages,
                boundary::health_routes(Arc::new(pg::readiness::ReadinessRepository::new(pool))),
            ],
            home_only: Vec::new(),
            outside_only: database_setup.into_iter().collect(),
        },
    )
}
/// First delay before composing again, and the longest one.
const RECOVERY_FIRST_DELAY: Duration = Duration::from_secs(2);
const RECOVERY_MAX_DELAY: Duration = Duration::from_secs(10);
/// One attempt may not hold the next one back for longer than this.
const RECOVERY_ATTEMPT: Duration = Duration::from_secs(30);

async fn attempt<F>(composition: F) -> Result<axum::Router>
where
    F: Future<Output = Result<axum::Router>>,
{
    tokio::time::timeout(RECOVERY_ATTEMPT, composition)
        .await
        .map_err(|_| Error::unavailable("A required service did not answer in time."))?
}

async fn forward(
    State(current): State<watch::Receiver<axum::Router>>,
    request: Request,
) -> Response {
    let router = current.borrow().clone();
    match router.oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

/// The router to serve and, while dependencies are missing, the task that replaces it.
struct Service {
    router: axum::Router,
    recovery: Option<tokio::task::JoinHandle<()>>,
}

/// Serve the composed application. While composition fails, serve `waiting`, which
/// admits no business request and says why, and compose again until it succeeds. A
/// composed application stays: its connection pool reconnects by itself.
async fn recovering<C, F, W>(
    role: &'static str,
    mut compose: C,
    waiting: W,
    mut backoff: Backoff,
) -> Result<Service>
where
    C: FnMut() -> F + Send + 'static,
    F: Future<Output = Result<axum::Router>> + Send,
    W: Fn(&Error) -> Result<axum::Router> + Send + 'static,
{
    let mut reason = match attempt(compose()).await {
        Ok(router) => {
            return Ok(Service {
                router,
                recovery: None,
            });
        }
        Err(error) => error,
    };
    tracing::warn!(code = "composition_waiting", role, reason = %reason.message);
    let (current, receiver) = watch::channel(waiting(&reason)?);
    let recovery = tokio::spawn(async move {
        loop {
            tokio::time::sleep(backoff.next_delay()).await;
            match attempt(compose()).await {
                Ok(router) => {
                    tracing::info!(code = "composition_recovered", role);
                    drop(current.send_replace(router));
                    break;
                }
                Err(error) if error.message != reason.message => {
                    reason = error;
                    tracing::warn!(code = "composition_waiting", role, reason = %reason.message);
                    if let Ok(router) = waiting(&reason) {
                        drop(current.send_replace(router));
                    }
                }
                Err(_) => {}
            }
        }
        // Keep the channel open: requests read the last router through it.
        current.closed().await;
    });
    Ok(Service {
        router: axum::Router::new().fallback(forward).with_state(receiver),
        recovery: Some(recovery),
    })
}

fn waiting_message(reason: &Error) -> String {
    format!(
        "{} The service connects by itself when this is resolved.",
        reason.message
    )
}
fn unavailable_api(
    message: String,
) -> impl Fn() -> std::future::Ready<Response> + Clone + Send + Sync + 'static {
    move || {
        std::future::ready(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(serde_json::json!({
                    "code":"service_unavailable",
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
fn unavailable_administration_routes(reason: &Error) -> axum::Router {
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
    let unavailable = unavailable_api(message);
    let mut router = axum::Router::new()
        .route("/healthz", get(unavailable.clone()))
        .route("/readyz", get(unavailable.clone()))
        .route(
            "/static/style.css",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../static/style.css"),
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
                    include_str!("../static/app.js"),
                )
            }),
        );
    for path in [
        "/",
        "/app",
        "/app/profiles",
        "/app/progress",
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
fn waiting_administration(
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
fn waiting_api(settings: &ApiProcessSettings, reason: &Error) -> Result<axum::Router> {
    Ok(boundary::protect(
        axum::Router::new().fallback(unavailable_api(waiting_message(reason))),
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
async fn healthcheck(address: &str, port: u16, origin: &str) -> Result<()> {
    let host =
        url::Url::parse(origin).map_err(|_| Error::invalid("The health origin is invalid."))?;
    let authority = boundary::authority(&host)?;
    let address = if address == "0.0.0.0" {
        "127.0.0.1"
    } else if address == "::" {
        "::1"
    } else {
        address
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = tokio::net::TcpStream::connect((address, port))
            .await
            .map_err(|_| Error::unavailable("The local service is unavailable."))?;
        stream
            .write_all(
                format!("GET /readyz HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .map_err(|_| Error::unavailable("The health request could not be sent."))?;
        let mut status = Vec::with_capacity(128);
        loop {
            if status.len() == 128 {
                return Err(Error::unavailable(
                    "The health response status exceeds its bound.",
                ));
            }
            let byte = stream
                .read_u8()
                .await
                .map_err(|_| Error::unavailable("The health response could not be read."))?;
            status.push(byte);
            if status.ends_with(b"\r\n") {
                break;
            }
        }
        if !status.starts_with(b"HTTP/1.1 200 ") {
            return Err(Error::unavailable("The service is not ready."));
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::unavailable("The health request timed out."))?
}
async fn wait_for_ctrl_c() {
    if tokio::signal::ctrl_c().await.is_err() {
        tracing::error!(code = "shutdown_ctrl_c_unavailable");
        std::future::pending::<()>().await;
    }
}
async fn shutdown() {
    #[cfg(unix)]
    {
        let terminate = async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut signal) => {
                    if signal.recv().await.is_none() {
                        tracing::error!(code = "shutdown_signal_stream_closed");
                        std::future::pending::<()>().await;
                    }
                }
                Err(_) => {
                    tracing::error!(code = "shutdown_signal_unavailable");
                    std::future::pending::<()>().await;
                }
            }
        };
        tokio::select! {_=wait_for_ctrl_c()=>{},_=terminate=>{}}
    }
    #[cfg(not(unix))]
    {
        wait_for_ctrl_c().await;
    }
}
pub async fn run(is_api: bool) -> Result<()> {
    let values = muselens_environment(std::env::vars_os())?;
    let args = command_arguments(std::env::args_os().skip(1))?;
    let check = match args.as_slice() {
        [] => false,
        [arg] if arg == "--healthcheck" => true,
        _ => return Err(Error::invalid("The service command is invalid.")),
    };
    let (stop, stopped) = watch::channel(false);
    let (address, port, service) = if is_api {
        let s = ApiProcessSettings::from_map(&values)?;
        start_logs("apis", &s.log_level, &values, check)?;
        if check {
            return healthcheck(&s.bind_address, s.port, &s.base_url).await;
        }
        let (address, port) = (s.bind_address.clone(), s.port);
        let settings = Arc::new(s);
        let waiting = Arc::clone(&settings);
        let service = recovering(
            "apis",
            move || {
                let settings = Arc::clone(&settings);
                async move { api_application(&settings).await }
            },
            move |reason| waiting_api(&waiting, reason),
            Backoff::new(RECOVERY_FIRST_DELAY, RECOVERY_MAX_DELAY),
        )
        .await?;
        (address, port, service)
    } else {
        let s = ProfileProcessSettings::from_map(&values)?;
        start_logs("profile-manager", &s.log_level, &values, check)?;
        if check {
            return healthcheck(&s.bind_address, s.port, &s.base_url).await;
        }
        let (address, port) = (s.bind_address.clone(), s.port);
        let settings = Arc::new(s);
        let waiting = Arc::clone(&settings);
        let setup = database_setup(&settings)?;
        let waiting_setup = setup.clone();
        let service = recovering(
            "profile-manager",
            move || {
                let settings = Arc::clone(&settings);
                let setup = setup.clone();
                let stopped = stopped.clone();
                async move { administration(&settings, setup, stopped).await }
            },
            move |reason| waiting_administration(&waiting, waiting_setup.clone(), reason),
            Backoff::new(RECOVERY_FIRST_DELAY, RECOVERY_MAX_DELAY),
        )
        .await?;
        (address, port, service)
    };
    let listener = tokio::net::TcpListener::bind((address.as_str(), port))
        .await
        .map_err(|_| Error::unavailable("The service listener could not be opened."))?;
    tracing::info!(
        code = "service_ready",
        role = if is_api { "apis" } else { "profile-manager" }
    );
    let served = axum::serve(listener, service.router)
        .with_graceful_shutdown(async move {
            shutdown().await;
            // Open event streams would otherwise keep the service from stopping.
            stop.send_replace(true);
        })
        .await;
    if let Some(recovery) = service.recovery {
        recovery.abort();
    }
    served.map_err(|_| Error::unavailable("The HTTP service stopped unexpectedly."))
}
fn startup_failure_record(error: &Error) -> String {
    let code = if !error.code.is_empty()
        && error.code.len() <= 64
        && error
            .code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        error.code.as_str()
    } else {
        "internal_error"
    };
    // `code` is restricted to a JSON-safe stable identifier above. Keep this fallback
    // independent of the tracing subscriber because configuration may fail before it starts.
    format!(r#"{{"event":"service_failed","stage":"service_start_or_run","code":"{code}"}}"#)
}
pub async fn main_entry(is_api: bool) -> std::process::ExitCode {
    match run(is_api).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let record = startup_failure_record(&error);
            let mut stderr = std::io::stderr().lock();
            let _ = std::io::Write::write_all(&mut stderr, record.as_bytes());
            let _ = std::io::Write::write_all(&mut stderr, b"\n");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_changed_waiting_page_keeps_the_limit_on_sign_in_attempts() {
        use axum::{body::Body, http::header};
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let secret = |name: &str, value: &str| {
            let path = directory.path().join(name);
            std::fs::write(&path, value).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            path.to_string_lossy().into_owned()
        };
        let settings = ProfileProcessSettings::from_map(&BTreeMap::from([
            ("MUSELENS_POSTGRES_HOST".into(), "postgres".into()),
            (
                "MUSELENS_BASE_URL".into(),
                "http://192.168.0.10:8081".into(),
            ),
            (
                "MUSELENS_ADMIN_PUBLIC_URL".into(),
                "https://photos.example.com".into(),
            ),
            ("MUSELENS_ADMIN_USERNAME".into(), "admin".into()),
            (
                "MUSELENS_DATABASE_DSN_FILE".into(),
                "/nonexistent/muselens-test-dsn".into(),
            ),
            (
                "MUSELENS_ADMIN_PASSWORD_FILE".into(),
                secret("password", "fixture-admin-secret"),
            ),
            (
                "MUSELENS_SESSION_SECRET_FILE".into(),
                secret("session", &"s".repeat(32)),
            ),
            ("MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT".into(), "2".into()),
        ]))
        .unwrap();
        let outside =
            boundary::authority(&url::Url::parse(&settings.admin_public_url).unwrap()).unwrap();
        let setup = database_setup(&settings).unwrap();
        let post = |router: axum::Router| {
            let outside = outside.clone();
            let origin = settings.admin_public_url.clone();
            async move {
                let page = router
                    .clone()
                    .oneshot(
                        Request::builder()
                            .uri("/storage/database")
                            .header(header::HOST, &outside)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                let cookie = page.headers()[header::SET_COOKIE]
                    .to_str()
                    .unwrap()
                    .split(';')
                    .next()
                    .unwrap()
                    .to_owned();
                let token = cookie.split_once('=').unwrap().1;
                router
                    .oneshot(
                        Request::builder()
                            .method("POST")
                            .uri("/storage/database")
                            .header(header::HOST, &outside)
                            .header(header::ORIGIN, origin)
                            .header(header::COOKIE, &cookie)
                            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                            .body(Body::from(format!(
                                "csrf_token={token}&action=authorize&username=x&password=wrong"
                            )))
                            .unwrap(),
                    )
                    .await
                    .unwrap()
                    .status()
            }
        };
        let first = waiting_administration(
            &settings,
            setup.clone(),
            &Error::unavailable("First reason."),
        )
        .unwrap();
        post(first.clone()).await;
        post(first).await;
        let second =
            waiting_administration(&settings, setup, &Error::unavailable("Second reason."))
                .unwrap();
        assert_eq!(post(second).await, StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn unavailable_administration_exposes_only_safe_recovery_gets() {
        use axum::{
            body::{Body, to_bytes},
            http::Method,
        };
        let router = unavailable_administration_routes(&Error::unavailable(
            "The database is <unreachable>.",
        ));
        for (method, path, status) in [
            (Method::GET, "/login", StatusCode::SERVICE_UNAVAILABLE),
            (Method::GET, "/readyz", StatusCode::SERVICE_UNAVAILABLE),
            (Method::GET, "/healthz", StatusCode::SERVICE_UNAVAILABLE),
            (Method::POST, "/login", StatusCode::METHOD_NOT_ALLOWED),
            (Method::POST, "/profiles", StatusCode::METHOD_NOT_ALLOWED),
            (
                Method::POST,
                "/unknown/private-value",
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (Method::DELETE, "/storage", StatusCode::METHOD_NOT_ALLOWED),
        ] {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            let body = String::from_utf8(
                to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(!body.contains("private-value"));
            if path == "/login" && status == StatusCode::SERVICE_UNAVAILABLE {
                assert!(body.contains("&lt;unreachable&gt;"));
                assert!(body.contains("href=\"/storage/database\""));
                assert!(!body.contains("<form"));
            }
        }
    }

    async fn answer(router: &axum::Router, path: &str) -> (StatusCode, String) {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(axum::body::Body::empty())
                    .expect("request"),
            )
            .await
            .expect("route");
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 65536)
            .await
            .expect("body");
        (status, String::from_utf8(body.to_vec()).expect("text"))
    }

    #[tokio::test]
    async fn a_late_dependency_leads_to_ready_without_a_restart() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // 0: database down, 1: database up but the schema differs, 2: ready.
        let state = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&state);
        let service = recovering(
            "apis",
            move || {
                let state = seen.load(Ordering::SeqCst);
                async move {
                    match state {
                        0 => Err(Error::unavailable("The database is unreachable.")),
                        1 => Err(Error::conflict("The database schema differs.")),
                        _ => Ok(axum::Router::new().route("/readyz", get(|| async { "ready" }))),
                    }
                }
            },
            |reason| Ok(unavailable_administration_routes(reason)),
            Backoff::new(Duration::from_millis(5), Duration::from_millis(20)),
        )
        .await
        .expect("service");
        let (status, body) = answer(&service.router, "/readyz").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("The database is unreachable."));
        for (next, expected) in [(1, "The database schema differs."), (2, "ready")] {
            state.store(next, Ordering::SeqCst);
            tokio::time::timeout(Duration::from_secs(5), async {
                while !answer(&service.router, "/readyz")
                    .await
                    .1
                    .contains(expected)
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("recovered");
        }
        assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
        // Once composed, the application is kept and nothing composes again.
        state.store(0, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
        service.recovery.expect("recovery task").abort();
    }

    #[tokio::test]
    async fn an_available_dependency_needs_no_recovery() {
        let service = recovering(
            "apis",
            || async { Ok(axum::Router::new().route("/readyz", get(|| async { "ready" }))) },
            |reason| Ok(unavailable_administration_routes(reason)),
            Backoff::new(Duration::from_secs(1), Duration::from_secs(1)),
        )
        .await
        .expect("service");
        assert!(service.recovery.is_none());
        assert_eq!(answer(&service.router, "/readyz").await.0, StatusCode::OK);
    }

    async fn health_response_for(
        origin: &str,
        expected_authority: &str,
        fragments: Vec<&'static [u8]>,
    ) -> Result<()> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("owned listener");
        let port = listener.local_addr().expect("owned address").port();
        let expected = format!("Host: {expected_authority}\r\n");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("owned request");
            stream.set_nodelay(true).expect("owned socket");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 4096);
                request.push(stream.read_u8().await.expect("health request byte"));
            }
            assert!(request.starts_with(b"GET /readyz HTTP/1.1\r\n"));
            assert!(
                request
                    .windows(expected.len())
                    .any(|part| part == expected.as_bytes())
            );
            for fragment in fragments {
                stream.write_all(fragment).await.expect("owned response");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let result = healthcheck("127.0.0.1", port, origin).await;
        server.await.expect("health server joined");
        result
    }
    async fn health_response(fragments: Vec<&'static [u8]>) -> Result<()> {
        health_response_for(
            "http://fixture.invalid:8081",
            "fixture.invalid:8081",
            fragments,
        )
        .await
    }

    #[tokio::test]
    async fn health_reads_a_complete_status_across_transport_fragments() {
        assert!(
            health_response(vec![b"HTTP/1.", b"1 2", b"00 OK\r", b"\n"])
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn incomplete_overlong_and_unsuccessful_health_responses_fail() {
        for fragments in [
            vec![&b"HTTP/1.1 200"[..]],
            vec![&b"HTTP/1.1 503 Unavailable\r\n"[..]],
            vec![&b"HTTP/1.1 200 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n"[..]],
        ] {
            assert!(health_response(fragments).await.is_err());
        }
    }

    #[tokio::test]
    async fn healthcheck_writes_a_bracketed_ipv6_authority() {
        assert!(
            health_response_for(
                "http://[::1]:8081",
                "[::1]:8081",
                vec![b"HTTP/1.1 200 OK\r\n"],
            )
            .await
            .is_ok()
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_process_inputs_fail_boundedly_only_when_relevant() {
        use std::os::unix::ffi::OsStringExt;

        let unrelated = OsString::from_vec(b"UNRELATED_\xff".to_vec());
        let environment = muselens_environment([
            (unrelated, OsString::from("ignored")),
            (OsString::from("MUSELENS_LOG_LEVEL"), OsString::from("info")),
        ])
        .expect("unrelated non-UTF8 environment name is ignored");
        assert_eq!(
            environment.get("MUSELENS_LOG_LEVEL").map(String::as_str),
            Some("info")
        );

        let invalid_name = OsString::from_vec(b"MUSELENS_\xff".to_vec());
        assert!(muselens_environment([(invalid_name, OsString::from("value"))]).is_err());
        let invalid_value = OsString::from_vec(b"value\xff".to_vec());
        assert!(
            muselens_environment([(OsString::from("MUSELENS_LOG_LEVEL"), invalid_value,)]).is_err()
        );
        assert!(command_arguments([OsString::from_vec(b"--healthcheck\xff".to_vec())]).is_err());
    }

    #[test]
    fn startup_failure_record_is_single_line_bounded_json_without_private_message() {
        let stable = Error::unavailable("synthetic private database detail");
        let record = startup_failure_record(&stable);
        let value: serde_json::Value = serde_json::from_str(&record).expect("JSON record");
        assert_eq!(
            value,
            serde_json::json!({
                "event": "service_failed",
                "stage": "service_start_or_run",
                "code": "service_unavailable"
            })
        );
        assert!(!record.contains('\n'));
        assert!(!record.contains("synthetic private database detail"));

        let unbounded = Error::new(
            muselens_core::ErrorKind::Internal,
            format!("{}!", "x".repeat(100)),
            "another private detail",
        );
        let fallback: serde_json::Value =
            serde_json::from_str(&startup_failure_record(&unbounded)).expect("fallback JSON");
        assert_eq!(fallback["code"], "internal_error");
    }
}
