//! Full PostgreSQL backups tied to a held, read-only exported snapshot and native evidence.

use std::{
    ffi::OsString,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use scrapper_core::{Error, Result};
use scrapper_postgres::{connection::DatabaseRole, schema};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    config::DeploymentSettings,
    filesystem::{Directory, PendingFile, PublishedFile, open_private, read_private},
    probes, process,
};

const MAX_BACKUP_BYTES: u64 = 1024 * 1024 * 1024 * 1024;

mod retention;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PublicationPhase {
    Dump,
    Checksum,
    Manifest,
}

struct PublishedBackupSet<'a> {
    directory: &'a Directory,
    path: PathBuf,
    members: Vec<PublishedFile>,
}

impl PublishedBackupSet<'_> {
    fn path(&self) -> &Path {
        &self.path
    }

    fn rollback(self) -> Result<()> {
        let mut failed = false;
        for member in self.members.into_iter().rev() {
            if member.remove(self.directory).is_err() {
                failed = true;
            }
        }
        if failed {
            Err(Error::unavailable(
                "The incomplete backup set could not be rolled back completely.",
            ))
        } else {
            Ok(())
        }
    }
}

fn abort_publication<T>(published: PublishedBackupSet<'_>, cause: Error) -> Result<T> {
    match published.rollback() {
        Ok(()) => Err(cause),
        Err(cleanup) => Err(cleanup),
    }
}

fn publish_backup_set<'a>(
    directory: &'a Directory,
    pending: PendingFile,
    name: &str,
    digest: &str,
    manifest: &BackupManifest,
    mut after_phase: impl FnMut(PublicationPhase) -> Result<()>,
) -> Result<PublishedBackupSet<'a>> {
    let mut published = PublishedBackupSet {
        directory,
        path: directory.path().join(name),
        members: Vec::with_capacity(3),
    };
    let result = (|| {
        published.members.push(pending.publish_tracked(name)?);
        after_phase(PublicationPhase::Dump)?;

        published.members.push(directory.publish_tracked(
            &format!("{name}.sha256"),
            format!("{digest}  {name}\n").as_bytes(),
        )?);
        after_phase(PublicationPhase::Checksum)?;

        // The manifest is the completion marker and is deliberately published last.
        published.members.push(directory.publish_tracked(
            &format!("{name}.manifest.json"),
            &manifest_payload(manifest)?,
        )?);
        after_phase(PublicationPhase::Manifest)
    })();
    match result {
        Ok(()) => Ok(published),
        Err(error) => abort_publication(published, error),
    }
}

