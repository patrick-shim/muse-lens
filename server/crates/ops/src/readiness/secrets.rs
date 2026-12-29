//! Interactive, no-echo creation of new protected credentials without overwriting.

use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

use muselens_core::{Error, Result};
use muselens_postgres::base::connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig};

use crate::base::filesystem::Directory;

/// Explicit bootstrap endpoint policy, without credential material or host IO.
pub struct InitializationPolicy {
    database: DatabasePolicy,
}
impl InitializationPolicy {
    pub fn new(host: String, port: u16, database: String, ca_path: PathBuf) -> Result<Self> {
        if host.is_empty()
            || host.len() > 253
            || !host.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
            })
            || port == 0
            || database.is_empty()
            || database.len() > 63
            || !database.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            })
            || !ca_path.is_absolute()
            || ca_path.parent().is_none()
            || ca_path.file_name().is_none()
            || ca_path
                .components()
                .any(|component| !matches!(component, Component::RootDir | Component::Normal(_)))
            || ca_path
                .to_str()
                .is_none_or(|path| path.len() > 4096 || path.contains(['\0', '\r', '\n']))
        {
            return Err(Error::invalid(
                "The secret initialization database policy is invalid.",
            ));
        }
        Ok(Self {
            database: DatabasePolicy {
                host,
                port,
                database,
                ca_file: ca_path.clone(),
                expected_ca_path: ca_path,
                ..DatabasePolicy::default()
            },
        })
    }

    fn validate_credentials(&self, directory: &Path) -> Result<()> {
        for (name, role) in [
            ("postgres_runtime_dsn", DatabaseRole::Runtime),
            ("postgres_schema_dsn", DatabaseRole::Schema),
            ("postgres_backup_dsn", DatabaseRole::Backup),
        ] {
            ProtectedDatabaseConfig::from_secret_file(
                &directory.join(name),
                self.database.clone(),
                role,
            )?;
        }
        Ok(())
    }
}

struct TerminalEcho {
    original: String,
}
impl TerminalEcho {
    fn disable() -> Result<Self> {
        if !io::stdin().is_terminal() {
            return Err(Error::invalid(
                "Secret initialization requires an interactive terminal.",
            ));
        }
        let output = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| Error::unavailable("Terminal privacy settings are unavailable."))?;
        let original = String::from_utf8(output.stdout)
            .map_err(|_| Error::unavailable("Terminal privacy settings are invalid."))?;
        if !output.status.success()
            || original.len() > 1024
            || !Command::new("stty")
                .arg("-echo")
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        {
            return Err(Error::unavailable("Terminal echo could not be disabled."));
        }
        Ok(Self {
            original: original.trim().to_owned(),
        })
    }
}
impl Drop for TerminalEcho {
    fn drop(&mut self) {
        let _ = Command::new("stty")
            .arg(&self.original)
            .stderr(Stdio::null())
            .status();
    }
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}: ");
    io::stdout()
        .flush()
        .map_err(|_| Error::unavailable("The private prompt could not be displayed."))?;
    let mut text = String::new();
    let input = io::stdin();
    let mut lock = input.lock();
    Read::take(&mut lock, 16_385)
        .read_line(&mut text)
        .map_err(|_| Error::unavailable("The private input could not be read."))?;
    println!();
    if text.len() > 16_384 || !text.ends_with('\n') {
        return Err(Error::invalid(
            "The private input is empty or exceeds its bound.",
        ));
    }
    text.pop();
    if text.ends_with('\r') {
        text.pop();
    }
    if text.is_empty() || text.contains(['\0', '\r', '\n']) {
        return Err(Error::invalid("The private input is malformed."));
    }
    Ok(text)
}

fn validate_new_password(password: &str, confirmation: &str) -> Result<()> {
    if !(14..=4096).contains(&password.len())
        || password != confirmation
        || password.trim() != password
        || password.chars().any(char::is_control)
    {
        return Err(Error::invalid(
            "The administration passwords do not match or meet the text and length policy.",
        ));
    }
    Ok(())
}

