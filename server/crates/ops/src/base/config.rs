//! Strict operator settings with no shell evaluation and no inline credentials.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

use muselens_core::{
    Error, Result,
    setup::settings::{
        ApiProcessSettings, ProfileProcessSettings, WorkerProcessSettings, missing,
        trusted_certificate,
    },
};
use muselens_language::Language;
use muselens_postgres::base::connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig};
use muselens_release::Shelf;
use url::Url;
use uuid::Uuid;

use crate::base::filesystem::read_private;

mod values;
use values::*;
pub use values::{NO_PROXY, parse_environment};

const DEFAULT_RUST_IMAGE: &str = "rust:1.90.0-slim-trixie@sha256:7fa728f3678acf5980d5db70960cf8491aff9411976789086676bdf0c19db39e";
const DEFAULT_RUNTIME_IMAGE: &str =
    "debian:trixie-slim@sha256:f6b08b09a05725f9431502d3b5714f5c4576e82c1a84fa1debe0c24a7e0c3ec4";
const DEFAULT_CADDY_IMAGE: &str =
    "caddy:2.10.2-alpine@sha256:4c6e91c6ed0e2fa03efd5b44747b625fec79bc9cd06ac5235a779726618e530d";
const DEFAULT_POSTGRES_CLIENT_IMAGE: &str =
    "postgres:18-alpine@sha256:77f585114c32fbca283dc835b0596f4e52b51b4c6662d7810b2f4084f60a1873";
pub const ENVIRONMENT_KEYS: &[&str] = &[
    "MUSELENS_IMAGE_TAG",
    "MUSELENS_BIND_ADDRESS",
    "MUSELENS_TRUSTED_EDGE_ADDRESS",
    "MUSELENS_HTTP_PORT",
    "MUSELENS_ADMIN_FQDN",
    "MUSELENS_ADMIN_USERNAME",
    "MUSELENS_ADMIN_OPENS_ALL",
    "MUSELENS_SESSION_HOURS",
    "MUSELENS_TIME_ZONE",
    "MUSELENS_REMEMBER_SESSION_DAYS",
    "MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT",
    "MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS",
    "MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS",
    "MUSELENS_LEASE_SECONDS",
    "MUSELENS_LOG_DRIVER",
    "MUSELENS_LOGS_ARRIVE",
    "MUSELENS_LOG_LEVEL",
    "MUSELENS_ENVIRONMENT",
    "MUSELENS_MAX_JSON_BYTES",
    "MUSELENS_MAX_UPLOAD_BYTES",
    "MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS",
    "MUSELENS_HTTP_UPLOAD_TIMEOUT_SECONDS",
    "MUSELENS_SERVICE_STOP_GRACE_PERIOD",
    "MUSELENS_API_STOP_GRACE_PERIOD",
    "MUSELENS_WORKER_STOP_GRACE_PERIOD",
    "MUSELENS_GATEWAY_STOP_GRACE_PERIOD",
    "MUSELENS_WORKER_NAME",
    "MUSELENS_WORKER_LEASE_SECONDS",
    "MUSELENS_WORKER_POLL_SECONDS",
    "MUSELENS_WORKER_MAX_ATTEMPTS",
    "MUSELENS_WORKER_BINDING_CHECK_SECONDS",
    "MUSELENS_WORKER_RETRY_MAX_SECONDS",
    "MUSELENS_STAGING_HOST_PATH",
    "MUSELENS_ARCHIVE_HOST_PATH",
    "MUSELENS_ARCHIVE_UUID",
    "MUSELENS_POSTGRES_HOST",
    "MUSELENS_POSTGRES_ADDRESS",
    "MUSELENS_POSTGRES_PORT",
    "MUSELENS_POSTGRES_DATABASE",
    "MUSELENS_POSTGRES_STATEMENT_TIMEOUT_MS",
    "MUSELENS_POSTGRES_LOCK_TIMEOUT_MS",
    "MUSELENS_POSTGRES_CA_FILE",
    "MUSELENS_POSTGRES_RUNTIME_DSN_FILE",
    "MUSELENS_POSTGRES_SCHEMA_DSN_FILE",
    "MUSELENS_POSTGRES_BACKUP_DSN_FILE",
    "MUSELENS_ADMIN_PASSWORD_FILE",
    "MUSELENS_SESSION_SECRET_FILE",
    "MUSELENS_TOKEN_DERIVATION_SECRET_FILE",
    "MUSELENS_BACKUP_DIR",
    "MUSELENS_BACKUP_KEEP",
    "MUSELENS_BACKUP_TIME",
    "MUSELENS_BACKUP_COPY_DIR",
    "MUSELENS_BACKUP_COPY_KEEP",
    "MUSELENS_IMAGE_EVIDENCE_DIR",
    "MUSELENS_POSTGRES_CLIENT_IMAGE",
    "MUSELENS_POSTGRES_CLIENT_NETWORK",
    "MUSELENS_POSTGRES_CONTAINER",
    "MUSELENS_DEPLOY_WAIT_SECONDS",
    "MUSELENS_MEMORY_LIMIT",
    "MUSELENS_CPU_LIMIT",
    "MUSELENS_CONTAINER_UID",
    "MUSELENS_CONTAINER_GID",
    "MUSELENS_GATEWAY_UID",
    "MUSELENS_GATEWAY_GID",
    "MUSELENS_RUST_IMAGE",
    "MUSELENS_RUNTIME_IMAGE",
    "MUSELENS_CADDY_IMAGE",
    "MUSELENS_RELEASES_ADDRESS",
    muselens_language::VARIABLE,
];