struct VerifiedBackup {
    path: PathBuf,
    manifest: BackupManifest,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SchemaIdentity {
    pub epoch: String,
    pub baseline_version: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LedgerRecord {
    pub version: i32,
    pub name: String,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DatabaseState {
    pub database: String,
    pub server_address: String,
    pub server_port: u16,
    pub backup_role: String,
    pub schema_identity: Option<SchemaIdentity>,
    pub migration_ledger: Vec<LedgerRecord>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    pub format_version: u32,
    pub created_at: DateTime<Utc>,
    pub backup_file: String,
    pub backup_sha256: String,
    pub expected_baseline: LedgerRecord,
    pub database_state: DatabaseState,
}

const COMPACT_EPOCH: &str = "instagram-compact-1";
fn compact_baseline() -> LedgerRecord {
    LedgerRecord {
        version: 1,
        name: "compact-library".into(),
        sha256: probes::compact_digest().into(),
    }
}
fn manifest_baseline() -> LedgerRecord {
    compact_baseline()
}
fn manifest_version() -> u32 {
    2
}

fn validate_schema(state: &DatabaseState) -> Result<()> {
    if state
        .schema_identity
        .as_ref()
        .is_some_and(|identity| identity.epoch == COMPACT_EPOCH)
    {
        if state.database == "instagram_scrapper_db"
            && state.backup_role == DatabaseRole::Backup.name()
            && state
                .schema_identity
                .as_ref()
                .is_some_and(|identity| identity.baseline_version == 1)
            && state.migration_ledger == vec![compact_baseline()]
        {
            return Ok(());
        }
        return Err(Error::conflict("The compact backup identity is invalid."));
    }
    Err(Error::conflict(
        "The compact backup requires its explicit family identity.",
    ))
}

async fn database_state(
    transaction: &mut Transaction<'_, Postgres>,
    settings: &DeploymentSettings,
) -> Result<DatabaseState> {
    let compact: bool = sqlx::query_scalar(probes::COMPACT_MARKERS)
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup schema family could not be inspected."))?;
    if !compact {
        return Err(Error::conflict(
            "Compact backup requires the dedicated database.",
        ));
    }
    probes::verify_compact_identity(transaction).await?;
    let role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| Error::unavailable("The backup role identity could not be read."))?;
    if role != DatabaseRole::Backup.name() {
        return Err(Error::conflict("Unexpected compact backup role."));
    }
    let state = DatabaseState {
        database: settings.postgres_policy.database.clone(),
        server_address: settings.postgres_address.to_string(),
        server_port: settings.postgres_policy.port,
        backup_role: role,
        schema_identity: Some(SchemaIdentity {
            epoch: COMPACT_EPOCH.into(),
            baseline_version: 1,
        }),
        migration_ledger: vec![compact_baseline()],
    };
    validate_schema(&state)?;
    Ok(state)
}

fn checksum(path: &Path) -> Result<String> {
    checksum_file(path, open_private(path, MAX_BACKUP_BYTES)?)
}

fn checksum_file(path: &Path, mut file: std::fs::File) -> Result<String> {
    let before = file
        .metadata()
        .map_err(|_| Error::unavailable("The backup could not be inspected."))?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| Error::unavailable("The backup could not be hashed."))?;
        if count == 0 {
            break;
        }
        size += count as u64;
        if size > MAX_BACKUP_BYTES {
            return Err(Error::invalid("The backup exceeds its size bound."));
        }
        digest.update(&buffer[..count]);
    }
    let after = file
        .metadata()
        .map_err(|_| Error::unavailable("The backup could not be reinspected."))?;
    let binding = open_private(path, MAX_BACKUP_BYTES)?
        .metadata()
        .map_err(|_| Error::unavailable("The backup binding could not be reinspected."))?;
    if size != before.len()
        || before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || before.dev() != binding.dev()
        || before.ino() != binding.ino()
    {
        return Err(Error::conflict("The backup changed during hashing."));
    }
    file.sync_all()
        .map_err(|_| Error::unavailable("The backup could not be synchronized."))?;
    Ok(hex::encode(digest.finalize()))
}

fn manifest_payload(manifest: &BackupManifest) -> Result<Vec<u8>> {
    let mut payload = serde_json::to_vec(manifest)
        .map_err(|_| Error::internal("The backup manifest could not be serialized."))?;
    payload.push(b'\n');
    Ok(payload)
}

pub async fn restore_list(settings: &DeploymentSettings, path: &Path) -> Result<()> {
    if settings.postgres_policy.database != "instagram_scrapper_db" {
        return Err(Error::conflict(
            "Restore listing requires the matching backup family and database.",
        ));
    }
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::invalid("The backup filename is invalid."))?;
    let arguments = process::arguments(&[
        "run",
        "--rm",
        "--read-only",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "128",
        "--memory",
        "1g",
        "--network",
        &settings.postgres_client_network,
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,nodev,size=64m,mode=1777",
        "--user",
        &format!(
            "{}:{}",
            rustix::process::geteuid().as_raw(),
            rustix::process::getegid().as_raw()
        ),
        "--volume",
        &format!("{}:/backup:ro", settings.backup_directory.display()),
        &settings.postgres_client_image,
        "pg_restore",
        "--list",
        &format!("/backup/{filename}"),
    ]);
    process::docker(&arguments, Duration::from_secs(120)).await?;
    Ok(())
}

/// Who asked for a set. Only the schedule's own sets are ever pruned.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Operator,
    Schedule,
}

/// A verified scheduled set and the number of older ones that could not be proven whole.
pub struct ScheduledBackup {
    pub path: PathBuf,
    pub unverified_sets: usize,
    /// Remains of killed runs that this account could not clear.
    pub uncleared_leftovers: usize,
}

