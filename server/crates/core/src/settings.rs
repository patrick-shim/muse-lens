//! Pure process configuration. Callers provide environment data; this module performs no IO.

use std::{
    collections::BTreeMap,
    net::IpAddr,
    path::{Component, PathBuf},
};

use url::Url;
use uuid::Uuid;

use crate::{Error, Result};

const MAX_UPLOAD_BYTES: u64 = 52_428_800;
const MAX_JSON_BYTES: u64 = 1_048_576;

fn value<'a>(values: &'a BTreeMap<String, String>, key: &str, default: &'a str) -> &'a str {
    values.get(key).map_or(default, String::as_str)
}

/// Names the setting, which holds no secret, so its owner knows what to add.
pub fn missing(key: &str) -> Error {
    Error::invalid(&format!("The setting {key} is missing."))
}
/// Where the container sees the certificate authority of a database computer. The protected
/// credentials name the same path.
pub fn trusted_certificate(host: &str) -> String {
    format!("/run/trust/{host}.crt")
}

fn required<'a>(values: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str> {
    values
        .get(key)
        .filter(|value| !value.is_empty())
        .map(String::as_str)
        .ok_or_else(|| missing(key))
}

fn integer(
    values: &BTreeMap<String, String>,
    key: &str,
    default: u64,
    minimum: u64,
    maximum: u64,
) -> Result<u64> {
    let parsed = values
        .get(key)
        .map_or(Ok(default), |value| value.parse::<u64>())
        .map_err(|_| Error::invalid("A process configuration integer is invalid."))?;
    if !(minimum..=maximum).contains(&parsed) {
        return Err(Error::invalid(
            "A process configuration integer exceeds its bounds.",
        ));
    }
    Ok(parsed)
}

/// The folder shared with the updater on the host, where one is set up.
fn updates(values: &BTreeMap<String, String>) -> Result<Option<PathBuf>> {
    const KEY: &str = "MUSELENS_UPDATES_DIR";
    values
        .contains_key(KEY)
        .then(|| path(values, KEY, None))
        .transpose()
}

/// Where the services keep their log files, when they keep any.
pub fn logs_folder(values: &BTreeMap<String, String>) -> Result<Option<PathBuf>> {
    const KEY: &str = "MUSELENS_LOGS_DIR";
    values
        .contains_key(KEY)
        .then(|| path(values, KEY, None))
        .transpose()
}

/// Somebody saw lines of this server in the central log, and they still take that road. Nothing
/// here can see it: the journal takes them, and what the host does with them is its own matter.
pub fn logs_arrive(values: &BTreeMap<String, String>) -> bool {
    let is = |key: &str, wanted: &str| values.get(key).is_some_and(|value| value == wanted);
    is("MUSELENS_LOG_DRIVER", "journald") && is("MUSELENS_LOGS_ARRIVE", "yes")
}

fn path(values: &BTreeMap<String, String>, key: &str, default: Option<&str>) -> Result<PathBuf> {
    let raw = match default {
        Some(default) => value(values, key, default),
        None => required(values, key)?,
    };
    let result = PathBuf::from(raw);
    if !result.is_absolute()
        || result
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        || raw.contains(['\0', '\n', '\r'])
    {
        return Err(Error::invalid(
            "A process configuration path is not absolute and canonical.",
        ));
    }
    Ok(result)
}

fn origin(values: &BTreeMap<String, String>, key: &str, scheme: &str) -> Result<String> {
    let raw = required(values, key)?;
    let parsed = Url::parse(raw).map_err(|_| Error::invalid("A process origin is invalid."))?;
    if parsed.scheme() != scheme
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path() != "/"
        || raw.ends_with('/')
    {
        return Err(Error::invalid(
            "A process origin must have the required scheme and no path or credentials.",
        ));
    }
    Ok(raw.to_owned())
}

fn listener(values: &BTreeMap<String, String>) -> Result<(String, u16)> {
    let address = value(values, "MUSELENS_LISTEN_ADDRESS", "0.0.0.0");
    address
        .parse::<IpAddr>()
        .map_err(|_| Error::invalid("The process listen address is invalid."))?;
    let port = integer(values, "MUSELENS_LISTEN_PORT", 8000, 1, 65_535)? as u16;
    Ok((address.to_owned(), port))
}

