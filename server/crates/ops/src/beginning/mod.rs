//! What a server needs before its first release can be installed on an empty computer: settings,
//! secrets, a database with everything a new one begins with, and the mark of the photo folder.
//! Whatever is there already is kept, so the same command goes on after it was cut off.
mod certificate;
pub mod command;
mod here;
pub mod postgres;
mod settings;
#[cfg(test)]
mod tests;
pub mod units;

use crate::{
    base::config::DeploymentSettings,
    readiness::probes,
    update::{DockerHost, Host, settings_of},
};
use muselens_core::{
    Error, Result,
    computers::app_settings::{AppSettingsStore, LANGUAGE},
    contracts::{pace::Speed, web::SpeedChange},
    services::{
        control::{ArchiveRegistration, Archives, Configurations},
        web_views::LibraryOverview,
    },
    setup::configuration::{ValidatedConfiguration, default_configuration},
};
use muselens_language::spoken;
use muselens_postgres::{
    archive::archives::ArchiveRegistryRepository,
    base::{
        connection::{DatabaseRole, connect_pool},
        provisioning::Administrator,
        setup,
    },
    computers::app_settings::AppSettingsRepository,
    profiles::configurations::ConfigurationRepository,
    screens::library::LibraryRepository,
};
use serde::Serialize;
use std::{
    fs,
    io::Write,
    net::{IpAddr, Ipv4Addr, TcpListener},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const ACTOR: &str = "installation";
const PHOTO_FOLDER: &str = "archive";

/// What only the owner knows. Everything else has a value that fits every home.
pub struct Wishes {
    pub home: PathBuf,
    pub photos: PathBuf,
    /// Where the apps find this computer.
    pub address: Ipv4Addr,
    pub port: u16,
    pub owner: String,
    /// Without one the server gets a random one.
    pub password: Option<String>,
    pub time_zone: String,
    pub outside: Option<Outside>,
    pub database: Database,
}
/// The name for browsers outside, and the proxy that brings them.
pub struct Outside {
    pub name: String,
    pub proxy: Ipv4Addr,
}
pub enum Database {
    /// A PostgreSQL that is made for this server, in a container of its own.
    Own {
        port: u16,
    },
    Existing(Existing),
}
pub struct Existing {
    pub host: String,
    pub address: IpAddr,
    pub port: u16,
    pub name: String,
    /// The certificate authority of its certificate.
    pub authority: PathBuf,
    pub administrator: String,
    pub password: String,
}

/// What a person agrees to before anything is made.
#[derive(Serialize)]
pub struct Plan {
    pub home: PathBuf,
    pub photos: PathBuf,
    pub address: String,
    pub owner: String,
    pub time_zone: String,
    pub own_database: bool,
    /// A server used this photo folder before. It must not run any more.
    pub photos_known: bool,
    /// The settings of an earlier run hold, and not the ones that were given now.
    pub goes_on: bool,
}
#[derive(Serialize)]
pub struct Prepared {
    pub home: PathBuf,
    pub address: String,
    pub owner: String,
    /// The file with the password of the owner.
    pub password_file: PathBuf,
    pub database: String,
}

pub struct Beginning(Wishes);

fn unmade(what: &'static str) -> impl Fn(std::io::Error) -> Error {
    move |_| Error::unavailable(what)
}

impl Beginning {
    pub fn new(wishes: Wishes) -> Result<Self> {
        settings::fit(&wishes)?;
        Ok(Self(wishes))
    }

    fn began(&self) -> bool {
        self.0.home.join("settings/operator.env").exists()
    }

    /// Changes nothing.
    pub async fn look(&self) -> Result<Plan> {
        let wishes = &self.0;
        if wishes.home.join("updates/memory.json").exists() {
            return Err(Error::conflict(
                "A server is installed here already. Its updates go by themselves.",
            ));
        }
        if !fs::metadata(&wishes.photos).is_ok_and(|found| found.is_dir()) {
            return Err(Error::unavailable(
                "The folder of the photos is not there. Connect it first.",
            ));
        }
        postgres::docker_answers().await?;
        let goes_on = self.began();
        let mark = photos_mark(&wishes.photos)?;
        if goes_on {
            settings_of(&wishes.home)?;
        } else {
            free(wishes.address, wishes.port)?;
            let reached = self.reached().await?;
            // What the programs refuse later would stand in the way of every other run.
            settings::check(wishes, &reached, mark.unwrap_or_else(Uuid::new_v4))?;
            if matches!(wishes.database, Database::Own { .. }) {
                postgres::nothing_there(&wishes.home).await?;
                postgres::free(&reached)?;
            }
        }
        Ok(Plan {
            home: wishes.home.clone(),
            photos: wishes.photos.clone(),
            address: format!("http://{}:{}", wishes.address, wishes.port),
            owner: wishes.owner.clone(),
            time_zone: wishes.time_zone.clone(),
            own_database: matches!(wishes.database, Database::Own { .. }),
            photos_known: mark.is_some(),
            goes_on,
        })
    }

    async fn reached(&self) -> Result<settings::Reached> {
        match &self.0.database {
            Database::Own { port } => postgres::own_address(*port).await,
            Database::Existing(existing) => Ok(settings::Reached::from(existing)),
        }
    }

    pub async fn run(&self) -> Result<Prepared> {
        self.look().await?;
        let wishes = &self.0;
        if !self.began() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&wishes.home)
                .map_err(unmade("The folder of the server could not be made."))?;
            let reached = self.reached().await?;
            let archive = mark_photos(&wishes.photos)?;
            settings::write(wishes, &reached, archive)?;
        }
        let settings = settings_of(&wishes.home)?;
        probes::validate_secret_material(&settings)?;
        self.database(&settings).await?;
        self.first_records(&settings).await?;
        if settings.postgres_container.is_some() {
            postgres::seal(&wishes.home).await?;
        }
        let of = |key: &str| settings.values.get(key).cloned().unwrap_or_default();
        Ok(Prepared {
            home: wishes.home.clone(),
            address: settings.base_url.clone(),
            owner: of("MUSELENS_ADMIN_USERNAME"),
            password_file: of("MUSELENS_ADMIN_PASSWORD_FILE").into(),
            database: format!(
                "{}:{}",
                settings.postgres_policy.host, settings.postgres_policy.port
            ),
        })
    }

    /// The tables come in one transaction. Before it the database is empty, after it whole.
    async fn database(&self, settings: &DeploymentSettings) -> Result<()> {
        let home = &self.0.home;
        if settings.postgres_container.is_some() {
            postgres::start(home, settings).await?;
        }
        let host = DockerHost {
            home: home.clone(),
            settings,
        };
        if host
            .database()
            .await
            .is_ok_and(|found| found == probes::compact_digest())
        {
            return Ok(());
        }
        let administrator = match (&self.0.database, &settings.postgres_container) {
            (_, Some(_)) => postgres::administrator(home, settings).await?,
            (Database::Existing(existing), None) => Administrator::new(
                &settings.postgres_policy,
                &existing.administrator,
                &existing.password,
            ),
            (Database::Own { .. }, None) => {
                return Err(Error::invalid(
                    "The settings that are here already use a PostgreSQL of yours. Name it again.",
                ));
            }
        };
        let there = administrator.look().await?.accounts;
        let accounts = DatabaseRole::ALL
            .into_iter()
            .map(|role| settings.database(role))
            .collect::<Result<Vec<_>>>()?;
        administrator.prepare(&accounts).await?;
        for role in DatabaseRole::ALL {
            // One that was there keeps its password, so another server may still use it.
            let pool = probes::pool(settings, role).await.map_err(|error| {
                if there.contains(&role.name()) {
                    Error::conflict(
                        "This PostgreSQL has accounts of another MuseLens server. Name another PostgreSQL together with a new --home, or restore that server.",
                    )
                } else {
                    error
                }
            })?;
            pool.close().await;
        }
        let owner = connect_pool(&settings.database(DatabaseRole::Schema)?, 1).await?;
        let made = setup::initialize(&owner).await;
        owner.close().await;
        made
    }

    /// What a new database has to know before anybody opens a screen.
    async fn first_records(&self, settings: &DeploymentSettings) -> Result<()> {
        let pool = probes::pool(settings, DatabaseRole::Runtime).await?;
        let written = async {
            let configurations = ConfigurationRepository::new(pool.clone());
            let known = configurations.list_config_revisions().await?;
            if !known.iter().any(|one| one.active) {
                // The highest limit is for owners who know what their login can take.
                let medium = SpeedChange {
                    speed: Some(Speed::Normal),
                    ..Default::default()
                };
                LibraryRepository::new(pool.clone())
                    .change_speed(&medium, ACTOR)
                    .await?;
                let first = configurations
                    .create_config_revision(&defaults(&self.0.time_zone)?, ACTOR, None)
                    .await?;
                configurations.activate_config(first.id, ACTOR).await?;
            }
            AppSettingsRepository::new(pool.clone())
                .settle(LANGUAGE, &spoken().name().into(), ACTOR)
                .await?;
            let archives = ArchiveRegistryRepository::new(pool.clone());
            if archives.list_server_archives().await?.is_empty() {
                let archive = ArchiveRegistration {
                    location_key: PHOTO_FOLDER,
                    archive_uuid: settings.archive_uuid,
                    enabled: true,
                    scanner_source_id: None,
                    scanner_relative_prefix: None,
                    clear_scanner_binding: false,
                };
                archives.register_server_archive(archive, ACTOR).await?;
            }
            Ok(())
        }
        .await;
        pool.close().await;
        written
    }
}