/// The place that new versions are published at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleasesFrom {
    /// The repository as the API of GitHub names it.
    GitHub(String),
    Folder(PathBuf),
}

pub struct DeploymentSettings {
    pub project_root: PathBuf,
    pub environment_file: PathBuf,
    pub values: BTreeMap<String, String>,
    pub bind_address: Ipv4Addr,
    pub trusted_edge_address: Ipv4Addr,
    pub http_port: u16,
    pub base_url: String,
    pub public_url: String,
    pub image_tag: String,
    pub postgres_address: IpAddr,
    pub postgres_policy: DatabasePolicy,
    pub runtime_dsn_file: PathBuf,
    pub schema_dsn_file: PathBuf,
    pub backup_dsn_file: PathBuf,
    pub postgres_client_image: String,
    pub postgres_client_network: String,
    /// The container with a PostgreSQL that is only for this server.
    pub postgres_container: Option<String>,
    pub staging_path: PathBuf,
    pub archive_path: PathBuf,
    pub archive_uuid: Uuid,
    pub backup_directory: PathBuf,
    /// How many scheduled backups stay there.
    pub backup_keep: usize,
    /// Where each scheduled backup is copied to, if anywhere.
    pub backup_copy_directory: Option<PathBuf>,
    pub backup_copy_keep: usize,
    pub evidence_directory: PathBuf,
    pub wait_seconds: u64,
    /// Where new versions come from.
    pub releases: ReleasesFrom,
    pub stop_timeout_seconds: u64,
}

impl DeploymentSettings {
    /// The folder where the host and the server meet, beside the settings of an installed
    /// server.
    pub fn updates(&self) -> Option<Shelf> {
        let updates = self.environment_file.parent()?.parent()?.join("updates");
        updates
            .join("shared")
            .is_dir()
            .then(|| Shelf::new(&updates))
    }

    pub fn load(project_root: &Path, environment_file: &Path) -> Result<Self> {
        let project_root = project_root
            .canonicalize()
            .map_err(|_| Error::invalid("The operator project root is unavailable."))?;
        let values = parse_environment(&read_private(environment_file, 65_536)?)?;
        Self::from_values(project_root, environment_file.to_owned(), values)
    }