fn log_level(values: &BTreeMap<String, String>) -> Result<String> {
    let level = value(values, "MUSELENS_LOG_LEVEL", "info");
    if !matches!(level, "trace" | "debug" | "info" | "warn" | "error") {
        return Err(Error::invalid("The process log level is invalid."));
    }
    Ok(level.to_owned())
}

#[derive(Clone, Debug)]
pub struct DatabaseProcessSettings {
    pub dsn_file: PathBuf,
    pub ca_file: PathBuf,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub statement_timeout_ms: u32,
    pub lock_timeout_ms: u32,
}

impl DatabaseProcessSettings {
    pub fn from_map(values: &BTreeMap<String, String>) -> Result<Self> {
        let host = required(values, "MUSELENS_POSTGRES_HOST")?;
        let database = required(values, "MUSELENS_POSTGRES_DATABASE")?;
        if host.is_empty()
            || host.len() > 253
            || !host.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
            })
            || database.is_empty()
            || database.len() > 63
            || !database.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            })
        {
            return Err(Error::invalid(
                "A database process hostname or database name is invalid.",
            ));
        }
        Ok(Self {
            dsn_file: path(values, "MUSELENS_DATABASE_DSN_FILE", None)?,
            ca_file: path(
                values,
                "MUSELENS_POSTGRES_CA_FILE",
                Some(&trusted_certificate(host)),
            )?,
            host: host.to_owned(),
            port: integer(values, "MUSELENS_POSTGRES_PORT", 5432, 1, 65_535)? as u16,
            database: database.to_owned(),
            statement_timeout_ms: integer(
                values,
                "MUSELENS_POSTGRES_STATEMENT_TIMEOUT_MS",
                120_000,
                1_000,
                600_000,
            )? as u32,
            lock_timeout_ms: integer(
                values,
                "MUSELENS_POSTGRES_LOCK_TIMEOUT_MS",
                10_000,
                100,
                60_000,
            )? as u32,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ApiProcessSettings {
    pub database: DatabaseProcessSettings,
    pub token_derivation_secret_file: PathBuf,
    pub bind_address: String,
    pub port: u16,
    pub base_url: String,
    pub staging_root: PathBuf,
    pub max_upload_bytes: u64,
    pub max_json_bytes: usize,
    pub lease_seconds: u32,
    pub protocol_version: u32,
    pub log_level: String,
    /// `logs_arrive`, which the apps hear.
    pub logs_arrive: bool,
    pub request_timeout_seconds: u32,
    pub upload_timeout_seconds: u32,
    pub updates: Option<PathBuf>,
    /// The photos that this process may read. Without it no app gets one.
    pub archive: Option<ArchiveSettings>,
}

/// Where the photo archive is mounted, and which one it has to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveSettings {
    pub root: PathBuf,
    pub uuid: Uuid,
}
impl ArchiveSettings {
    fn from_map(values: &BTreeMap<String, String>) -> Result<Self> {
        let text = required(values, "MUSELENS_ARCHIVE_UUID")?;
        let uuid = Uuid::parse_str(text)
            .map_err(|_| Error::invalid("The archive identity is invalid."))?;
        if uuid.is_nil() || uuid.to_string() != text {
            return Err(Error::invalid(
                "The archive identity must be a nonzero canonical UUID.",
            ));
        }
        Ok(Self {
            root: path(values, "MUSELENS_ARCHIVE_ROOT", Some("/archive"))?,
            uuid,
        })
    }
}

fn staging_root(values: &BTreeMap<String, String>) -> Result<PathBuf> {
    path(
        values,
        "MUSELENS_STAGING_ROOT",
        Some("/var/lib/muselens/staging"),
    )
}

impl ApiProcessSettings {
    pub fn from_map(values: &BTreeMap<String, String>) -> Result<Self> {
        let database = DatabaseProcessSettings::from_map(values)?;
        let (bind_address, port) = listener(values)?;
        Ok(Self {
            database,
            bind_address,
            port,
            token_derivation_secret_file: path(
                values,
                "MUSELENS_TOKEN_DERIVATION_SECRET_FILE",
                None,
            )?,
            base_url: origin(values, "MUSELENS_BASE_URL", "http")?,
            staging_root: staging_root(values)?,
            max_upload_bytes: integer(
                values,
                "MUSELENS_MAX_UPLOAD_BYTES",
                MAX_UPLOAD_BYTES,
                1,
                MAX_UPLOAD_BYTES,
            )?,
            max_json_bytes: integer(
                values,
                "MUSELENS_MAX_JSON_BYTES",
                MAX_JSON_BYTES,
                1,
                MAX_JSON_BYTES,
            )? as usize,
            lease_seconds: integer(values, "MUSELENS_LEASE_SECONDS", 120, 30, 900)? as u32,
            protocol_version: 1,
            log_level: log_level(values)?,
            logs_arrive: logs_arrive(values),
            request_timeout_seconds: integer(
                values,
                "MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS",
                110,
                5,
                300,
            )? as u32,
            upload_timeout_seconds: integer(
                values,
                "MUSELENS_HTTP_UPLOAD_TIMEOUT_SECONDS",
                660,
                30,
                900,
            )? as u32,
            updates: updates(values)?,
            archive: values
                .contains_key("MUSELENS_ARCHIVE_UUID")
                .then(|| ArchiveSettings::from_map(values))
                .transpose()?,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ProfileProcessSettings {
    pub database: DatabaseProcessSettings,
    pub admin_password_file: PathBuf,
    pub session_secret_file: PathBuf,
    pub admin_username: String,
    pub base_url: String,
    pub admin_public_url: String,
    pub bind_address: String,
    pub port: u16,
    pub session_hours: u32,
    pub remember_session_days: u32,
    pub max_json_bytes: usize,
    pub log_level: String,
    pub request_timeout_seconds: u32,
    pub login_attempt_limit: u32,
    pub login_window_seconds: u32,
    pub login_block_seconds: u32,
    pub updates: Option<PathBuf>,
    /// Where photos wait for the archive. It may be missing: only its disk is looked at.
    pub staging_root: PathBuf,
    /// The archive itself, for the same reason.
    pub archive_root: Option<PathBuf>,
    /// `None`: the gallery shows no pictures.
    pub archive: Option<ArchiveSettings>,
    /// Where small copies of the photos are kept to be looked at, and how much the large ones
    /// of them may take.
    pub thumbnails: PathBuf,
    pub thumbnails_limit: u64,
}

impl ProfileProcessSettings {
    pub fn from_map(values: &BTreeMap<String, String>) -> Result<Self> {
        let database = DatabaseProcessSettings::from_map(values)?;
        let (bind_address, port) = listener(values)?;
        let admin_username = required(values, "MUSELENS_ADMIN_USERNAME")?;
        if admin_username.trim() != admin_username
            || admin_username.is_empty()
            || admin_username.len() > 128
            || admin_username.chars().any(char::is_control)
        {
            return Err(Error::invalid("The administration username is invalid."));
        }
        Ok(Self {
            database,
            bind_address,
            port,
            admin_password_file: path(values, "MUSELENS_ADMIN_PASSWORD_FILE", None)?,
            session_secret_file: path(values, "MUSELENS_SESSION_SECRET_FILE", None)?,
            admin_username: admin_username.to_owned(),
            archive: values
                .contains_key("MUSELENS_ARCHIVE_UUID")
                .then(|| ArchiveSettings::from_map(values))
                .transpose()?,
            // Beside the staged photos: a folder that every installed server already keeps.
            thumbnails: match values.get("MUSELENS_THUMBNAILS_DIR") {
                Some(_) => path(values, "MUSELENS_THUMBNAILS_DIR", None)?,
                None => staging_root(values)?.join("thumbnails"),
            },
            thumbnails_limit: integer(values, "MUSELENS_THUMBNAILS_MAX_GB", 20, 1, 10_000)?
                * 1024
                * 1024
                * 1024,
            staging_root: staging_root(values)?,
            archive_root: values
                .contains_key("MUSELENS_ARCHIVE_ROOT")
                .then(|| path(values, "MUSELENS_ARCHIVE_ROOT", None))
                .transpose()?,
            updates: updates(values)?,
            base_url: origin(values, "MUSELENS_BASE_URL", "http")?,
            admin_public_url: origin(values, "MUSELENS_ADMIN_PUBLIC_URL", "https")?,
            session_hours: integer(values, "MUSELENS_SESSION_HOURS", 12, 1, 168)? as u32,
            log_level: log_level(values)?,
            request_timeout_seconds: integer(
                values,
                "MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS",
                110,
                5,
                300,
            )? as u32,
            login_attempt_limit: integer(values, "MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT", 5, 2, 100)?
                as u32,
            login_window_seconds: integer(
                values,
                "MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS",
                300,
                10,
                3_600,
            )? as u32,
            login_block_seconds: integer(
                values,
                "MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS",
                900,
                10,
                86_400,
            )? as u32,
            remember_session_days: integer(values, "MUSELENS_REMEMBER_SESSION_DAYS", 30, 1, 90)?
                as u32,
            max_json_bytes: integer(
                values,
                "MUSELENS_MAX_JSON_BYTES",
                MAX_JSON_BYTES,
                1,
                MAX_JSON_BYTES,
            )? as usize,
        })
    }
}

#[derive(Clone, Debug)]
pub struct WorkerProcessSettings {
    pub database: DatabaseProcessSettings,
    pub staging_root: PathBuf,
    pub archive_root: PathBuf,
    pub archive_uuid: Uuid,
    pub worker_name: String,
    pub lease_seconds: u32,
    pub poll_seconds: u32,
    pub max_attempts: u32,
    pub max_upload_bytes: u64,
    pub log_level: String,
    pub binding_check_seconds: u32,
    pub retry_max_seconds: u32,
}

impl WorkerProcessSettings {
    pub fn from_map(values: &BTreeMap<String, String>) -> Result<Self> {
        let database = DatabaseProcessSettings::from_map(values)?;
        let archive = ArchiveSettings::from_map(values)?;
        let worker_name = value(values, "MUSELENS_WORKER_NAME", "archive-worker-1");
        if worker_name.trim() != worker_name
            || worker_name.is_empty()
            || worker_name.len() > 128
            || worker_name.chars().any(char::is_control)
        {
            return Err(Error::invalid("The worker name is invalid."));
        }
        Ok(Self {
            database,
            archive_uuid: archive.uuid,
            staging_root: path(
                values,
                "MUSELENS_STAGING_ROOT",
                Some("/var/lib/muselens/staging"),
            )?,
            archive_root: archive.root,
            worker_name: worker_name.to_owned(),
            lease_seconds: integer(values, "MUSELENS_WORKER_LEASE_SECONDS", 300, 30, 3600)? as u32,
            poll_seconds: integer(values, "MUSELENS_WORKER_POLL_SECONDS", 2, 1, 60)? as u32,
            max_attempts: integer(values, "MUSELENS_WORKER_MAX_ATTEMPTS", 3, 1, 20)? as u32,
            max_upload_bytes: integer(
                values,
                "MUSELENS_MAX_UPLOAD_BYTES",
                MAX_UPLOAD_BYTES,
                1,
                MAX_UPLOAD_BYTES,
            )?,
            log_level: log_level(values)?,
            binding_check_seconds: integer(
                values,
                "MUSELENS_WORKER_BINDING_CHECK_SECONDS",
                60,
                10,
                3_600,
            )? as u32,
            retry_max_seconds: integer(values, "MUSELENS_WORKER_RETRY_MAX_SECONDS", 60, 2, 600)?
                as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> BTreeMap<String, String> {
        [
            ("MUSELENS_POSTGRES_HOST", "postgres"),
            ("MUSELENS_POSTGRES_DATABASE", "muselens_test"),
            ("MUSELENS_BASE_URL", "http://192.168.0.10:8081"),
            ("MUSELENS_ADMIN_PUBLIC_URL", "https://photos.example.com"),
            ("MUSELENS_ADMIN_USERNAME", "admin"),
            ("MUSELENS_DATABASE_DSN_FILE", "/secrets/database"),
            ("MUSELENS_TOKEN_DERIVATION_SECRET_FILE", "/secrets/token"),
            ("MUSELENS_ADMIN_PASSWORD_FILE", "/secrets/admin"),
            ("MUSELENS_SESSION_SECRET_FILE", "/secrets/session"),
            (
                "MUSELENS_ARCHIVE_UUID",
                "00000000-0000-0000-0000-000000000001",
            ),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
    }

    #[test]
    fn logs_arrive_only_when_somebody_said_so_and_they_take_that_road() {
        for (driver, arrive, known) in [
            ("journald", "yes", true),
            ("journald", "no", false),
            ("journald", "", false),
            ("local", "yes", false),
        ] {
            let mut map = values();
            assert!(!logs_arrive(&map));
            map.insert("MUSELENS_LOG_DRIVER".into(), driver.into());
            map.insert("MUSELENS_LOGS_ARRIVE".into(), arrive.into());
            let api = ApiProcessSettings::from_map(&map).unwrap();
            assert_eq!(api.logs_arrive, known, "{driver} {arrive}");
        }
    }

    #[test]
    fn roles_share_bounds_without_reading_secrets() {
        let map = values();
        assert_eq!(
            ApiProcessSettings::from_map(&map).unwrap().max_upload_bytes,
            MAX_UPLOAD_BYTES
        );
        assert_eq!(
            ProfileProcessSettings::from_map(&map)
                .unwrap()
                .remember_session_days,
            30
        );
        assert_eq!(
            WorkerProcessSettings::from_map(&map).unwrap().worker_name,
            "archive-worker-1"
        );
    }

    #[test]
    fn a_setting_without_a_safe_default_is_named_when_it_is_missing() {
        for key in [
            "MUSELENS_POSTGRES_HOST",
            "MUSELENS_POSTGRES_DATABASE",
            "MUSELENS_BASE_URL",
            "MUSELENS_ADMIN_PUBLIC_URL",
            "MUSELENS_ADMIN_USERNAME",
        ] {
            let mut map = values();
            map.remove(key);
            let failure = ProfileProcessSettings::from_map(&map).unwrap_err();
            assert!(failure.to_string().contains(key));
        }
    }

    #[test]
    fn the_certificate_follows_the_database_computer() {
        let read = |map: &BTreeMap<String, String>| {
            DatabaseProcessSettings::from_map(map).unwrap().ca_file
        };
        let mut map = values();
        assert_eq!(read(&map), PathBuf::from("/run/trust/postgres.crt"));
        map.insert(
            "MUSELENS_POSTGRES_CA_FILE".to_owned(),
            "/run/trust/other.crt".to_owned(),
        );
        assert_eq!(read(&map), PathBuf::from("/run/trust/other.crt"));
    }

    #[test]
    fn invalid_values_are_bounded_and_redacted() {
        for (key, secret) in [
            ("MUSELENS_LEASE_SECONDS", "private-marker"),
            (
                "MUSELENS_BASE_URL",
                "http://user:private-marker@example.com",
            ),
            ("MUSELENS_DATABASE_DSN_FILE", "/safe/../private-marker"),
        ] {
            let mut map = values();
            map.insert(key.to_owned(), secret.to_owned());
            let failure = ApiProcessSettings::from_map(&map).unwrap_err().to_string();
            assert!(!failure.contains("private-marker"));
        }
    }

    #[test]
    fn trailing_paths_and_unknown_origin_schemes_are_rejected() {
        for raw in [
            "https://192.168.0.10:8081",
            "http://192.168.0.10:8081/",
            "http://192.168.0.10:8081/a",
        ] {
            let mut map = values();
            map.insert("MUSELENS_BASE_URL".to_owned(), raw.to_owned());
            assert!(ApiProcessSettings::from_map(&map).is_err());
        }
    }

    #[test]
    fn browser_lease_bounds_match_the_repository_contract() {
        for seconds in [30, 900] {
            let mut map = values();
            map.insert("MUSELENS_LEASE_SECONDS".to_owned(), seconds.to_string());
            assert_eq!(
                ApiProcessSettings::from_map(&map).unwrap().lease_seconds,
                seconds
            );
        }
        for seconds in [29, 901, 3600] {
            let mut map = values();
            map.insert("MUSELENS_LEASE_SECONDS".to_owned(), seconds.to_string());
            assert!(ApiProcessSettings::from_map(&map).is_err());
        }
    }

    #[test]
    fn database_endpoint_is_one_shared_value_across_roles() {
        let mut map = values();
        map.insert(
            "MUSELENS_POSTGRES_HOST".to_owned(),
            "postgres-test".to_owned(),
        );
        map.insert("MUSELENS_POSTGRES_PORT".to_owned(), "5544".to_owned());
        map.insert(
            "MUSELENS_POSTGRES_DATABASE".to_owned(),
            "muselens_test".to_owned(),
        );
        let api = ApiProcessSettings::from_map(&map).unwrap();
        let profiles = ProfileProcessSettings::from_map(&map).unwrap();
        let worker = WorkerProcessSettings::from_map(&map).unwrap();
        for database in [&api.database, &profiles.database, &worker.database] {
            assert_eq!(database.host, "postgres-test");
            assert_eq!(database.port, 5544);
            assert_eq!(database.database, "muselens_test");
        }
    }

    #[test]
    fn operational_deadlines_and_worker_retry_controls_are_bounded() {
        let defaults = values();
        let api = ApiProcessSettings::from_map(&defaults).unwrap();
        let profiles = ProfileProcessSettings::from_map(&defaults).unwrap();
        let worker = WorkerProcessSettings::from_map(&defaults).unwrap();
        assert_eq!(api.database.statement_timeout_ms, 120_000);
        assert_eq!(api.database.lock_timeout_ms, 10_000);
        assert_eq!(api.request_timeout_seconds, 110);
        assert_eq!(api.upload_timeout_seconds, 660);
        assert_eq!(profiles.request_timeout_seconds, 110);
        assert_eq!(profiles.login_attempt_limit, 5);
        assert_eq!(profiles.login_window_seconds, 300);
        assert_eq!(profiles.login_block_seconds, 900);
        assert_eq!(worker.binding_check_seconds, 60);
        assert_eq!(worker.retry_max_seconds, 60);

        for (key, invalid) in [
            ("MUSELENS_POSTGRES_STATEMENT_TIMEOUT_MS", "999"),
            ("MUSELENS_POSTGRES_LOCK_TIMEOUT_MS", "60001"),
            ("MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS", "4"),
            ("MUSELENS_HTTP_UPLOAD_TIMEOUT_SECONDS", "901"),
            ("MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT", "1"),
            ("MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS", "9"),
            ("MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS", "86401"),
            ("MUSELENS_WORKER_BINDING_CHECK_SECONDS", "9"),
            ("MUSELENS_WORKER_RETRY_MAX_SECONDS", "601"),
        ] {
            let mut map = values();
            map.insert(key.to_owned(), invalid.to_owned());
            let rejected = match key {
                "MUSELENS_WORKER_BINDING_CHECK_SECONDS" | "MUSELENS_WORKER_RETRY_MAX_SECONDS" => {
                    WorkerProcessSettings::from_map(&map).is_err()
                }
                "MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS" => {
                    ApiProcessSettings::from_map(&map).is_err()
                        && ProfileProcessSettings::from_map(&map).is_err()
                }
                "MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT"
                | "MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS"
                | "MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS" => {
                    ProfileProcessSettings::from_map(&map).is_err()
                }
                _ => ApiProcessSettings::from_map(&map).is_err(),
            };
            assert!(rejected, "{key} must reject an out-of-range value");
        }
    }
}
