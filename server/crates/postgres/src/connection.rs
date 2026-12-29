//! Protected PostgreSQL credentials and exact TLS/role policy shared by all runtimes.
use muselens_core::{Error, Result};
use rustix::fs::{Mode, OFlags};
pub use sqlx::PgPool;
use sqlx::{
    ConnectOptions, Row,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    time::Duration,
};
use url::Url;
mod setup;

#[derive(Clone, Debug)]
pub struct DatabasePolicy {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub ca_file: PathBuf,
    pub expected_ca_path: PathBuf,
    pub statement_timeout_ms: u32,
    pub lock_timeout_ms: u32,
}
impl From<&muselens_core::settings::DatabaseProcessSettings> for DatabasePolicy {
    fn from(settings: &muselens_core::settings::DatabaseProcessSettings) -> Self {
        Self {
            host: settings.host.clone(),
            port: settings.port,
            database: settings.database.clone(),
            ca_file: settings.ca_file.clone(),
            expected_ca_path: settings.ca_file.clone(),
            statement_timeout_ms: settings.statement_timeout_ms,
            lock_timeout_ms: settings.lock_timeout_ms,
        }
    }
}
impl Default for DatabasePolicy {
    fn default() -> Self {
        Self {
            host: "postgres".into(),
            port: 5432,
            database: "media".into(),
            ca_file: "/run/trust/postgres.crt".into(),
            expected_ca_path: "/run/trust/postgres.crt".into(),
            statement_timeout_ms: 120_000,
            lock_timeout_ms: 10_000,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatabaseRole {
    Runtime,
    Schema,
    Backup,
}
impl DatabaseRole {
    pub const ALL: [Self; 3] = [Self::Runtime, Self::Schema, Self::Backup];
    pub fn name(self) -> &'static str {
        match self {
            Self::Runtime => "muselens_runtime",
            Self::Schema => "muselens_migration",
            Self::Backup => "muselens_backup",
        }
    }
}

/// Contains credentials deliberately without Debug, Display or public secret fields.
pub struct ProtectedDatabaseConfig {
    fields: BTreeMap<String, String>,
    policy: DatabasePolicy,
    role: DatabaseRole,
}
impl ProtectedDatabaseConfig {
    pub fn from_secret_file(
        path: &Path,
        policy: DatabasePolicy,
        role: DatabaseRole,
    ) -> Result<Self> {
        let text = read_protected_text(path, 12, 16_384)?;
        let fields = if text.starts_with("postgres://") || text.starts_with("postgresql://") {
            parse_uri(text.trim())?
        } else {
            parse_keywords(text.trim())?
        };
        Self::validate_fields(&fields, &policy, role)?;
        Ok(Self {
            fields,
            policy,
            role,
        })
    }
    fn validate_fields(
        fields: &BTreeMap<String, String>,
        policy: &DatabasePolicy,
        role: DatabaseRole,
    ) -> Result<()> {
        let permitted = [
            "host",
            "port",
            "dbname",
            "user",
            "password",
            "sslmode",
            "sslrootcert",
            "connect_timeout",
            "target_session_attrs",
            "application_name",
            "options",
        ];
        if fields.iter().any(|(k, v)| {
            !permitted.contains(&k.as_str())
                || v.is_empty()
                || v.contains(['\0', '\r', '\n'])
                || v.len() > 4096
        }) {
            return Err(Error::invalid(
                "The database credential contains an unsupported or invalid field.",
            ));
        }
        let expected = [
            ("host", policy.host.as_str()),
            ("dbname", policy.database.as_str()),
            ("user", role.name()),
            ("sslmode", "verify-full"),
        ];
        if expected
            .iter()
            .any(|(k, v)| fields.get(*k).map(String::as_str) != Some(*v))
            || fields.get("password").is_none_or(String::is_empty)
            || fields.get("sslrootcert").map(PathBuf::from).as_ref()
                != Some(&policy.expected_ca_path)
        {
            return Err(Error::invalid(
                "The database credential does not match its endpoint, TLS and role policy.",
            ));
        }
        let port = fields
            .get("port")
            .map(String::as_str)
            .unwrap_or("5432")
            .parse::<u16>()
            .map_err(|_| Error::invalid("The database port is invalid."))?;
        let timeout = fields
            .get("connect_timeout")
            .map(String::as_str)
            .unwrap_or("5")
            .parse::<u64>()
            .map_err(|_| Error::invalid("The database connection timeout is invalid."))?;
        if port != policy.port || port == 0 || !(1..=30).contains(&timeout) {
            return Err(Error::invalid(
                "The database endpoint or timeout does not match policy.",
            ));
        }
        if fields
            .get("target_session_attrs")
            .is_some_and(|v| !["any", "read-write", "read-only"].contains(&v.as_str()))
        {
            return Err(Error::invalid(
                "The database target-session policy is unsupported.",
            ));
        }
        Ok(())
    }
    pub(crate) fn password(&self) -> &str {
        &self.fields["password"]
    }
    pub fn role(&self) -> DatabaseRole {
        self.role
    }
    pub fn policy(&self) -> &DatabasePolicy {
        &self.policy
    }
    /// Publish a new private libpq service file, never a credential command argument.
    pub fn write_service_file(&self, path: &Path, service_name: &str) -> Result<()> {
        if !path.is_absolute()
            || service_name.is_empty()
            || !service_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error::invalid(
                "The PostgreSQL service-file destination is invalid.",
            ));
        }
        let mut payload = format!("[{service_name}]\n");
        for (key, value) in &self.fields {
            if value.trim() != value || value.len() > 900 {
                return Err(Error::invalid(
                    "A database value cannot be represented in a private service file.",
                ));
            }
            payload.push_str(key);
            payload.push('=');
            payload.push_str(value);
            payload.push('\n');
        }
        if !self.fields.contains_key("connect_timeout") {
            payload.push_str("connect_timeout=5\n");
        }
        let (directory, name) = protected_parent(path)?;
        let metadata = directory
            .metadata()
            .map_err(|_| Error::invalid("The private service directory could not be inspected."))?;
        if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err(Error::invalid("The service directory must be owner-only."));
        }
        let fd = rustix::fs::openat(
            &directory,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|_| Error::invalid("The private PostgreSQL service file could not be created."))?;
        let mut file = File::from(fd);
        let result = file
            .write_all(payload.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| directory.sync_all());
        if result.is_err() {
            let _ = rustix::fs::unlinkat(&directory, name, rustix::fs::AtFlags::empty());
            return Err(Error::unavailable(
                "The private PostgreSQL service file could not be published.",
            ));
        }
        Ok(())
    }
}

