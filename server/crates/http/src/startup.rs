//! Runtime composition. Concrete adapters are chosen here, outside request handlers.
mod healthcheck;
mod recovery;
mod waiting;
use crate::web_v1;
use crate::{
    api::{self, ApiState},
    base::routers::{self, Screens},
    boundary::{self, Ingress},
    door::{Door, ServerKey},
    health::{Health, Records, WithHealth},
    phones::Phones,
    sign_in::{Addresses, AdminPassword, Administrator, SignIn, Terms},
    web::{self, WebState},
};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use muselens_core::{
    Error, Result,
    base::retry::Backoff,
    computers::{app_settings::AppSettingsStore, numbers::Offers, server_identity::ServerKeyHash},
    services::{
        control::Readiness,
        web_views::{MaintenanceDesk, ProgressReader},
    },
    setup::process,
    setup::settings::{
        ApiProcessSettings, ArchiveSettings, DoorSettings, ProfileProcessSettings, logs_arrive,
        logs_folder,
    },
};
use muselens_media::storage::thumbnails::{FREE, Thumbnails};
use muselens_postgres::{
    self as pg,
    base::connection::{
        DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig, connect_pool, read_protected_text,
    },
};
use std::{collections::BTreeMap, future::Future, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
};
use tower::ServiceExt;

use healthcheck::*;
use recovery::*;
use waiting::*;