/// A backup an operator or a change procedure asked for. Nothing ever removes it.
pub async fn create(settings: &DeploymentSettings) -> Result<PathBuf> {
    Ok(create_set(settings, Origin::Operator).await?.path)
}

/// The daily backup: create, verify, then keep the newest seven scheduled sets.
pub async fn create_scheduled(settings: &DeploymentSettings) -> Result<ScheduledBackup> {
    create_set(settings, Origin::Schedule).await
}

async fn create_set(settings: &DeploymentSettings, origin: Origin) -> Result<ScheduledBackup> {
    if settings.postgres_policy.database != "instagram_scrapper_db" {
        return Err(Error::conflict(
            "Compact backup requires the dedicated database.",
        ));
    }
    let directory = Directory::open(&settings.backup_directory, true, true)?;
    directory.lock_exclusive()?;
    // A killed run cannot clean up after itself. Under the lock its remains are stale.
    let uncleared_leftovers =
        retention::remove_interrupted(&directory, &settings.postgres_policy.database);
    let temporary = probes::tempfile_directory(directory.path())?;
    let service = temporary.join("backup.conf");
    let database = &settings.postgres_policy.database;
    let name = match origin {
        Origin::Schedule => retention::scheduled_name(database, Utc::now()),
        Origin::Operator => format!(
            "{database}-{}-{}.dump",
            Utc::now().format("%Y%m%dT%H%M%SZ"),
            Uuid::new_v4()
        ),
    };
    let partial = format!("{name}.partial");
    let pending = directory.reserve_file(&partial)?;
    let pending_path = pending.path();
    let result = async {
        settings
            .database(DatabaseRole::Backup)?
            .write_service_file(&service, "scrapper_core")?;
        let pool = probes::pool(settings, DatabaseRole::Backup).await?;
        probes::verify_backup_role(&pool).await?;
        let mut transaction = pool
            .begin()
            .await
            .map_err(|_| Error::unavailable("The backup snapshot could not be opened."))?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(|_| Error::unavailable("The backup snapshot could not be made read-only."))?;
        sqlx::query("SET LOCAL statement_timeout='30s'")
            .execute(&mut *transaction)
            .await
            .map_err(|_| Error::unavailable("The backup query bound could not be set."))?;
        sqlx::query("SET LOCAL lock_timeout='5s'")
            .execute(&mut *transaction)
            .await
            .map_err(|_| Error::unavailable("The backup lock bound could not be set."))?;
        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
            .bind(schema::OPERATION_LOCK)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| Error::unavailable("The backup operation lock could not be checked."))?;
        if !locked {
            return Err(Error::conflict(
                "Another schema, backup or privilege operation is active.",
            ));
        }
        let state = database_state(&mut transaction, settings).await?;
        let snapshot: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| Error::unavailable("The backup snapshot could not be exported."))?;
        if snapshot.is_empty()
            || snapshot.len() > 128
            || !snapshot
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        {
            return Err(Error::unavailable(
                "The backup snapshot identity is invalid.",
            ));
        }
        let mut arguments = probes::postgres_client_arguments(settings, &service);
        arguments.extend([
            OsString::from("--volume"),
            OsString::from(format!("{}:/backup", directory.path().display())),
            OsString::from(&settings.postgres_client_image),
        ]);
        arguments.extend(process::arguments(&[
            "pg_dump",
            "--format=custom",
            "--create",
            "--compress=6",
            "--lock-wait-timeout=5s",
            &format!("--snapshot={snapshot}"),
            &format!("--file=/backup/{partial}"),
        ]));
        let dump = process::docker(&arguments, Duration::from_secs(1800)).await;
        transaction
            .rollback()
            .await
            .map_err(|_| Error::unavailable("The backup snapshot could not be released."))?;
        pool.close().await;
        dump?;
        restore_list(settings, &pending_path).await?;
        let digest = checksum_file(&pending_path, pending.open_verified(MAX_BACKUP_BYTES)?)?;
        let manifest = BackupManifest {
            format_version: manifest_version(),
            created_at: Utc::now(),
            backup_file: name.clone(),
            backup_sha256: digest.clone(),
            expected_baseline: manifest_baseline(),
            database_state: state,
        };
        let published =
            publish_backup_set(&directory, pending, &name, &digest, &manifest, |_| Ok(()))?;
        let path = published.path().to_owned();
        match verified_set(settings, &path).await {
            Ok(verified) => Ok(verified),
            Err(error) => abort_publication(published, error),
        }
    }
    .await;
    let _ = std::fs::remove_file(service);
    let _ = std::fs::remove_dir(temporary);
    let verified = result?;
    // Retention runs only now, so a failed backup leaves every older set in place.
    let unverified_sets = match origin {
        Origin::Schedule => retention::retain_newest(&directory, &verified)?,
        Origin::Operator => 0,
    };
    Ok(ScheduledBackup {
        path: verified.path,
        unverified_sets,
        uncleared_leftovers,
    })
}

