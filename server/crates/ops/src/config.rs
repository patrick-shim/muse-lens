//! Strict operator settings with no shell evaluation and no inline credentials.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

use muselens_core::{
    Error, Result,
    settings::{
        ApiProcessSettings, ProfileProcessSettings, WorkerProcessSettings, missing,
        trusted_certificate,
    },
};
use muselens_postgres::connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig};
use muselens_release::Shelf;
use url::Url;
use uuid::Uuid;

use crate::filesystem::read_private;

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
    "MUSELENS_SESSION_HOURS",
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
    "MUSELENS_BACKUP_COPY_DIR",
    "MUSELENS_BACKUP_COPY_KEEP",
    "MUSELENS_IMAGE_EVIDENCE_DIR",
    "MUSELENS_POSTGRES_CLIENT_IMAGE",
    "MUSELENS_POSTGRES_CLIENT_NETWORK",
    "MUSELENS_DEPLOY_WAIT_SECONDS",
    "MUSELENS_CONTAINER_UID",
    "MUSELENS_CONTAINER_GID",
    "MUSELENS_GATEWAY_UID",
    "MUSELENS_GATEWAY_GID",
    "MUSELENS_RUST_IMAGE",
    "MUSELENS_RUNTIME_IMAGE",
    "MUSELENS_CADDY_IMAGE",
    "MUSELENS_RELEASES_ADDRESS",
];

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
    pub releases_address: String,
    pub stop_timeout_seconds: u64,
}

pub fn parse_environment(payload: &[u8]) -> Result<BTreeMap<String, String>> {
    let text = std::str::from_utf8(payload)
        .map_err(|_| Error::invalid("The operator environment must contain UTF-8 text."))?;
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            Error::invalid("The operator environment must use literal KEY=VALUE lines.")
        })?;
        if !ENVIRONMENT_KEYS.contains(&key)
            || value.contains(['$', '`', '\0', '\r', '\n'])
            || value.len() > 4096
            || values.insert(key.to_owned(), value.to_owned()).is_some()
        {
            return Err(Error::invalid(
                "The operator environment contains an unsupported, repeated or unsafe setting.",
            ));
        }
    }
    Ok(values)
}

fn setting<'a>(map: &'a BTreeMap<String, String>, key: &str, default: &'a str) -> &'a str {
    map.get(key).map_or(default, String::as_str)
}
fn required_setting<'a>(map: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str> {
    map.get(key)
        .filter(|value| !value.is_empty())
        .map(String::as_str)
        .ok_or_else(|| missing(key))
}
fn required_path(map: &BTreeMap<String, String>, key: &str) -> Result<PathBuf> {
    let value = required_setting(map, key)?;
    let path = PathBuf::from(value);
    if !path.is_absolute()
        || value.contains([':', '\0', '\n', '\r'])
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Error::invalid(
            "An operator path must be absolute and safe for container mounting.",
        ));
    }
    Ok(path)
}
/// An empty value is one that was not given.
fn optional_path(map: &BTreeMap<String, String>, key: &str) -> Result<Option<PathBuf>> {
    match setting(map, key, "") {
        "" => Ok(None),
        _ => required_path(map, key).map(Some),
    }
}
fn number(
    map: &BTreeMap<String, String>,
    key: &str,
    default: u64,
    minimum: u64,
    maximum: u64,
) -> Result<u64> {
    let parsed = setting(map, key, "")
        .parse::<u64>()
        .or_else(|_| {
            if !map.contains_key(key) {
                Ok(default)
            } else {
                Err(())
            }
        })
        .map_err(|_| Error::invalid("An operator numeric setting is invalid."))?;
    if !(minimum..=maximum).contains(&parsed) {
        return Err(Error::invalid(
            "An operator numeric setting exceeds its bounds.",
        ));
    }
    Ok(parsed)
}

/// The key of the repository goes there, so it has to be one plain https address.
fn releases_address(values: &BTreeMap<String, String>) -> Result<String> {
    let Some(address) = values.get("MUSELENS_RELEASES_ADDRESS") else {
        return Ok(crate::update::releases_address());
    };
    let url = Url::parse(address).ok().filter(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().len() > 1
            && !url.path().ends_with('/')
            && url.as_str() == address
    });
    url.map(String::from)
        .ok_or_else(|| Error::invalid("The address of the releases is invalid."))
}

fn client_network(values: &BTreeMap<String, String>) -> Result<String> {
    let network = setting(values, "MUSELENS_POSTGRES_CLIENT_NETWORK", "bridge");
    if network.is_empty()
        || network.len() > 128
        || matches!(network, "host" | "none" | "container")
        || !network.as_bytes()[0].is_ascii_alphanumeric()
        || !network
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
    {
        return Err(Error::invalid(
            "The PostgreSQL client must use a safe named Docker network.",
        ));
    }
    Ok(network.to_owned())
}