struct ApiReadiness {
    database: pg::base::readiness::ReadinessRepository,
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

fn service(is_api: bool) -> &'static str {
    if is_api {
        "muselens-api"
    } else {
        "muselens-profile-manager"
    }
}
/// Keep a log file too, except for a health check, which another process does.
fn start_logs(
    is_api: bool,
    level: &str,
    values: &BTreeMap<String, String>,
    check: bool,
) -> Result<()> {
    let folder = logs_folder(values)?.filter(|_| !check);
    let source = if is_api { "apis" } else { "profile-manager" };
    muselens_logs::start(
        service(is_api),
        source,
        level,
        folder.as_deref(),
        logs_arrive(values),
    )
    .map_err(|_| Error::internal("Service tracing could not be initialized."))
}
fn originals(staging: &Path, archive: ArchiveSettings) -> web_v1::Originals {
    web_v1::Originals::new(muselens_media::storage::FilesystemArchive {
        staging_root: staging.to_owned(),
        archive_root: archive.root,
        archive_uuid: archive.uuid,
        require_mount: true,
    })
}
/// Compose the client API using validated role settings and concrete adapters.
pub async fn api_application(
    settings: &ApiProcessSettings,
    server: Option<ServerKeyHash>,
) -> Result<axum::Router> {
    let config = ProtectedDatabaseConfig::from_secret_file(
        &settings.database.dsn_file,
        DatabasePolicy::from(&settings.database),
        DatabaseRole::Runtime,
    )?;
    let pool = connect_pool(&config, 12).await?;
    let capacity = pg::base::schema::verify_browser_capacity(&pool).await?;
    let key = read_protected_text(&settings.token_derivation_secret_file, 32, 4096)?.into_bytes();
    let pace_key = key.clone();
    let staging = Arc::new(muselens_media::storage::StagingStore::new(
        settings.staging_root.clone(),
        settings.max_upload_bytes,
    ));
    staging.verify_readiness()?;
    let jobs = pg::collection::jobs::JobRepository::new(
        pool.clone(),
        i64::from(settings.lease_seconds),
        key.clone(),
    )?
    .with_capacity(capacity);
    let jobs = jobs.with_archive_check();
    let state = ApiState {
        agents: Arc::new(pg::computers::agents::AgentRepository::new(
            pool.clone(),
            i64::from(settings.protocol_version),
            key,
        )?),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
        jobs: Arc::new(jobs),
        pace: Arc::new(pg::collection::pace::PaceRepository::new(
            pool.clone(),
            pace_key,
        )?),
        discovery: Arc::new(pg::collection::discovery::DiscoveryRepository::new(
            pool.clone(),
        )),
        posts: Arc::new(pg::collection::posts::PostRepository::new(pool.clone())),
        uploads: Arc::new(pg::photos::uploads::UploadRepository::new(pool.clone())),
        receipts: Arc::new(
            pg::photos::analysis_receipts::AnalysisReceiptRepository::new(
                pool.clone(),
                settings.max_upload_bytes as i64,
            ),
        ),
        staging: Arc::clone(&staging),
        updates: crate::base::updates::Updates::new(settings.updates.as_deref()).with_maintenance(
            Arc::new(pg::base::maintenance::MaintenanceRepository::new(
                pool.clone(),
            )),
        ),
        protocol_version: i64::from(settings.protocol_version),
        max_json_bytes: settings.max_json_bytes,
        max_upload_bytes: settings.max_upload_bytes as i64,
    };
    let app_settings: Arc<dyn AppSettingsStore> = Arc::new(
        pg::computers::app_settings::AppSettingsRepository::new(pool.clone()),
    );
    crate::speech::begin(Arc::clone(&app_settings)).await;
    let (board, hears) = pg::computers::board::SharedBoard::new(pool.clone());
    tokio::spawn(hears);
    let board = Arc::new(board);
    let profiles = web_v1::app_router(web_v1::AppProfiles {
        agents: Arc::clone(&state.agents),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
    })
    .merge(web_v1::library_router(web_v1::AppLibrary {
        agents: Arc::clone(&state.agents),
        library: Arc::new(pg::screens::library::LibraryRepository::new(pool.clone())),
        captions: Arc::new(pg::captions::caption_claims::CaptionRepository::new(
            pool.clone(),
        )),
        board: board.clone(),
        health: Arc::new(Health::start(
            Records::of(&pool),
            DatabasePolicy::from(&settings.database),
            settings.updates.as_deref(),
            &settings.staging_root,
            settings
                .archive
                .as_ref()
                .map(|archive| archive.root.as_path()),
            Arc::new(pg::base::maintenance::MaintenanceRepository::new(
                pool.clone(),
            )),
        )),
        updates: state.updates.clone(),
        originals: settings
            .archive
            .clone()
            .map(|archive| originals(&settings.staging_root, archive)),
        faces: web_v1::FacesDrawn::default(),
    }))
    .merge(web_v1::settings_router(web_v1::AppsOwnSettings {
        agents: Arc::clone(&state.agents),
        settings: app_settings,
    }))
    .merge(web_v1::own_computer_router(web_v1::OwnComputer {
        agents: Arc::clone(&state.agents),
        computers: Arc::new(pg::computers::agents::AgentAdministrationRepository::new(
            pool.clone(),
        )),
        board,
    }))
    .merge(web_v1::chosen_router(web_v1::AppChosen {
        agents: Arc::clone(&state.agents),
        store: Arc::new(pg::collection::chosen::ChosenRepository::new(pool.clone())),
    }))
    .merge(web_v1::rota_router(web_v1::AppRota {
        agents: Arc::clone(&state.agents),
        store: Arc::new(pg::collection::rota::RotaRepository::new(pool.clone())),
    }));
    let connections = api::connections_router(api::ConnectionsState {
        desk: Arc::new(pg::computers::connections::Connections::new(pool.clone())),
        protocol_version: state.protocol_version,
        offers: server.map(|key| Arc::new(Offers::new(key))),
    });
    // Without a key nothing answers there, as on a server from before.
    let server_key = server.map_or_else(axum::Router::new, |server| {
        api::server_key_router(api::ServerKeyState {
            keys: Arc::new(pg::computers::connections::Connections::new(pool.clone())),
            server,
        })
    });
    let logs = api::logs_router(api::LogsState::new(
        Arc::clone(&state.agents),
        Arc::new(pg::base::log_names::LogNameRepository::new(pool.clone())),
        settings.logs_arrive,
    ));
    let router = api::router(state)
        .merge(logs)
        .merge(connections)
        .merge(server_key)
        .merge(profiles)
        .merge(boundary::health_routes(Arc::new(ApiReadiness {
            database: pg::base::readiness::ReadinessRepository::new(pool),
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
/// Database setup is composed once for the life of the process, so that its limit on
/// sign-in attempts survives a changed waiting page.
fn database_setup(
    settings: &ProfileProcessSettings,
    password: Arc<AdminPassword>,
) -> Result<Option<axum::Router>> {
    Ok(Some(web::database::router(settings, password)?))
}
/// The home and outside routers, each answering its own host only.
fn by_address(settings: &ProfileProcessSettings, screens: Screens) -> Result<axum::Router> {
    let timeout = Duration::from_secs(u64::from(settings.request_timeout_seconds));
    let ingress =
        |origin: &str| Ingress::new(origin, None, settings.max_json_bytes, 0, timeout, timeout);
    let outside = url::Url::parse(&settings.admin_public_url)
        .map_err(|_| Error::invalid("The ingress origin is invalid."))?;
    let outside = boundary::authority(&outside)?;
    let (home_router, outside_router) = screens.routers(settings.admin_opens_all);
    Ok(routers::by_address(
        outside,
        boundary::protect(home_router, ingress(&settings.base_url)?),
        boundary::protect(outside_router, ingress(&settings.admin_public_url)?),
    ))
}
async fn administration(
    settings: &ProfileProcessSettings,
    password: Arc<AdminPassword>,
    database_setup: Option<axum::Router>,
    stop: watch::Receiver<bool>,
) -> Result<axum::Router> {
    let config = ProtectedDatabaseConfig::from_secret_file(
        &settings.database.dsn_file,
        DatabasePolicy::from(&settings.database),
        DatabaseRole::Runtime,
    )?;
    let pool = connect_pool(&config, 8).await?;
    pg::base::schema::verify(&pool).await?;
    let state = WebState {
        max_json_bytes: settings.max_json_bytes,
        sign_in: Arc::new(SignIn::new(
            Arc::new(pg::computers::admin_sessions::AdminSessionRepository::new(
                pool.clone(),
            )),
            Administrator {
                username: settings.admin_username.clone(),
                password,
                secret: read_protected_text(&settings.session_secret_file, 32, 4096)?.into_bytes(),
            },
            &Terms {
                session_hours: i64::from(settings.session_hours),
                remember_days: i64::from(settings.remember_session_days),
                attempts: settings.login_attempt_limit,
                window: Duration::from_secs(u64::from(settings.login_window_seconds)),
                block: Duration::from_secs(u64::from(settings.login_block_seconds)),
            },
        )?),
        addresses: Addresses {
            home: settings.base_url.clone(),
            outside: Some(settings.admin_public_url.clone()),
            all_outside: settings.admin_opens_all,
        },
    };
    let desk: Arc<dyn MaintenanceDesk> = Arc::new(
        pg::base::maintenance::MaintenanceRepository::new(pool.clone()),
    );
    let app_settings: Arc<dyn AppSettingsStore> = Arc::new(
        pg::computers::app_settings::AppSettingsRepository::new(pool.clone()),
    );
    crate::speech::begin(Arc::clone(&app_settings)).await;
    let (board, hears) = pg::computers::board::SharedBoard::new(pool.clone());
    tokio::spawn(hears);
    let board = Arc::new(board);
    let progress: Arc<dyn ProgressReader> = Arc::new(WithHealth {
        work: Arc::new(pg::screens::progress::ProgressRepository::new(pool.clone())),
        health: Health::start(
            Records::of(&pool),
            DatabasePolicy::from(&settings.database),
            settings.updates.as_deref(),
            &settings.staging_root,
            settings.archive_root.as_deref(),
            Arc::clone(&desk),
        ),
        board: board.clone(),
    });
    let phones = Phones::start(
        Arc::new(pg::computers::phones::PhoneRepository::new(pool.clone())),
        Arc::clone(&progress),
        stop.clone(),
    );
    let page_state = web_v1::WebV1State::new(
        &state,
        web_v1::Sources {
            profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
                pool.clone(),
            )),
            progress,
            settings: app_settings,
            updates: crate::base::updates::Updates::new(settings.updates.as_deref()),
            maintenance: desk,
            phones,
        },
        stop,
    );
    let cleanup = web_v1::CleanupState {
        page: page_state.clone(),
        library: Arc::new(pg::archive::cleanup::CleanupRepository::new(pool.clone())),
    };
    let archive_check = web_v1::ArchiveCheckState {
        page: page_state.clone(),
        desk: Arc::new(pg::archive::library_checks::LibraryChecks::new(
            pool.clone(),
        )),
    };
    let records = web_v1::RecordsCheckState {
        page: page_state.clone(),
        records: Arc::new(pg::base::promises::Records::new(pool.clone())),
    };
    let operator = web_v1::OperatorState {
        page: page_state.clone(),
        photos: Arc::new(
            pg::screens::administration::AdministrationReadRepository::new(pool.clone()),
        ),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
        configurations: Arc::new(pg::profiles::configurations::ConfigurationRepository::new(
            pool.clone(),
        )),
        archives: Arc::new(pg::archive::archives::ArchiveRegistryRepository::new(
            pool.clone(),
        )),
        administration: Arc::new(
            pg::screens::administration::AdministrationReadRepository::new(pool.clone()),
        ),
        jobs: Arc::new(pg::collection::jobs::JobAdministrationRepository::new(
            pool.clone(),
        )),
    };
    let speed = web_v1::SpeedDesk {
        page: page_state.clone(),
        library: Arc::new(pg::screens::library::LibraryRepository::new(pool.clone())),
    };
    let rota = web_v1::RotaDesk {
        page: page_state.clone(),
        store: Arc::new(pg::collection::rota::RotaRepository::new(pool.clone())),
    };
    let computers = web_v1::ComputersState {
        page: page_state.clone(),
        desk: Arc::new(pg::computers::connections::Connections::new(pool.clone())),
        agents: Arc::new(pg::computers::agents::AgentAdministrationRepository::new(
            pool.clone(),
        )),
        board,
    };
    let gallery = web_v1::GalleryState {
        page: page_state.clone(),
        library: Arc::new(pg::archive::gallery::GalleryRepository::new(pool.clone())),
        pictures: settings.archive.clone().map(|archive| {
            web_v1::Pictures::new(
                originals(&settings.staging_root, archive),
                Thumbnails::new(settings.thumbnails.clone(), settings.thumbnails_limit, FREE),
            )
        }),
    };
    if let Some(pictures) = gallery.pictures.clone() {
        let ready = web_v1::Ready::new(Arc::clone(&gallery.library), pictures);
        tokio::spawn(ready.run(gallery.page.stop.clone()));
    }
    by_address(
        settings,
        Screens {
            shared: vec![
                crate::base::pages::files().with_state(()),
                web::router(state),
                web_v1::routes().with_state(page_state.clone()),
                boundary::health_routes(Arc::new(pg::base::readiness::ReadinessRepository::new(
                    pool,
                ))),
            ],
            home_only: vec![
                web_v1::home_routes().with_state(page_state),
                web_v1::gallery_routes().with_state(gallery),
                web_v1::cleanup_routes().with_state(cleanup),
                web_v1::archive_check_routes().with_state(archive_check),
                web_v1::records_check_routes().with_state(records),
                web_v1::computer_routes().with_state(computers),
                web_v1::speed_routes().with_state(speed),
                web_v1::rota_routes().with_state(rota),
                web_v1::operator_routes().with_state(operator),
            ],
            outside_only: database_setup.into_iter().collect(),
        },
    )
}
async fn wait_for_ctrl_c() {
    if tokio::signal::ctrl_c().await.is_err() {
        tracing::error!(event = "shutdown_ctrl_c_unavailable");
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
                        tracing::error!(event = "shutdown_signal_stream_closed");
                        std::future::pending::<()>().await;
                    }
                }
                Err(_) => {
                    tracing::error!(event = "shutdown_signal_unavailable");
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
/// A key that cannot be used does not keep the server from starting. The apps talk only with
/// encryption, so it goes on with a key that it does not keep.
fn server_key(settings: &DoorSettings) -> Option<ServerKey> {
    ServerKey::kept(&settings.key_file)
        .inspect_err(|_| tracing::error!(event = "server_key_unusable"))
        .or_else(|_| ServerKey::passing())
        .ok()
}
async fn stopping(mut stopped: watch::Receiver<bool>) {
    let _ = stopped.wait_for(|stopped| *stopped).await;
}
async fn left(door: Option<tokio::task::JoinHandle<()>>) {
    if let Some(door) = door {
        let _ = door.await;
    }
}
pub async fn run(is_api: bool) -> Result<()> {
    let values = process::environment(std::env::vars_os())?;
    let args = process::arguments(std::env::args_os().skip(1))?;
    let check = match args.as_slice() {
        [] => false,
        [arg] if arg == "--healthcheck" => true,
        _ => return Err(Error::invalid("The service command is invalid.")),
    };
    let (stop, stopped) = watch::channel(false);
    tokio::spawn(async move {
        shutdown().await;
        stop.send_replace(true);
    });
    let mut door = None;
    let ended = stopped.clone();
    let (address, port, service) = if is_api {
        let s = ApiProcessSettings::from_map(&values)?;
        start_logs(is_api, &s.log_level, &values, check)?;
        if check {
            return healthcheck(&s.bind_address, s.port, &s.base_url).await;
        }
        let (address, port) = (s.bind_address.clone(), s.port);
        let key = s.door.as_ref().and_then(server_key);
        if let Some(settings) = &s.door {
            // The administration is behind it too, and does not wait for what this program needs.
            let opened = Door::open(settings, key.as_ref()).await?;
            door = Some(tokio::spawn(opened.serve(stopping(stopped.clone()))));
        }
        let server = key.map(|key| key.hash);
        let settings = Arc::new(s);
        let waiting = Arc::clone(&settings);
        let composed = recovering(
            move || {
                let settings = Arc::clone(&settings);
                async move { api_application(&settings, server).await }
            },
            move |reason| waiting_api(&waiting, reason),
            Backoff::new(RECOVERY_FIRST_DELAY, RECOVERY_MAX_DELAY),
        );
        let service = tokio::select! {
            service = composed => service?,
            () = stopping(ended.clone()) => {
                left(door).await;
                return Ok(());
            }
        };
        (address, port, service)
    } else {
        let s = ProfileProcessSettings::from_map(&values)?;
        start_logs(is_api, &s.log_level, &values, check)?;
        if check {
            return healthcheck(&s.bind_address, s.port, &s.base_url).await;
        }
        let (address, port) = (s.bind_address.clone(), s.port);
        let settings = Arc::new(s);
        let waiting = Arc::clone(&settings);
        let password = Arc::new(AdminPassword::read(&settings)?);
        let setup = database_setup(&settings, Arc::clone(&password))?;
        let waiting_setup = setup.clone();
        let composed = recovering(
            move || {
                let settings = Arc::clone(&settings);
                let setup = setup.clone();
                let password = Arc::clone(&password);
                let stopped = stopped.clone();
                async move { administration(&settings, password, setup, stopped).await }
            },
            move |reason| waiting_administration(&waiting, waiting_setup.clone(), reason),
            Backoff::new(RECOVERY_FIRST_DELAY, RECOVERY_MAX_DELAY),
        );
        let service = tokio::select! {
            service = composed => service?,
            () = stopping(ended.clone()) => {
                left(door).await;
                return Ok(());
            }
        };
        (address, port, service)
    };
    let listener = tokio::net::TcpListener::bind((address.as_str(), port))
        .await
        .map_err(|_| Error::unavailable("The service listener could not be opened."))?;
    tracing::info!(event = "service_ready");
    // Open event streams end with it too. They would otherwise keep the service from stopping.
    let served = axum::serve(listener, service.router)
        .with_graceful_shutdown(stopping(ended))
        .await;
    left(door).await;
    if let Some(recovery) = service.recovery {
        recovery.abort();
    }
    served.map_err(|_| Error::unavailable("The HTTP service stopped unexpectedly."))
}
pub async fn main_entry(is_api: bool) -> std::process::ExitCode {
    let ended = run(is_api).await;
    muselens_logs::finish();
    match ended {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            // The settings may be wrong, and then nothing else is there to log it.
            let line = muselens_logs::Origin::here(service(is_api)).failure(&error.code);
            let _ = std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes());
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