/// What every session of MuseLens begins with. A page of the gallery reads a few hundred rows
/// through many lookups, and PostgreSQL takes the guess of what that costs for a reason to
/// compile the query first. With 330,000 photos that took longer than every query itself.
pub const SESSION: [(&str, &str); 1] = [("jit", "off")];

fn options(config: &ProtectedDatabaseConfig) -> Result<PgConnectOptions> {
    let mut options = PgConnectOptions::new()
        .host(&config.policy.host)
        .port(config.policy.port)
        .database(&config.policy.database)
        .username(config.role.name())
        .password(&config.fields["password"])
        .ssl_mode(PgSslMode::VerifyFull)
        .ssl_root_cert(&config.policy.ca_file)
        .application_name(
            config
                .fields
                .get("application_name")
                .map(String::as_str)
                .unwrap_or("muselens-core"),
        )
        .options(SESSION)
        .disable_statement_logging();
    if let Some(raw) = config.fields.get("options") {
        let mut settings = Vec::new();
        let tokens = raw.split_whitespace().collect::<Vec<_>>();
        let mut index = 0;
        while index < tokens.len() {
            let token = tokens[index];
            let pair = if token == "-c" {
                index += 1;
                *tokens
                    .get(index)
                    .ok_or_else(|| Error::invalid("Database session options are invalid."))?
            } else {
                token
                    .strip_prefix("-c")
                    .ok_or_else(|| Error::invalid("Database session options are invalid."))?
            };
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| Error::invalid("Database session options are invalid."))?;
            if key.is_empty() || value.is_empty() {
                return Err(Error::invalid("Database session options are invalid."));
            }
            settings.push((key.to_owned(), value.to_owned()));
            index += 1;
        }
        options = options.options(settings);
    }
    Ok(options)
}

