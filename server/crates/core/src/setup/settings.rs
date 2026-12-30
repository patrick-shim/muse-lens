//! Pure process configuration. Callers provide environment data; this module performs no IO.

use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    path::{Component, PathBuf},
};

use url::Url;
use uuid::Uuid;

use crate::{Error, Result, base::zone};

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
/// `yes` or `no`, and `no` where nothing is said.
fn agreed(values: &BTreeMap<String, String>, key: &str) -> Result<bool> {
    match value(values, key, "no") {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(Error::invalid(&format!("{key} must be yes or no."))),
    }
}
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
    /// Without it another program takes what comes from outside.
    pub door: Option<DoorSettings>,
}

/// The one port of the server, for encrypted and plain connections, and the gateway behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorSettings {
    pub listens_at: SocketAddr,
    pub leads_to: SocketAddr,
    /// The key of the server. It is made when it is not there.
    pub key_file: PathBuf,
}
impl DoorSettings {
    fn from_map(values: &BTreeMap<String, String>) -> Result<Option<Self>> {
        const LISTENS_AT: &str = "MUSELENS_DOOR_ADDRESS";
        if !values.contains_key(LISTENS_AT) {
            return Ok(None);
        }
        let address = |key| {
            required(values, key)?
                .parse()
                .map_err(|_| Error::invalid("The address of the door is invalid."))
        };
        Ok(Some(Self {
            listens_at: address(LISTENS_AT)?,
            leads_to: address("MUSELENS_DOOR_LEADS_TO")?,
            key_file: path(values, "MUSELENS_SERVER_KEY_FILE", None)?,
        }))
    }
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
        zone::checked(values.get(zone::NAME).map(String::as_str))?;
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
            door: DoorSettings::from_map(values)?,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ProfileProcessSettings {
    pub database: DatabaseProcessSettings,
    pub admin_password_file: PathBuf,
    /// Where one that the owner chose is kept. `None`: it cannot be changed here.
    pub admin_password_chosen_file: Option<PathBuf>,
    pub session_secret_file: PathBuf,
    pub admin_username: String,
    pub base_url: String,
    pub admin_public_url: String,
    /// The outside address opens the photos, the computers and the settings too.
    pub admin_opens_all: bool,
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
        zone::checked(values.get(zone::NAME).map(String::as_str))?;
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
            admin_password_chosen_file: values
                .contains_key("MUSELENS_ADMIN_PASSWORD_CHOSEN_FILE")
                .then(|| path(values, "MUSELENS_ADMIN_PASSWORD_CHOSEN_FILE", None))
                .transpose()?,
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
            admin_opens_all: agreed(values, "MUSELENS_ADMIN_OPENS_ALL")?,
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
        zone::checked(values.get(zone::NAME).map(String::as_str))?;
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
mod tests;