fn immutable_image_reference(raw: &str) -> Result<String> {
    let (repository_and_tag, digest) = raw.split_once("@sha256:").ok_or_else(|| {
        Error::invalid("An external container image must use a tag and immutable SHA-256 digest.")
    })?;
    let tagged_name = repository_and_tag.rsplit('/').next().unwrap_or_default();
    let valid_tag = tagged_name
        .split_once(':')
        .is_some_and(|(name, tag)| !name.is_empty() && !tag.is_empty());
    if raw.len() > 320
        || raw.starts_with('-')
        || raw.starts_with('/')
        || repository_and_tag.contains('@')
        || !valid_tag
        || !repository_and_tag.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b':')
        })
        || !lower_hex_digest(digest)
    {
        return Err(Error::invalid(
            "An external container image must use a safe tag and immutable SHA-256 digest.",
        ));
    }
    Ok(raw.to_owned())
}

fn lower_hex_digest(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn trusted_edge_address(values: &BTreeMap<String, String>) -> Result<Ipv4Addr> {
    let address = required_setting(values, "MUSELENS_TRUSTED_EDGE_ADDRESS")?
        .parse::<Ipv4Addr>()
        .map_err(|_| {
            Error::invalid("The trusted edge address must be one private IPv4 address.")
        })?;
    if !address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_multicast()
    {
        return Err(Error::invalid(
            "The trusted edge address must be a private LAN IPv4 unicast address.",
        ));
    }
    Ok(address)
}

fn compose_duration_seconds(
    values: &BTreeMap<String, String>,
    key: &str,
    default: &str,
) -> Result<u64> {
    let raw = setting(values, key, default);
    let (number, multiplier) = raw
        .strip_suffix('s')
        .map(|value| (value, 1_u64))
        .or_else(|| raw.strip_suffix('m').map(|value| (value, 60_u64)))
        .ok_or_else(|| {
            Error::invalid("A service stop grace period must use whole seconds or minutes.")
        })?;
    if number.is_empty() || number.len() > 4 || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::invalid(
            "A service stop grace period must use whole seconds or minutes.",
        ));
    }
    let seconds = number
        .parse::<u64>()
        .ok()
        .and_then(|value| value.checked_mul(multiplier))
        .ok_or_else(|| Error::invalid("A service stop grace period is invalid."))?;
    if !(1..=3_600).contains(&seconds) {
        return Err(Error::invalid(
            "A service stop grace period exceeds its bounds.",
        ));
    }
    Ok(seconds)
}

