//! Protected PostgreSQL credentials and exact TLS/role policy shared by all runtimes.
mod secret_file;
mod setup;

pub use secret_file::read_protected_text;
use secret_file::{parse_keywords, parse_uri, protected_parent};
pub use setup::keep_protected_text;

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
    path::{Path, PathBuf},
    time::Duration,
};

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
impl From<&muselens_core::setup::settings::DatabaseProcessSettings> for DatabasePolicy {
    fn from(settings: &muselens_core::setup::settings::DatabaseProcessSettings) -> Self {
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
        .map_err(crate::database_error)?;
    let identity = sqlx::query("SELECT current_database() AS database,current_user AS role,ssl,rolsuper,rolcreaterole,rolcreatedb,rolreplication,rolbypassrls FROM pg_stat_ssl JOIN pg_roles ON rolname=current_user WHERE pid=pg_backend_pid()")
        .fetch_one(&pool).await.map_err(crate::database_error)?;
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

#[cfg(test)]
mod tests;