pub async fn verify(settings: &DeploymentSettings, path: &Path) -> Result<PathBuf> {
    Ok(verified_set(settings, path).await?.path)
}

async fn verified_set(settings: &DeploymentSettings, path: &Path) -> Result<VerifiedBackup> {
    Directory::open(&settings.backup_directory, false, true)?;
    if path.parent() != Some(settings.backup_directory.as_path()) {
        return Err(Error::invalid(
            "The backup is outside the configured private directory.",
        ));
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::invalid("The backup filename is invalid."))?;
    if !name.starts_with(&format!("{}-", settings.postgres_policy.database))
        || !name.ends_with(".dump")
    {
        return Err(Error::invalid(
            "The backup filename does not match the database.",
        ));
    }
    let raw_manifest = read_private(
        &settings
            .backup_directory
            .join(format!("{name}.manifest.json")),
        1_048_576,
    )?;
    let manifest: BackupManifest = serde_json::from_slice(&raw_manifest)
        .map_err(|_| Error::invalid("The native backup manifest is malformed."))?;
    if manifest_payload(&manifest)? != raw_manifest
        || manifest.format_version != manifest_version()
        || manifest.backup_file != name
        || manifest.expected_baseline != manifest_baseline()
        || manifest
            .database_state
            .schema_identity
            .as_ref()
            .is_none_or(|identity| identity.epoch != COMPACT_EPOCH)
    {
        return Err(Error::invalid(
            "The native backup manifest identity or encoding is invalid.",
        ));
    }
    let age = Utc::now()
        .signed_duration_since(manifest.created_at)
        .num_seconds();
    if !(-300..=86400).contains(&age) {
        return Err(Error::invalid("The backup evidence is not fresh."));
    }
    if manifest.database_state.database != settings.postgres_policy.database
        || manifest.database_state.server_address != settings.postgres_address.to_string()
        || manifest.database_state.server_port != settings.postgres_policy.port
        || manifest.database_state.backup_role != DatabaseRole::Backup.name()
    {
        return Err(Error::invalid(
            "The native backup evidence belongs to another database endpoint.",
        ));
    }
    validate_schema(&manifest.database_state)?;
    let digest = checksum(path)?;
    let expected = format!("{digest}  {name}\n");
    if manifest.backup_sha256 != digest
        || read_private(
            &settings.backup_directory.join(format!("{name}.sha256")),
            1024,
        )? != expected.as_bytes()
    {
        return Err(Error::conflict(
            "The backup checksum does not match its immutable evidence.",
        ));
    }
    restore_list(settings, path).await?;
    Ok(VerifiedBackup {
        path: path.to_owned(),
        manifest,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact_backup_requires_exact_named_family_identity() {
        let mut value = super::DatabaseState {
            database: "instagram_scrapper_db".into(),
            server_address: "192.0.2.1".into(),
            server_port: 5432,
            backup_role: "instagram_backup".into(),
            schema_identity: Some(super::SchemaIdentity {
                epoch: super::COMPACT_EPOCH.into(),
                baseline_version: 1,
            }),
            migration_ledger: vec![super::compact_baseline()],
        };
        assert!(super::validate_schema(&value).is_ok());
        value.migration_ledger[0].sha256 = "wrong".into();
        assert!(super::validate_schema(&value).is_err());
        value.migration_ledger = vec![super::compact_baseline()];
        value.database = "instagram_scrapper".into();
        assert!(super::validate_schema(&value).is_err());
        value.database = "instagram_scrapper_db".into();
        value.backup_role = "instagram_runtime".into();
        assert!(super::validate_schema(&value).is_err());
        value.backup_role = "instagram_backup".into();
        value.schema_identity = None;
        value.migration_ledger.clear();
        assert!(super::validate_schema(&value).is_err());
    }

    use super::*;
    use sha2::{Digest, Sha256};

    fn state() -> DatabaseState {
        DatabaseState {
            database: "instagram_scrapper_db".into(),
            server_address: "192.0.2.1".into(),
            server_port: 5432,
            backup_role: "instagram_backup".into(),
            schema_identity: Some(SchemaIdentity {
                epoch: COMPACT_EPOCH.into(),
                baseline_version: 1,
            }),
            migration_ledger: vec![compact_baseline()],
        }
    }
    #[test]
    fn native_manifest_denies_unknown_fields_and_duplicate_identity() {
        let manifest = BackupManifest {
            format_version: 1,
            created_at: Utc::now(),
            backup_file: "media-proof.dump".into(),
            backup_sha256: "1".repeat(64),
            expected_baseline: compact_baseline(),
            database_state: state(),
        };
        let mut value = serde_json::to_value(manifest).unwrap();
        value["unexpected"] = "private-marker".into();
        assert!(serde_json::from_value::<BackupManifest>(value).is_err());
    }

    fn publication_fixture(
        directory: &Directory,
        name: &str,
    ) -> (PendingFile, String, BackupManifest) {
        let payload = b"bounded-backup-publication-fixture";
        let pending = directory.reserve_file(&format!("{name}.partial")).unwrap();
        std::fs::write(pending.path(), payload).unwrap();
        let digest = hex::encode(Sha256::digest(payload));
        let manifest = BackupManifest {
            format_version: 1,
            created_at: Utc::now(),
            backup_file: name.to_owned(),
            backup_sha256: digest.clone(),
            expected_baseline: compact_baseline(),
            database_state: state(),
        };
        (pending, digest, manifest)
    }

    #[test]
    fn publication_failures_remove_only_the_current_backup_set() {
        for failure in [
            PublicationPhase::Dump,
            PublicationPhase::Checksum,
            PublicationPhase::Manifest,
        ] {
            let temporary = tempfile::tempdir().unwrap();
            let directory = Directory::open(
                &temporary.path().canonicalize().unwrap().join("private"),
                true,
                true,
            )
            .unwrap();
            let unrelated = directory.publish("retained-proof", b"preserve-me").unwrap();
            let name = format!("media-20261031T000000Z-{}.dump", Uuid::new_v4());
            let (pending, digest, manifest) = publication_fixture(&directory, &name);
            let result =
                publish_backup_set(&directory, pending, &name, &digest, &manifest, |phase| {
                    if phase == failure {
                        Err(Error::unavailable("Injected publication failure."))
                    } else {
                        Ok(())
                    }
                });
            assert!(result.is_err());
            assert_eq!(std::fs::read(&unrelated).unwrap(), b"preserve-me");
            assert!(!directory.path().join(&name).exists());
            assert!(!directory.path().join(format!("{name}.sha256")).exists());
            assert!(
                !directory
                    .path()
                    .join(format!("{name}.manifest.json"))
                    .exists()
            );
            let names: Vec<_> = std::fs::read_dir(directory.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, [std::ffi::OsString::from("retained-proof")]);
        }
    }

    #[test]
    fn complete_backup_publication_orders_manifest_last() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = Directory::open(
            &temporary.path().canonicalize().unwrap().join("private"),
            true,
            true,
        )
        .unwrap();
        let name = format!("media-20261031T000000Z-{}.dump", Uuid::new_v4());
        let (pending, digest, manifest) = publication_fixture(&directory, &name);
        let mut phases = Vec::new();
        let published =
            publish_backup_set(&directory, pending, &name, &digest, &manifest, |phase| {
                phases.push(phase);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            phases,
            [
                PublicationPhase::Dump,
                PublicationPhase::Checksum,
                PublicationPhase::Manifest
            ]
        );
        assert!(published.path().exists());
        published.rollback().unwrap();
        assert!(
            std::fs::read_dir(directory.path())
                .unwrap()
                .next()
                .is_none()
        );
    }
}