fn validate_stop_grace_periods(
    values: &BTreeMap<String, String>,
    api: &ApiProcessSettings,
    profiles: &ProfileProcessSettings,
    worker: &WorkerProcessSettings,
) -> Result<u64> {
    let service = compose_duration_seconds(values, "MUSELENS_SERVICE_STOP_GRACE_PERIOD", "2m")?;
    let api_grace = compose_duration_seconds(values, "MUSELENS_API_STOP_GRACE_PERIOD", "12m")?;
    let worker_grace =
        compose_duration_seconds(values, "MUSELENS_WORKER_STOP_GRACE_PERIOD", "10m")?;
    let gateway = compose_duration_seconds(values, "MUSELENS_GATEWAY_STOP_GRACE_PERIOD", "13m")?;
    if service <= u64::from(profiles.request_timeout_seconds)
        || api_grace <= u64::from(api.upload_timeout_seconds)
        || worker_grace <= u64::from(worker.lease_seconds)
        || gateway <= api_grace.max(service)
    {
        return Err(Error::invalid(
            "Service stop grace periods must exceed the work deadlines they protect.",
        ));
    }
    service
        .checked_add(api_grace)
        .and_then(|value| value.checked_add(worker_grace))
        .and_then(|value| value.checked_add(gateway))
        .and_then(|value| value.checked_add(60))
        .ok_or_else(|| Error::invalid("The combined service stop grace period is invalid."))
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
            staging_path,
            archive_path,
            archive_uuid: worker.archive_uuid,
            backup_directory,
            backup_keep,
            backup_copy_directory,
            backup_copy_keep,
            evidence_directory,
            releases_address: releases_address(&values)?,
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
mod tests {
    use super::*;
    #[test]
    fn postgres_clients_accept_only_explicit_named_networks() {
        assert_eq!(client_network(&BTreeMap::new()).unwrap(), "bridge");
        for network in ["muselens-test-24d13333", "muselens_database"] {
            assert_eq!(
                client_network(&BTreeMap::from([(
                    "MUSELENS_POSTGRES_CLIENT_NETWORK".to_owned(),
                    network.to_owned()
                )]))
                .unwrap(),
                network
            );
        }
        for network in [
            "",
            "host",
            "none",
            "container",
            "container:target",
            "--privileged",
            "unsafe network",
            "../socket",
        ] {
            assert!(
                client_network(&BTreeMap::from([(
                    "MUSELENS_POSTGRES_CLIENT_NETWORK".to_owned(),
                    network.to_owned()
                )]))
                .is_err()
            );
        }
    }
    #[test]
    fn environment_rejects_ambiguous_or_unsafe_input_without_echo() {
        for payload in [
            b"MUSELENS_IMAGE_TAG=first\nMUSELENS_IMAGE_TAG=second".as_slice(),
            b"PASSWORD=private-marker",
            b"MUSELENS_IMAGE_TAG=$(private-marker)",
            b"MUSELENS_IMAGE_TAG=`private-marker`",
        ] {
            let error = parse_environment(payload).unwrap_err().to_string();
            assert!(!error.contains("private-marker"));
        }
    }

    #[test]
    fn releases_come_from_one_plain_https_address() {
        let read = |address: &str| {
            releases_address(&BTreeMap::from([(
                "MUSELENS_RELEASES_ADDRESS".to_owned(),
                address.to_owned(),
            )]))
        };
        let own = releases_address(&BTreeMap::new()).unwrap();
        assert!(own.ends_with(muselens_core::PRODUCT_REPOSITORY));
        assert_eq!(read(&own).unwrap(), own);
        let other = "https://git.example.com:8443/api/v3/repos/someone/photos";
        assert_eq!(read(other).unwrap(), other);
        for address in [
            "",
            "http://git.example.com/repos/someone/photos",
            "https://git.example.com",
            "https://git.example.com/repos/someone/photos/",
            "https://git.example.com/repos/../photos",
            "https://name:secret@git.example.com/repos/someone/photos",
            "https://git.example.com/repos/someone/photos?token=secret",
            "https://git.example.com/repos/someone/photos#part",
            "someone/photos",
        ] {
            let problem = read(address).unwrap_err().to_string();
            assert!(!problem.contains("secret"), "{address}");
        }
    }

    #[test]
    fn trusted_edge_accepts_one_unicast_ip_only() {
        assert!(
            trusted_edge_address(&BTreeMap::new())
                .unwrap_err()
                .to_string()
                .contains("MUSELENS_TRUSTED_EDGE_ADDRESS")
        );
        for address in ["192.168.80.26", "172.16.4.9", "192.168.1.2"] {
            assert_eq!(
                trusted_edge_address(&BTreeMap::from([(
                    "MUSELENS_TRUSTED_EDGE_ADDRESS".to_owned(),
                    address.to_owned()
                )]))
                .unwrap(),
                address.parse::<Ipv4Addr>().unwrap()
            );
        }
        for address in [
            "",
            "edge.internal",
            "192.168.80.0/24",
            "192.168.80.25,192.168.80.26",
            "0.0.0.0",
            "127.0.0.1",
            "169.254.10.2",
            "224.0.0.1",
            "255.255.255.255",
            "1.1.1.1",
            "2001:db8::25",
        ] {
            assert!(
                trusted_edge_address(&BTreeMap::from([(
                    "MUSELENS_TRUSTED_EDGE_ADDRESS".to_owned(),
                    address.to_owned()
                )]))
                .is_err()
            );
        }
    }

    #[test]
    fn stop_grace_periods_are_bounded_compose_durations() {
        for (value, expected) in [("1s", 1), ("120s", 120), ("2m", 120), ("60m", 3_600)] {
            assert_eq!(
                compose_duration_seconds(
                    &BTreeMap::from([("TEST".to_owned(), value.to_owned())]),
                    "TEST",
                    "1s"
                )
                .unwrap(),
                expected
            );
        }
        for value in ["", "0s", "1", "1h", "1.5m", " 2m", "61m", "3601s"] {
            assert!(
                compose_duration_seconds(
                    &BTreeMap::from([("TEST".to_owned(), value.to_owned())]),
                    "TEST",
                    "1s"
                )
                .is_err()
            );
        }
    }

    #[test]
    fn external_images_require_a_tag_and_exact_sha256_digest() {
        assert_eq!(
            immutable_image_reference(DEFAULT_RUST_IMAGE).unwrap(),
            DEFAULT_RUST_IMAGE
        );
        for image in [
            "rust:1.90.0-slim-trixie",
            "rust@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "rust:latest@sha256:short",
            "rust:latest@sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "--privileged:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "rust:latest @sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(immutable_image_reference(image).is_err(), "{image}");
        }
    }
}