pub fn initialize(path: &Path, policy: &InitializationPolicy) -> Result<()> {
    let directory = Directory::open(path, true, true)?;
    let names = [
        "postgres_runtime_dsn",
        "postgres_schema_dsn",
        "postgres_backup_dsn",
        "admin_password",
        "session_secret",
        "token_derivation_secret",
    ];
    if names
        .iter()
        .any(|name| path.join(name).symlink_metadata().is_ok())
    {
        return Err(Error::conflict(
            "Secret initialization refuses to overwrite an existing credential.",
        ));
    }
    let privacy = TerminalEcho::disable()?;
    let runtime = prompt("Runtime PostgreSQL DSN")?;
    let schema = prompt("Schema PostgreSQL DSN")?;
    let backup = prompt("Backup PostgreSQL DSN")?;
    let password = prompt("Administration password (14 to 4096 bytes)")?;
    let confirmation = prompt("Confirm administration password")?;
    drop(privacy);
    validate_new_password(&password, &confirmation)?;
    let session = hex::encode(rand::random::<[u8; 32]>());
    let token = hex::encode(rand::random::<[u8; 32]>());
    if session == token {
        return Err(Error::unavailable(
            "Distinct signing secrets could not be generated.",
        ));
    }
    let values = [runtime, schema, backup, password, session, token];
    let mut created = Vec::new();
    let result = (|| {
        for (name, value) in names.iter().zip(values.iter()) {
            created.push(directory.publish(name, value.as_bytes())?);
        }
        policy.validate_credentials(path)?;
        Ok(())
    })();
    if result.is_err() {
        for file in created {
            let _ = std::fs::remove_file(file);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_passwords_obey_runtime_text_and_maximum_without_echoing_rejected_material() {
        for length in [14, 4096] {
            let password = "a".repeat(length);
            validate_new_password(&password, &password).unwrap();
        }
        for password in [
            "a".repeat(13),
            "PRIVATE_MARKER_DO_NOT_ECHO".repeat(200),
            " leading-whitespace".to_owned(),
            "trailing-whitespace ".to_owned(),
            "internal\tcontrol".to_owned(),
        ] {
            let error = validate_new_password(&password, &password)
                .unwrap_err()
                .to_string();
            assert!(error.len() < 200);
            assert!(!error.contains("PRIVATE_MARKER"));
        }
        assert!(validate_new_password("a-valid-password", "different-password").is_err());
    }

    #[test]
    fn bootstrap_validates_all_roles_against_its_explicit_endpoint_without_connecting() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().canonicalize().unwrap().join("credentials");
        let directory = Directory::open(&path, true, true).unwrap();
        for (name, role) in [
            ("postgres_runtime_dsn", DatabaseRole::Runtime),
            ("postgres_schema_dsn", DatabaseRole::Schema),
            ("postgres_backup_dsn", DatabaseRole::Backup),
        ] {
            let credential = format!(
                "host=fixture-db port=5544 dbname=muselens_fixture_test user={} password=synthetic-private-password sslmode=verify-full sslrootcert=/run/trust/fixture-ca.crt",
                role.name()
            );
            directory.publish(name, credential.as_bytes()).unwrap();
        }
        let policy = InitializationPolicy::new(
            "fixture-db".into(),
            5544,
            "muselens_fixture_test".into(),
            "/run/trust/fixture-ca.crt".into(),
        )
        .unwrap();
        policy.validate_credentials(&path).unwrap();
        let wrong = InitializationPolicy::new(
            "postgres".into(),
            5432,
            "media".into(),
            "/run/trust/postgres.crt".into(),
        )
        .unwrap();
        assert!(wrong.validate_credentials(&path).is_err());
    }

    #[test]
    fn bootstrap_rejects_unsafe_endpoint_policies_without_host_io() {
        for (host, port, database, ca) in [
            ("bad host", 5432, "media", "/run/trust/ca.crt"),
            ("postgres", 0, "media", "/run/trust/ca.crt"),
            ("postgres", 5432, "media/password", "/run/trust/ca.crt"),
            ("postgres", 5432, "media", "relative.crt"),
            ("postgres", 5432, "media", "/run/../ca.crt"),
        ] {
            assert!(
                InitializationPolicy::new(host.into(), port, database.into(), ca.into()).is_err()
            );
        }
    }
}