pub async fn connect_pool(
    config: &ProtectedDatabaseConfig,
    maximum_connections: u32,
) -> Result<PgPool> {
    // The names of trial copies end so. A server and its backup never work on one of them.
    if config.policy.database.ends_with("_dev") {
        return Err(Error::conflict(
            "MUSELENS_POSTGRES_DATABASE names a trial copy.",
        ));
    }
    if !(1..=64).contains(&maximum_connections) {
        return Err(Error::invalid("The database connection bound is invalid."));
    }
    let timeout = config
        .fields
        .get("connect_timeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let required_read_only = match config
        .fields
        .get("target_session_attrs")
        .map(String::as_str)
    {
        Some("read-only") => Some(true),
        Some("read-write") => Some(false),
        _ => None,
    };
    let runtime_timeouts = (config.role == DatabaseRole::Runtime).then(|| {
        (
            format!("{}ms", config.policy.statement_timeout_ms),
            format!("{}ms", config.policy.lock_timeout_ms),
        )
    });
    let pool = PgPoolOptions::new()
        .max_connections(maximum_connections)
        .acquire_timeout(Duration::from_secs(timeout))
        .after_connect(move |connection, _| {
            let runtime_timeouts = runtime_timeouts.clone();
            Box::pin(async move {
                if let Some(required) = required_read_only {
                    let read_only: bool = sqlx::query_scalar(
                        "SELECT current_setting('transaction_read_only')::boolean",
                    )
                    .fetch_one(&mut *connection)
                    .await?;
                    if read_only != required {
                        return Err(sqlx::Error::Protocol(
                            "The database session does not match its configured access policy."
                                .into(),
                        ));
                    }
                }
                if let Some((statement, lock)) = &runtime_timeouts {
                    sqlx::query(
                        "SELECT set_config('statement_timeout',$1,false),set_config('lock_timeout',$2,false)",
                    )
                    .bind(statement)
                    .bind(lock)
                    .execute(&mut *connection)
                    .await?;
                }
                Ok(())
            })
        })
        .connect_with(options(config)?)
        .await
        .map_err(super::database_error)?;
    let identity = sqlx::query("SELECT current_database() AS database,current_user AS role,ssl,rolsuper,rolcreaterole,rolcreatedb,rolreplication,rolbypassrls FROM pg_stat_ssl JOIN pg_roles ON rolname=current_user WHERE pid=pg_backend_pid()")
        .fetch_one(&pool).await.map_err(super::database_error)?;
    let safe = identity.get::<String, _>("database") == config.policy.database
        && identity.get::<String, _>("role") == config.role.name()
        && identity.get::<bool, _>("ssl")
        && [
            "rolsuper",
            "rolcreaterole",
            "rolcreatedb",
            "rolreplication",
            "rolbypassrls",
        ]
        .iter()
        .all(|key| !identity.get::<bool, _>(*key));
    if !safe {
        pool.close().await;
        return Err(Error::invalid(
            "The database connection does not satisfy role and TLS policy.",
        ));
    }
    Ok(pool)
}

fn percent_decode(value: &str) -> Result<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let raw = value.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' {
            let hex = raw
                .get(index + 1..index + 3)
                .ok_or_else(|| Error::invalid("The database URI is malformed."))?;
            let text = std::str::from_utf8(hex)
                .map_err(|_| Error::invalid("The database URI is malformed."))?;
            bytes.push(
                u8::from_str_radix(text, 16)
                    .map_err(|_| Error::invalid("The database URI is malformed."))?,
            );
            index += 3;
        } else {
            bytes.push(raw[index]);
            index += 1;
        }
    }
    String::from_utf8(bytes).map_err(|_| Error::invalid("The database URI is malformed."))
}
fn parse_uri(text: &str) -> Result<BTreeMap<String, String>> {
    let uri = Url::parse(text).map_err(|_| Error::invalid("The database URI is malformed."))?;
    if !["postgres", "postgresql"].contains(&uri.scheme())
        || uri.fragment().is_some()
        || uri.username().is_empty()
        || uri.password().is_none()
    {
        return Err(Error::invalid("The database URI is malformed."));
    }
    let mut fields = BTreeMap::from([
        ("host".into(), uri.host_str().unwrap_or_default().to_owned()),
        ("port".into(), uri.port().unwrap_or(5432).to_string()),
        (
            "dbname".into(),
            percent_decode(uri.path().trim_start_matches('/'))?,
        ),
        ("user".into(), percent_decode(uri.username())?),
        (
            "password".into(),
            percent_decode(uri.password().unwrap_or_default())?,
        ),
    ]);
    if fields["dbname"].contains('/') {
        return Err(Error::invalid("The database URI is malformed."));
    }
    for (key, value) in uri.query_pairs() {
        if fields
            .insert(key.into_owned(), value.into_owned())
            .is_some()
        {
            return Err(Error::invalid("Database URI fields must be unique."));
        }
    }
    Ok(fields)
}
fn parse_keywords(text: &str) -> Result<BTreeMap<String, String>> {
    let mut fields = BTreeMap::new();
    let mut chars = text.chars().peekable();
    while chars.peek().is_some() {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut key = String::new();
        while chars
            .peek()
            .is_some_and(|c| *c != '=' && !c.is_whitespace())
        {
            key.push(chars.next().unwrap_or_default());
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if key.is_empty() || chars.next() != Some('=') {
            return Err(Error::invalid("The database credential is malformed."));
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let quoted = chars.peek() == Some(&'\'');
        if quoted {
            chars.next();
        }
        let mut value = String::new();
        let mut closed = !quoted;
        while let Some(c) = chars.next() {
            if c == '\\' {
                value.push(
                    chars
                        .next()
                        .ok_or_else(|| Error::invalid("The database credential is malformed."))?,
                );
            } else if quoted && c == '\'' {
                closed = true;
                break;
            } else if !quoted && c.is_whitespace() {
                break;
            } else {
                value.push(c);
            }
        }
        if !closed || fields.insert(key, value).is_some() {
            return Err(Error::invalid(
                "Database credential fields must be valid and unique.",
            ));
        }
    }
    Ok(fields)
}

/// Read one bounded owner-only UTF-8 secret through no-follow directory descriptors.
pub fn read_protected_text(path: &Path, minimum: usize, maximum: usize) -> Result<String> {
    if minimum > maximum || maximum > 1_048_576 {
        return Err(Error::invalid("The protected text bounds are invalid."));
    }
    let (directory, name) = protected_parent(path)?;
    let fd = rustix::fs::openat(
        &directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("The protected credential could not be opened."))?;
    let file = File::from(fd);
    let metadata = file
        .metadata()
        .map_err(|_| Error::invalid("The protected credential could not be inspected."))?;
    if !metadata.is_file()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.len() > maximum as u64
    {
        return Err(Error::invalid(
            "A credential must be a bounded owner-only regular file.",
        ));
    }
    let mut value = String::new();
    file.take(maximum as u64 + 1)
        .read_to_string(&mut value)
        .map_err(|_| Error::invalid("A credential must contain bounded UTF-8 text."))?;
    let trimmed = value.trim();
    if trimmed.len() < minimum || value.len() > maximum || trimmed.chars().any(char::is_control) {
        return Err(Error::invalid(
            "A credential contains invalid text or exceeds its bounds.",
        ));
    }
    Ok(trimmed.to_owned())
}
fn protected_parent(path: &Path) -> Result<(File, &std::ffi::OsStr)> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(Error::invalid(
            "A protected path must be absolute and normalized.",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| Error::invalid("A protected path must name a file."))?;
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("A protected file requires a parent directory."))?;
    let fd = rustix::fs::open(
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("The protected path root is unavailable."))?;
    let mut directory = File::from(fd);
    for component in parent.components() {
        match component {
            Component::RootDir => (),
            Component::Normal(name) => {
                let fd = rustix::fs::openat(
                    &directory,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| {
                    Error::invalid("A protected path ancestor is not a stable directory.")
                })?;
                directory = File::from(fd);
            }
            _ => return Err(Error::invalid("A protected path ancestor is invalid.")),
        }
    }
    Ok((directory, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn private_directory() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("owned temporary directory");
        let path = directory
            .path()
            .canonicalize()
            .expect("owned canonical path");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("private directory");
        (directory, path)
    }
    fn private_file(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).expect("owned fixture file");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .expect("private fixture file");
    }
    fn valid_credential() -> &'static str {
        "host=postgres port=5432 dbname=media user=muselens_runtime password=owned-test-value sslmode=verify-full sslrootcert=/run/trust/postgres.crt"
    }

    #[test]
    fn process_policy_preserves_the_explicit_endpoint_and_ca_path() {
        let settings =
            muselens_core::settings::DatabaseProcessSettings::from_map(&BTreeMap::from([
                (
                    "MUSELENS_DATABASE_DSN_FILE".into(),
                    "/private/database.dsn".into(),
                ),
                ("MUSELENS_POSTGRES_HOST".into(), "fixture-db".into()),
                ("MUSELENS_POSTGRES_PORT".into(), "5433".into()),
                (
                    "MUSELENS_POSTGRES_DATABASE".into(),
                    "muselens_fixture_test".into(),
                ),
                (
                    "MUSELENS_POSTGRES_CA_FILE".into(),
                    "/private/fixture-ca.crt".into(),
                ),
            ]))
            .expect("Explicit database process policy");
        let policy = DatabasePolicy::from(&settings);
        assert_eq!(policy.host, "fixture-db");
        assert_eq!(policy.port, 5433);
        assert_eq!(policy.database, "muselens_fixture_test");
        assert_eq!(policy.ca_file, PathBuf::from("/private/fixture-ca.crt"));
        assert_eq!(policy.expected_ca_path, policy.ca_file);
    }

    #[test]
    fn protected_text_enforces_encoding_permissions_and_bounds() {
        let (_directory, path) = private_directory();
        let secret = path.join("credential");
        private_file(&secret, b"  owned test value\n");
        assert_eq!(
            read_protected_text(&secret, 8, 32).expect("bounded private text"),
            "owned test value"
        );
        assert!(read_protected_text(&secret, 32, 64).is_err());
        assert!(read_protected_text(&secret, 0, 8).is_err());
        private_file(&secret, b"value\0invalid");
        assert!(read_protected_text(&secret, 1, 32).is_err());
        private_file(&secret, &[0xff]);
        assert!(read_protected_text(&secret, 1, 32).is_err());
        private_file(&secret, b"owner only");
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o640))
            .expect("fixture permission mutation");
        assert!(read_protected_text(&secret, 1, 32).is_err());
        assert!(read_protected_text(&path, 1, 32).is_err());
    }

    #[test]
    fn protected_text_refuses_symlink_ancestors_and_leafs() {
        let (_directory, path) = private_directory();
        let parent = path.join("real");
        std::fs::create_dir(&parent).expect("owned ancestor");
        private_file(&parent.join("credential"), b"owned test value");
        symlink(&parent, path.join("linked")).expect("owned ancestor link");
        symlink(parent.join("credential"), path.join("credential-link")).expect("owned leaf link");
        assert!(read_protected_text(&path.join("linked/credential"), 1, 32).is_err());
        assert!(read_protected_text(&path.join("credential-link"), 1, 32).is_err());
        assert!(read_protected_text(&parent.join("../real/credential"), 1, 32).is_err());
    }

    #[test]
    fn service_publication_is_private_durable_and_never_overwrites() {
        let (_directory, path) = private_directory();
        let secret = path.join("database.dsn");
        private_file(&secret, valid_credential().as_bytes());
        let config = ProtectedDatabaseConfig::from_secret_file(
            &secret,
            DatabasePolicy::default(),
            DatabaseRole::Runtime,
        )
        .expect("valid synthetic policy");
        let service = path.join("pg_service.conf");
        config
            .write_service_file(&service, "owned_test")
            .expect("new service file");
        let original = std::fs::read(&service).expect("published service file");
        assert_eq!(
            std::fs::metadata(&service)
                .expect("service metadata")
                .mode()
                & 0o777,
            0o600
        );
        assert!(config.write_service_file(&service, "owned_test").is_err());
        assert_eq!(
            std::fs::read(&service).expect("same service file"),
            original
        );
        let shared = path.join("shared");
        std::fs::create_dir(&shared).expect("owned shared fixture");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755))
            .expect("shared fixture permissions");
        assert!(
            config
                .write_service_file(&shared.join("service"), "owned_test")
                .is_err()
        );
        symlink(&path, path.join("linked")).expect("owned directory link");
        assert!(
            config
                .write_service_file(&path.join("linked/service"), "owned_test")
                .is_err()
        );
    }

    #[test]
    fn database_credentials_enforce_exact_role_tls_and_unique_fields() {
        let (_directory, path) = private_directory();
        let secret = path.join("database.dsn");
        for invalid in [
            valid_credential().replace("verify-full", "require"),
            valid_credential().replace("muselens_runtime", "muselens_backup"),
            valid_credential().replace("postgres", "unowned-host"),
            format!("{} host=postgres", valid_credential()),
            format!("{} unknown=value", valid_credential()),
            valid_credential().replace("port=5432", "port=5433"),
        ] {
            private_file(&secret, invalid.as_bytes());
            assert!(
                ProtectedDatabaseConfig::from_secret_file(
                    &secret,
                    DatabasePolicy::default(),
                    DatabaseRole::Runtime
                )
                .is_err()
            );
        }
    }
}