/// The defaults of every server, with the days of the place where it stands.
fn defaults(time_zone: &str) -> Result<ValidatedConfiguration> {
    let mut document = default_configuration()?.into_value();
    document["publication"]["calendar_timezone"] = time_zone.into();
    ValidatedConfiguration::new(document)
        .map_err(|_| Error::invalid("There is no such time zone. Name it like Asia/Seoul."))
}

fn free(address: Ipv4Addr, port: u16) -> Result<()> {
    TcpListener::bind((address, port)).map(drop).map_err(|_| {
        Error::invalid("The address is not one of this computer, or another program uses its port.")
    })
}

/// The number that a photo folder carries once a server uses it.
fn photos_mark(photos: &Path) -> Result<Option<Uuid>> {
    let file = photos.join(muselens_media::storage::ARCHIVE_SENTINEL);
    match fs::read_to_string(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Error::unavailable(
            "The mark of the photo folder could not be read.",
        )),
        Ok(text) => Uuid::parse_str(text.trim())
            .map(Some)
            .map_err(|_| Error::conflict("The mark of the photo folder is not one of MuseLens.")),
    }
}
fn mark_photos(photos: &Path) -> Result<Uuid> {
    if let Some(known) = photos_mark(photos)? {
        return Ok(known);
    }
    let mark = Uuid::new_v4();
    let place = photos.join(muselens_media::storage::ARCHIVE_SENTINEL);
    let partial = place.with_extension("partial");
    let write = || {
        let mut file = fs::File::create(&partial)?;
        file.write_all(mark.to_string().as_bytes())?;
        file.sync_all()?;
        fs::rename(&partial, &place)
    };
    write().map_err(unmade(
        "This account cannot write into the folder of the photos.",
    ))?;
    Ok(mark)
}