    pub fn from_values(
        project_root: PathBuf,
        environment_file: PathBuf,
        values: BTreeMap<String, String>,
    ) -> Result<Self> {
        let bind_address = required_setting(&values, "MUSELENS_BIND_ADDRESS")?
            .parse::<Ipv4Addr>()
            .map_err(|_| {
                Error::invalid("The gateway bind address must be a private LAN IPv4 address.")
            })?;
        if !bind_address.is_private()
            || bind_address.is_loopback()
            || bind_address.is_link_local()
            || bind_address.is_unspecified()
        {
            return Err(Error::invalid(
                "The gateway bind address must be a private LAN IPv4 address.",
            ));
        }
        let http_port = number(&values, "MUSELENS_HTTP_PORT", 8081, 1, 65_535)? as u16;
        let base_url = format!("http://{bind_address}:{http_port}");
        let public_host = required_setting(&values, "MUSELENS_ADMIN_FQDN")?;
        let public_url = format!("https://{public_host}");
        let parsed = Url::parse(&public_url)
            .map_err(|_| Error::invalid("The public administration host is invalid."))?;
        if parsed.host_str() != Some(public_host)
            || parsed.port().is_some()
            || parsed.path() != "/"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(Error::invalid("The public administration host is invalid."));
        }
        let image_tag = setting(&values, "MUSELENS_IMAGE_TAG", "local").to_owned();
        if image_tag.is_empty()
            || image_tag.len() > 128
            || !image_tag
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "_.-".contains(character))
            || !image_tag.as_bytes()[0].is_ascii_alphanumeric()
        {
            return Err(Error::invalid("The image tag is invalid."));
        }
        let postgres_address = required_setting(&values, "MUSELENS_POSTGRES_ADDRESS")?
            .parse::<IpAddr>()
            .map_err(|_| Error::invalid("The database address is invalid."))?;
        let ca_file = required_path(&values, "MUSELENS_POSTGRES_CA_FILE")?;
        let postgres_host = required_setting(&values, "MUSELENS_POSTGRES_HOST")?;
        let postgres_policy = DatabasePolicy {
            host: postgres_host.to_owned(),
            expected_ca_path: trusted_certificate(postgres_host).into(),
            port: number(&values, "MUSELENS_POSTGRES_PORT", 5432, 1, 65_535)? as u16,
            database: required_setting(&values, "MUSELENS_POSTGRES_DATABASE")?.to_owned(),
            ca_file,
            statement_timeout_ms: number(
                &values,
                "MUSELENS_POSTGRES_STATEMENT_TIMEOUT_MS",
                120_000,
                1_000,
                600_000,
            )? as u32,
            lock_timeout_ms: number(
                &values,
                "MUSELENS_POSTGRES_LOCK_TIMEOUT_MS",
                10_000,
                100,
                60_000,
            )? as u32,
        };
        let runtime_dsn_file = required_path(&values, "MUSELENS_POSTGRES_RUNTIME_DSN_FILE")?;
        let schema_dsn_file = required_path(&values, "MUSELENS_POSTGRES_SCHEMA_DSN_FILE")?;
        let backup_dsn_file = required_path(&values, "MUSELENS_POSTGRES_BACKUP_DSN_FILE")?;
        let staging_path = required_path(&values, "MUSELENS_STAGING_HOST_PATH")?;
        let archive_path = required_path(&values, "MUSELENS_ARCHIVE_HOST_PATH")?;
        let backup_directory = required_path(&values, "MUSELENS_BACKUP_DIR")?;
        let backup_keep = number(&values, "MUSELENS_BACKUP_KEEP", 7, 1, 365)? as usize;
        daily_time(&values, "MUSELENS_BACKUP_TIME")?;
        let language = values.get(muselens_language::VARIABLE);
        if language.is_some_and(|name| Language::named(name).is_none()) {
            return Err(Error::invalid("The language is en or ko."));
        }
        let backup_copy_directory = optional_path(&values, "MUSELENS_BACKUP_COPY_DIR")?;
        let backup_copy_keep = number(&values, "MUSELENS_BACKUP_COPY_KEEP", 14, 1, 365)? as usize;
        let evidence_directory = required_path(&values, "MUSELENS_IMAGE_EVIDENCE_DIR")?;
        let postgres_client_image = setting(
            &values,
            "MUSELENS_POSTGRES_CLIENT_IMAGE",
            DEFAULT_POSTGRES_CLIENT_IMAGE,
        );
        let postgres_client_image = immutable_image_reference(postgres_client_image)?;
        immutable_image_reference(setting(&values, "MUSELENS_RUST_IMAGE", DEFAULT_RUST_IMAGE))?;
        immutable_image_reference(setting(
            &values,
            "MUSELENS_RUNTIME_IMAGE",
            DEFAULT_RUNTIME_IMAGE,
        ))?;
        immutable_image_reference(setting(
            &values,
            "MUSELENS_CADDY_IMAGE",
            DEFAULT_CADDY_IMAGE,
        ))?;
        let mut process_values = values.clone();
        process_values.insert(
            "MUSELENS_DATABASE_DSN_FILE".to_owned(),
            runtime_dsn_file.to_string_lossy().into_owned(),
        );
        process_values.insert("MUSELENS_BASE_URL".to_owned(), base_url.clone());
        process_values.insert("MUSELENS_ADMIN_PUBLIC_URL".to_owned(), public_url.clone());
        process_values.insert(
            "MUSELENS_STAGING_ROOT".to_owned(),
            staging_path.to_string_lossy().into_owned(),
        );
        process_values.insert(
            "MUSELENS_ARCHIVE_ROOT".to_owned(),
            archive_path.to_string_lossy().into_owned(),
        );
        let api = ApiProcessSettings::from_map(&process_values)?;
        let profiles = ProfileProcessSettings::from_map(&process_values)?;
        let worker = WorkerProcessSettings::from_map(&process_values)?;
        let stop_timeout_seconds = validate_stop_grace_periods(&values, &api, &profiles, &worker)?;
        let uid = number(
            &values,
            "MUSELENS_CONTAINER_UID",
            u64::from(rustix::process::geteuid().as_raw()),
            1,
            u64::from(u32::MAX),
        )?;
        let gid = number(
            &values,
            "MUSELENS_CONTAINER_GID",
            u64::from(rustix::process::getegid().as_raw()),
            1,
            u64::from(u32::MAX),
        )?;
        if uid != u64::from(rustix::process::geteuid().as_raw())
            || gid != u64::from(rustix::process::getegid().as_raw())
        {
            return Err(Error::invalid(
                "The container identity must match the private-storage owner.",
            ));
        }
        Ok(Self {
            project_root,
            environment_file,
            bind_address,
            trusted_edge_address: trusted_edge_address(&values)?,
            http_port,
            base_url,
            public_url,
            image_tag,
            postgres_address,
            postgres_policy,
            runtime_dsn_file,
            schema_dsn_file,
            backup_dsn_file,
            postgres_client_image,
            postgres_client_network: client_network(&values)?,
            postgres_container: values
                .get("MUSELENS_POSTGRES_CONTAINER")
                .filter(|name| !name.is_empty())
                .cloned(),
            staging_path,
            archive_path,
            archive_uuid: worker.archive_uuid,
            backup_directory,
            backup_keep,
            backup_copy_directory,
            backup_copy_keep,
            evidence_directory,
            releases: releases_from(&values)?,
            wait_seconds: number(&values, "MUSELENS_DEPLOY_WAIT_SECONDS", 180, 30, 900)?,
            stop_timeout_seconds,
            values,
        })
    }

    pub fn database(&self, role: DatabaseRole) -> Result<ProtectedDatabaseConfig> {
        let path = match role {
            DatabaseRole::Runtime => &self.runtime_dsn_file,
            DatabaseRole::Schema => &self.schema_dsn_file,
            DatabaseRole::Backup => &self.backup_dsn_file,
        };
        ProtectedDatabaseConfig::from_secret_file(path, self.postgres_policy.clone(), role)
    }
}

#[cfg(test)]
mod tests;
