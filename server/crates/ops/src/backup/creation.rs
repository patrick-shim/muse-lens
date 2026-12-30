//! Makes a set: dump, check, publish, verify, then keep the newest of its kind.
use super::{names::Kind, *};

/// Who asked for a set. Only the sets of the schedule and of updates are ever pruned.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Operator,
    /// Right before a change of the database. It is copied to the second folder as well.
    Change,
    /// Before a new version is installed. It is copied as well.
    Update,
    Schedule,
}
/// A verified set, and what is worth telling about it.
pub struct MadeBackup {
    pub path: PathBuf,
    /// Only the recovery key opens it.
    pub locked: bool,
    /// Older ones of its kind that could not be proven whole.
    pub unverified_sets: usize,
    /// Remains of killed runs that this account could not clear.
    pub uncleared_leftovers: usize,
    /// Whether the server can see when this backup was made.
    pub noted: bool,
}
/// A backup an operator asked for. Nothing ever removes it.
pub async fn create(settings: &DeploymentSettings) -> Result<MadeBackup> {
    create_set(settings, Origin::Operator).await
}
/// The one that a change of the database goes back to. Nothing removes it here either. The
/// change waits for it, so copying it is left to a later step.
pub async fn create_before_change(settings: &DeploymentSettings) -> Result<MadeBackup> {
    create_set(settings, Origin::Change).await
}
/// The daily backup: create, verify, then keep the newest scheduled sets.
pub async fn create_scheduled(settings: &DeploymentSettings) -> Result<MadeBackup> {
    create_set(settings, Origin::Schedule).await
}
/// The one before a new version of the server: create, verify, then keep the newest of these. They
/// are counted apart, so a day with many versions takes nothing from the daily ones.
pub async fn create_before_update(settings: &DeploymentSettings) -> Result<MadeBackup> {
    create_set(settings, Origin::Update).await
}
async fn create_set(settings: &DeploymentSettings, origin: Origin) -> Result<MadeBackup> {
    let directory = Directory::open(&settings.backup_directory, true, true)?;
    let alone = directory.lock_exclusive();
    if alone.is_err() {
        // The copy to another disk may take long or hang, and no backup waits for it.
        directory.lock_shared()?;
    }
    // A killed run cannot clean up after itself. Only alone its remains are surely stale.
    let uncleared_leftovers = if alone.is_ok() {
        retention::remove_interrupted(&directory, &settings.postgres_policy.database)
    } else {
        0
    };
    let temporary = probes::tempfile_directory(directory.path())?;
    let service = temporary.join("backup.conf");
    let database = &settings.postgres_policy.database;
    let name = match origin {
        Origin::Schedule => Kind::Scheduled.name(database, Utc::now()),
        Origin::Change => Kind::BeforeChange.name(database, Utc::now()),
        Origin::Update => Kind::BeforeUpdate.name(database, Utc::now()),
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
            .write_service_file(&service, "muselens_core")?;
        let keys = Keys::of(settings)?;
        let locked_to = keys.locked_to();
        if locked_to.is_none() && any_locked(&directory)? {
            // An open backup is better than none, but nobody may believe that it is locked.
            tracing::error!(
                event = "backup_not_locked",
                "Older backups are locked, but the recovery key is gone from this server: the new backup is NOT locked. Enter the key that you kept: muselens-ops recovery-key --enter-file FILE"
            );
        }
        let kept = kept_settings::collect(settings, &keys).unwrap_or_else(|error| {
            tracing::warn!(event="settings_not_kept",stage="backup",detail=%error.message,"The backup has the records, but not the settings of the server");
            None
        });
        let state = copy_database(settings, &service, keys, pending.writer()?).await?;
        read_through(settings, &pending_path).await?;
        let digest = checksum_file(&pending_path, pending.open_verified(MAX_BACKUP_BYTES)?)?;
        let manifest = BackupManifest {
            format_version: BackupManifest::version(locked_to.as_ref()),
            created_at: Utc::now(),
            backup_file: name.clone(),
            backup_sha256: digest.clone(),
            expected_baseline: compact_baseline(),
            database_state: state,
            locked_to,
            settings: kept,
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
        // Beside a copy that still runs the next one removes them.
        Origin::Schedule | Origin::Update if alone.is_ok() => {
            retention::retain_newest(&directory, &verified, settings.backup_keep)?
        }
        _ => 0,
    };
    // The server says so when this grows old. A backup is no less whole without the note.
    let noted = settings.updates().is_some_and(|shelf| {
        shelf
            .note_backup(
                &verified.manifest.created_at.into(),
                verified.manifest.locked_to.is_some(),
            )
            .is_ok()
    });
    Ok(MadeBackup {
        path: verified.path,
        locked: verified.manifest.locked_to.is_some(),
        unverified_sets,
        uncleared_leftovers,
        noted,
    })
}
/// Whether a set that lies here is locked, by what its manifest says.
fn any_locked(directory: &Directory) -> Result<bool> {
    #[derive(Deserialize)]
    struct Lock {
        locked_to: Option<String>,
    }
    Ok(bound::names(directory)?
        .iter()
        .filter(|name| name.ends_with(".dump.manifest.json"))
        .filter_map(|name| read_private(&directory.path().join(name), 1_048_576).ok())
        .filter_map(|text| serde_json::from_slice::<Lock>(&text).ok())
        .any(|lock| lock.locked_to.is_some()))
}
