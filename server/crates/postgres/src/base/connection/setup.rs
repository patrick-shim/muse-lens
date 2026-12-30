//! Protected pending setup; never reads an active credential for another endpoint.
use super::*;
use muselens_core::setup::settings::DatabaseProcessSettings;

fn endpoint(host: &str, port: u16) -> Result<()> {
    if port == 0
        || host.is_empty()
        || host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-')
        })
        || !host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
    {
        return Err(Error::invalid("The database hostname or port is invalid."));
    }
    Ok(())
}

fn private(directory: &File) -> Result<()> {
    let metadata = directory
        .metadata()
        .map_err(|_| Error::invalid("The setup directory is unavailable."))?;
    if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
        return Err(Error::invalid("The setup directory must be owner-only."));
    }
    Ok(())
}

fn private_directory(dir: &Path) -> Result<(File, &std::ffi::OsStr)> {
    let (directory, _) = protected_parent(&dir.join("pending.dsn"))?;
    private(&directory)?;
    Ok((directory, std::ffi::OsStr::new("pending.dsn")))
}

/// Puts a private text in the place of the one before, which stays whole when this fails.
fn publish(directory: &File, name: &std::ffi::OsStr, payload: &str) -> Result<()> {
    let temporary = format!(".pending-{}.tmp", uuid::Uuid::new_v4());
    let fd = rustix::fs::openat(
        directory,
        temporary.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .map_err(|_| Error::unavailable("The private text could not be prepared."))?;
    let mut file = File::from(fd);
    let written = file
        .write_all(payload.as_bytes())
        .and_then(|()| file.sync_all());
    let result = written
        .map_err(|_| Error::unavailable("The private text could not be saved."))
        .and_then(|()| {
            rustix::fs::renameat(directory, temporary.as_str(), directory, name)
                .map_err(|_| Error::unavailable("The private text could not be published."))
        })
        .and_then(|()| {
            directory
                .sync_all()
                .map_err(|_| Error::unavailable("The private text could not be synchronized."))
        });
    if result.is_err() {
        let _ = rustix::fs::unlinkat(directory, temporary.as_str(), rustix::fs::AtFlags::empty());
    }
    result
}

/// Keeps a private text for [`read_protected_text`]. Its folder has to be private too, and one of
/// this user that others may look into, as `mkdir` makes it, is closed to them.
pub fn keep_protected_text(path: &Path, text: &str) -> Result<()> {
    let (directory, name) = protected_parent(path)?;
    // One that is not of this user stays as it is, and is refused below.
    let _ = rustix::fs::fchmod(&directory, Mode::from_raw_mode(0o700));
    private(&directory)?;
    publish(&directory, name, text)
}

fn pending(directory: &File) -> Result<Option<String>> {
    let fd = match rustix::fs::openat(
        directory,
        "pending.dsn",
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(_) => {
            return Err(Error::invalid(
                "The pending connection could not be opened.",
            ));
        }
    };
    let file = File::from(fd);
    let metadata = file
        .metadata()
        .map_err(|_| Error::invalid("The pending connection could not be inspected."))?;
    if !metadata.is_file()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o077 != 0
        || metadata.len() > 16_384
    {
        return Err(Error::invalid(
            "The pending connection must be an owner-only regular file.",
        ));
    }
    let mut payload = String::new();
    file.take(16_385)
        .read_to_string(&mut payload)
        .map_err(|_| Error::invalid("The pending connection contains invalid text."))?;
    if payload.len() > 16_384 || payload.trim().is_empty() {
        return Err(Error::invalid("The pending connection exceeds its bounds."));
    }
    Ok(Some(payload))
}

impl ProtectedDatabaseConfig {
    pub fn for_setup(
        current: &DatabaseProcessSettings,
        host: &str,
        port: u16,
        password: &str,
        role: DatabaseRole,
    ) -> Result<Self> {
        endpoint(host, port)?;
        if role == DatabaseRole::Backup {
            return Err(Error::invalid(
                "The setup does not work as the backup role.",
            ));
        }
        let mut policy = DatabasePolicy::from(current);
        policy.host = host.to_owned();
        policy.port = port;
        if password.is_empty() {
            if role != DatabaseRole::Runtime || host != current.host || port != current.port {
                return Err(Error::invalid(
                    "A password is required for this database destination.",
                ));
            }
            return Self::from_secret_file(&current.dsn_file, policy, role);
        }
        let ca = current
            .ca_file
            .to_str()
            .ok_or_else(|| Error::invalid("The database trust path is invalid."))?;
        let fields = BTreeMap::from([
            ("host".into(), host.to_owned()),
            ("port".into(), port.to_string()),
            ("dbname".into(), current.database.clone()),
            ("user".into(), role.name().into()),
            ("password".into(), password.to_owned()),
            ("sslmode".into(), "verify-full".into()),
            ("sslrootcert".into(), ca.to_owned()),
            ("connect_timeout".into(), "5".into()),
        ]);
        Self::validate_fields(&fields, &policy, role)?;
        Ok(Self {
            fields,
            policy,
            role,
        })
    }

    /// Durably replace pending settings only; the active connection is untouched.
    pub fn stage(&self, dir: &Path) -> Result<()> {
        if self.role != DatabaseRole::Runtime {
            return Err(Error::invalid("Only a runtime connection can be staged."));
        }
        endpoint(&self.policy.host, self.policy.port)?;
        Self::validate_fields(&self.fields, &self.policy, self.role)?;
        let (directory, name) = private_directory(dir)?;
        // Validate an existing target without following links. No secret is reflected.
        let _ = pending(&directory)?;
        let payload = self
            .fields
            .iter()
            .map(|(key, value)| {
                format!(
                    "{key}='{}'",
                    value.replace('\\', "\\\\").replace('\'', "\\'")
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        if payload.len() > 16_384 {
            return Err(Error::invalid("The pending connection exceeds its bounds."));
        }
        publish(&directory, name, &payload)
    }

    /// Return only the validated pending endpoint; never open the active DSN.
    pub fn staged_endpoint(
        dir: &Path,
        current: &DatabaseProcessSettings,
    ) -> Result<Option<(String, u16)>> {
        let (directory, _) = private_directory(dir)?;
        let Some(payload) = pending(&directory)? else {
            return Ok(None);
        };
        let fields = parse_keywords(payload.trim())?;
        let host = fields
            .get("host")
            .ok_or_else(|| Error::invalid("The pending endpoint is incomplete."))?;
        let port = fields
            .get("port")
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| Error::invalid("The pending endpoint is incomplete."))?;
        endpoint(host, port)?;
        let mut policy = DatabasePolicy::from(current);
        policy.host = host.clone();
        policy.port = port;
        Self::validate_fields(&fields, &policy, DatabaseRole::Runtime)?;
        Ok(Some((host.clone(), port)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture() -> (tempfile::TempDir, DatabaseProcessSettings) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let current = DatabaseProcessSettings {
            dsn_file: root.join("active.dsn"),
            ca_file: root.join("ca.crt"),
            host: "fixture-db".into(),
            port: 5432,
            database: "muselens_db".into(),
            statement_timeout_ms: 120_000,
            lock_timeout_ms: 10_000,
        };
        (directory, current)
    }

    #[test]
    fn every_session_begins_without_compiling_its_queries() {
        let (_directory, current) = fixture();
        let role = DatabaseRole::Runtime;
        let mut config = ProtectedDatabaseConfig::for_setup(
            &current,
            &current.host,
            current.port,
            "synthetic",
            role,
        )
        .unwrap();
        let told = |config: &_| {
            super::super::options(config)
                .unwrap()
                .get_options()
                .map(str::to_owned)
        };
        assert_eq!(told(&config).as_deref(), Some("-c jit=off"));
        // What the owner writes into the credential comes later and counts.
        let own = "-c work_mem=64MB".to_owned();
        config.fields.insert("options".into(), own);
        let both = told(&config);
        assert_eq!(both.as_deref(), Some("-c jit=off -c work_mem=64MB"));
    }

    #[test]
    fn blank_password_cannot_route_stored_secret_to_changed_destination() {
        let (_directory, current) = fixture();
        let config = ProtectedDatabaseConfig::for_setup(
            &current,
            &current.host,
            current.port,
            "synthetic secret'\\ value",
            DatabaseRole::Runtime,
        )
        .unwrap();
        config.stage(current.dsn_file.parent().unwrap()).unwrap();
        std::fs::rename(
            current.dsn_file.parent().unwrap().join("pending.dsn"),
            &current.dsn_file,
        )
        .unwrap();
        assert!(
            ProtectedDatabaseConfig::for_setup(
                &current,
                "other-db",
                current.port,
                "",
                DatabaseRole::Runtime
            )
            .is_err()
        );
        assert!(
            ProtectedDatabaseConfig::for_setup(
                &current,
                &current.host,
                5433,
                "",
                DatabaseRole::Runtime
            )
            .is_err()
        );
        assert!(
            ProtectedDatabaseConfig::for_setup(
                &current,
                &current.host,
                current.port,
                "",
                DatabaseRole::Schema
            )
            .is_err()
        );
        let reused = ProtectedDatabaseConfig::for_setup(
            &current,
            &current.host,
            current.port,
            "",
            DatabaseRole::Runtime,
        )
        .unwrap();
        assert!(reused.fields["password"] == "synthetic secret'\\ value");
        std::fs::remove_file(&current.dsn_file).unwrap();
        assert!(
            ProtectedDatabaseConfig::for_setup(
                &current,
                "other-db",
                5433,
                "new synthetic secret",
                DatabaseRole::Runtime
            )
            .is_ok()
        );
    }

    #[test]
    fn staging_roundtrips_without_reading_or_changing_active_credential() {
        let (_directory, current) = fixture();
        let root = current.dsn_file.parent().unwrap();
        assert!(
            ProtectedDatabaseConfig::staged_endpoint(root, &current)
                .unwrap()
                .is_none()
        );
        let config = ProtectedDatabaseConfig::for_setup(
            &current,
            "pending-db",
            5433,
            "synthetic ' slash\\ https://fixture.invalid secret",
            DatabaseRole::Runtime,
        )
        .unwrap();
        config.stage(root).unwrap();
        assert!(!current.dsn_file.exists());
        assert_eq!(
            ProtectedDatabaseConfig::staged_endpoint(root, &current).unwrap(),
            Some(("pending-db".into(), 5433))
        );
        let mut policy = DatabasePolicy::from(&current);
        policy.host = "pending-db".into();
        policy.port = 5433;
        let reread = ProtectedDatabaseConfig::from_secret_file(
            &root.join("pending.dsn"),
            policy,
            DatabaseRole::Runtime,
        )
        .unwrap();
        assert!(reread.fields["password"] == config.fields["password"]);
        assert_eq!(
            std::fs::metadata(root.join("pending.dsn")).unwrap().mode() & 0o777,
            0o600
        );
        config.stage(root).unwrap();
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
        let migration = ProtectedDatabaseConfig::for_setup(
            &current,
            "pending-db",
            5433,
            "synthetic migration",
            DatabaseRole::Schema,
        )
        .unwrap();
        assert!(migration.stage(root).is_err());
    }

    #[test]
    fn staging_refuses_unsafe_paths_and_untrusted_pending_files() {
        let (_directory, current) = fixture();
        let root = current.dsn_file.parent().unwrap();
        let config = ProtectedDatabaseConfig::for_setup(
            &current,
            &current.host,
            current.port,
            "synthetic secret",
            DatabaseRole::Runtime,
        )
        .unwrap();
        symlink(root, root.join("linked")).unwrap();
        assert!(config.stage(&root.join("linked")).is_err());
        assert!(config.stage(&root.join("../invalid")).is_err());
        symlink("missing", root.join("pending.dsn")).unwrap();
        assert!(config.stage(root).is_err());
        assert!(ProtectedDatabaseConfig::staged_endpoint(root, &current).is_err());
        std::fs::remove_file(root.join("pending.dsn")).unwrap();
        std::fs::write(root.join("pending.dsn"), b"malformed secret").unwrap();
        std::fs::set_permissions(
            root.join("pending.dsn"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        assert!(ProtectedDatabaseConfig::staged_endpoint(root, &current).is_err());
        for host in [
            "",
            "-bad",
            "bad-",
            "a..b",
            "db/path",
            "db user=other",
            "UPPER",
        ] {
            assert!(
                ProtectedDatabaseConfig::for_setup(
                    &current,
                    host,
                    5432,
                    "synthetic secret",
                    DatabaseRole::Runtime
                )
                .is_err()
            );
        }
    }
}
