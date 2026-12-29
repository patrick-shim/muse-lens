//! Is a set whole, fresh, and of this database?
use super::*;

pub(super) struct VerifiedBackup {
    pub(super) path: PathBuf,
    pub(super) manifest: BackupManifest,
}
pub async fn restore_list(settings: &DeploymentSettings, path: &Path) -> Result<()> {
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
pub async fn verify(settings: &DeploymentSettings, path: &Path) -> Result<PathBuf> {
    Ok(verified_set(settings, path).await?.path)
}
/// A set that is whole, of this database now: fresh, and made where the settings point.
pub(super) async fn verified_set(
    settings: &DeploymentSettings,
    path: &Path,
) -> Result<VerifiedBackup> {
    let set = whole_set(settings, path).await?;
    let manifest = &set.manifest;
    let age = Utc::now()
        .signed_duration_since(manifest.created_at)
        .num_seconds();
    if !(-300..=86400).contains(&age) {
        return Err(Error::invalid("The backup evidence is not fresh."));
    }
    if manifest.database_state.server_address != settings.postgres_address.to_string()
        || manifest.database_state.server_port != settings.postgres_policy.port
    {
        return Err(Error::invalid(
            "The native backup evidence belongs to another database endpoint.",
        ));
    }
    Ok(set)
}
/// A set that is whole and of a database with this name and schema, however old and wherever
/// that database was.
pub(super) async fn whole_set(
    settings: &DeploymentSettings,
    path: &Path,
) -> Result<VerifiedBackup> {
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
        || manifest.format_version != MANIFEST_VERSION
        || manifest.backup_file != name
        || manifest.expected_baseline.name != compact_baseline().name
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
    // Whole as it may be, this program knows another structure of the database.
    if manifest.expected_baseline != compact_baseline() {
        return Err(Error::conflict(
            "The backup is of another database version. Use the program of the release that made it.",
        ));
    }
    if manifest.database_state.database != settings.postgres_policy.database
        || manifest.database_state.backup_role != DatabaseRole::Backup.name()
    {
        return Err(Error::invalid(
            "The native backup evidence belongs to another database.",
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
