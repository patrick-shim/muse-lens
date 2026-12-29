//! Bounded retention for the sets the daily schedule made, run only after a new one is verified.
//!
//! Only dumps named `<database>-scheduled-<time>-<uuid>.dump` and their two sidecars are ever
//! considered. Manual backups and those from before a change, directories and every other entry are left
//! alone. A scheduled set that cannot be proven whole is neither counted nor removed.

use std::{
    collections::BTreeSet,
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
};

use chrono::{DateTime, NaiveDateTime, Utc};
use muselens_core::{Error, Result};
use rustix::fs::{AtFlags, Dir, Mode, OFlags};
use uuid::Uuid;

use super::{
    BackupManifest, COMPACT_EPOCH, MANIFEST_VERSION, MAX_BACKUP_BYTES, VerifiedBackup,
    checksum_file, manifest_payload,
};
use crate::filesystem::Directory;

const MANIFEST_LIMIT: u64 = 1_048_576;

pub(super) struct BoundFile {
    name: String,
    pub(super) descriptor: File,
    metadata: Metadata,
}

impl BoundFile {
    pub(super) fn open(directory: &Directory, name: String) -> Result<Self> {
        let descriptor = File::from(
            rustix::fs::openat(
                directory.descriptor(),
                name.as_str(),
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| Error::invalid("A backup retention entry cannot be opened safely."))?,
        );
        let metadata = descriptor
            .metadata()
            .map_err(|_| Error::invalid("A backup retention entry cannot be inspected."))?;
        let limit = if name.ends_with(".manifest.json") {
            MANIFEST_LIMIT
        } else if name.ends_with(".sha256") {
            1024
        } else {
            MAX_BACKUP_BYTES
        };
        if !metadata.is_file()
            || metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o7777 != 0o600
            || metadata.nlink() != 1
            || metadata.len() == 0
            || metadata.len() > limit
            || metadata.dev() != directory.device()?
        {
            return Err(Error::invalid(
                "Backup retention requires bounded, owner-only regular files without links.",
            ));
        }
        Ok(Self {
            name,
            descriptor,
            metadata,
        })
    }

    pub(super) fn verify(&self, directory: &Directory) -> Result<()> {
        let current = Self::open(directory, self.name.clone())?;
        let before = &self.metadata;
        let after = &current.metadata;
        let retained = self.descriptor.metadata().map_err(|_| {
            Error::unavailable("A retained backup descriptor cannot be reinspected.")
        })?;
        for observed in [after, &retained] {
            if before.dev() != observed.dev()
                || before.ino() != observed.ino()
                || before.len() != observed.len()
                || before.uid() != observed.uid()
                || before.gid() != observed.gid()
                || before.mode() != observed.mode()
                || before.nlink() != observed.nlink()
                || before.mtime() != observed.mtime()
                || before.mtime_nsec() != observed.mtime_nsec()
                || before.ctime() != observed.ctime()
                || before.ctime_nsec() != observed.ctime_nsec()
            {
                return Err(Error::conflict(
                    "A backup retention entry changed after validation.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn read_small(&self, directory: &Directory) -> Result<Vec<u8>> {
        if self.metadata.len() > MANIFEST_LIMIT {
            return Err(Error::invalid(
                "The backup retention metadata is oversized.",
            ));
        }
        let mut payload = Vec::new();
        (&self.descriptor)
            .take(MANIFEST_LIMIT + 1)
            .read_to_end(&mut payload)
            .map_err(|_| Error::unavailable("Backup retention metadata cannot be read."))?;
        self.verify(directory)?;
        if payload.len() as u64 != self.metadata.len() {
            return Err(Error::conflict(
                "Backup retention metadata changed while reading.",
            ));
        }
        Ok(payload)
    }
}

pub(super) fn names(directory: &Directory) -> Result<BTreeSet<String>> {
    let entries = Dir::read_from(directory.descriptor())
        .map_err(|_| Error::unavailable("The backup directory cannot be enumerated."))?;
    let mut names = BTreeSet::new();
    for entry in entries {
        let entry = entry
            .map_err(|_| Error::unavailable("A backup directory entry cannot be enumerated."))?;
        // A name that is not UTF-8 is never one of ours.
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if name != "." && name != ".." {
            names.insert(name.to_owned());
        }
    }
    Ok(names)
}

/// The sets that a program made by itself. Each kind is counted on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Scheduled,
    BeforeChange,
}
impl Kind {
    pub(super) const ALL: [Self; 2] = [Self::Scheduled, Self::BeforeChange];
    fn prefix(self, database: &str) -> String {
        match self {
            Self::Scheduled => format!("{database}-scheduled-"),
            Self::BeforeChange => format!("{database}-before-change-"),
        }
    }
    pub(super) fn name(self, database: &str, created_at: DateTime<Utc>) -> String {
        format!(
            "{}{}-{}.dump",
            self.prefix(database),
            created_at.format("%Y%m%dT%H%M%SZ"),
            Uuid::new_v4()
        )
    }
    pub(super) fn of(name: &str, database: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| is_dump(name, &kind.prefix(database)))
    }
}

/// The dump that a file of a set belongs to.
pub(super) fn set_of(name: &str) -> &str {
    name.strip_suffix(".manifest.json")
        .or_else(|| name.strip_suffix(".sha256"))
        .unwrap_or(name)
}

fn is_scheduled_dump(name: &str, database: &str) -> bool {
    Kind::of(name, database) == Some(Kind::Scheduled)
}
fn is_dump(name: &str, prefix: &str) -> bool {
    let Some((timestamp, identity)) = name
        .strip_prefix(prefix)
        .and_then(|tail| tail.strip_suffix(".dump"))
        .and_then(|tail| tail.split_once('-'))
    else {
        return false;
    };
    timestamp.len() == 16
        && NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ").is_ok()
        && Uuid::parse_str(identity).is_ok_and(|value| value.to_string() == identity)
}

/// A set made before a schema change stays a valid backup, so the compact schema digest
/// it recorded need not be the one of this build.
fn same_family(manifest: &BackupManifest, newest: &BackupManifest) -> bool {
    let identity = &manifest.database_state;
    let expected = &newest.database_state;
    if manifest.format_version != MANIFEST_VERSION
        || identity.database != expected.database
        || identity.server_address != expected.server_address
        || identity.server_port != expected.server_port
        || identity.backup_role != expected.backup_role
    {
        return false;
    }

    let recorded = &manifest.expected_baseline;
    identity
        .schema_identity
        .as_ref()
        .is_some_and(|value| value.epoch == COMPACT_EPOCH && value.baseline_version == 1)
        && recorded.version == 1
        && recorded.name == newest.expected_baseline.name
        && recorded.sha256.len() == 64
        && recorded.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        && identity.migration_ledger == [recorded.clone()]
}

/// One scheduled set whose three members were proven to belong together.
struct VerifiedSet {
    created_at: DateTime<Utc>,
    name: String,
    /// The dump goes first: an interrupted removal then strands only small sidecars.
    members: [BoundFile; 3],
}

impl VerifiedSet {
    fn inspect(directory: &Directory, name: &str, newest: &BackupManifest) -> Result<Self> {
        let dump = BoundFile::open(directory, name.to_owned())?;
        let manifest = BoundFile::open(directory, format!("{name}.manifest.json"))?;
        let checksum = BoundFile::open(directory, format!("{name}.sha256"))?;
        let raw = manifest.read_small(directory)?;
        let parsed: BackupManifest = serde_json::from_slice(&raw)
            .map_err(|_| Error::invalid("A backup retention manifest is invalid."))?;
        if manifest_payload(&parsed)? != raw
            || parsed.backup_file != name
            || !same_family(&parsed, newest)
        {
            return Err(Error::conflict(
                "Backup retention found a foreign or ambiguous set.",
            ));
        }
        let digest = checksum_file(
            &directory.path().join(name),
            dump.descriptor.try_clone().map_err(|_| {
                Error::unavailable("A backup retention descriptor cannot be retained.")
            })?,
        )?;
        if parsed.backup_sha256 != digest
            || checksum.read_small(directory)? != format!("{digest}  {name}\n").as_bytes()
        {
            return Err(Error::conflict("A backup retention checksum is invalid."));
        }
        Ok(Self {
            created_at: parsed.created_at,
            name: name.to_owned(),
            members: [dump, manifest, checksum],
        })
    }

    fn verify(&self, directory: &Directory) -> Result<()> {
        for member in &self.members {
            member.verify(directory)?;
        }
        Ok(())
    }
}

struct Plan {
    keep: Vec<VerifiedSet>,
    remove: Vec<VerifiedSet>,
    unverified: usize,
}

impl Plan {
    fn prepare(directory: &Directory, verified: &VerifiedBackup, count: usize) -> Result<Self> {
        directory.verify_binding()?;
        let database = &verified.manifest.database_state.database;
        let newest = verified
            .path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| Error::invalid("The verified backup filename is invalid."))?;
        if verified.path.parent() != Some(directory.path()) || !is_scheduled_dump(newest, database)
        {
            return Err(Error::invalid(
                "Retention follows only a scheduled backup in its own directory.",
            ));
        }
        let mut bases = BTreeSet::new();
        for name in names(directory)? {
            let base = set_of(&name);
            if is_scheduled_dump(base, database) {
                bases.insert(base.to_owned());
            }
        }
        bases.remove(newest);
        let mut keep = vec![VerifiedSet::inspect(directory, newest, &verified.manifest)?];
        let mut older = Vec::new();
        let mut unverified = 0;
        for base in bases {
            match VerifiedSet::inspect(directory, &base, &verified.manifest) {
                Ok(set) => older.push(set),
                Err(_) => unverified += 1,
            }
        }
        // Newest first. The set just verified keeps its place even if the clock went back.
        older.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        let remove = older.split_off(older.len().min(count.saturating_sub(1)));
        keep.append(&mut older);
        Ok(Self {
            keep,
            remove,
            unverified,
        })
    }

    fn remove_superseded(self, directory: &Directory) -> Result<usize> {
        // Reinspect everything planned before the first unlink.
        directory.verify_binding()?;
        for set in self.keep.iter().chain(&self.remove) {
            set.verify(directory)?;
        }
        for member in self.remove.iter().flat_map(|set| &set.members) {
            directory.verify_binding()?;
            member.verify(directory)?;
            rustix::fs::unlinkat(
                directory.descriptor(),
                member.name.as_str(),
                AtFlags::empty(),
            )
            .map_err(|_| Error::unavailable("A superseded backup could not be removed."))?;
            directory.descriptor().sync_all().map_err(|_| {
                Error::unavailable("Backup retention deletion could not be synchronized.")
            })?;
        }
        for set in &self.keep {
            set.verify(directory)?;
        }
        Ok(self.unverified)
    }
}

/// Removes what a killed run left: unfinished scheduled dumps, which are not backups, and
/// the private working folder that holds a copy of the backup credential. Call only while
/// holding the directory lock. Unfinished manual dumps are not the schedule's to remove.
/// Clearing is best effort and returns how many leftovers stayed: an entry this account
/// cannot remove must never stop a new backup.
pub(super) fn remove_interrupted(directory: &Directory, database: &str) -> usize {
    let Ok(entries) = directory.verify_binding().and_then(|()| names(directory)) else {
        return 0;
    };
    entries
        .into_iter()
        .filter(|name| remove_leftover(directory, database, name).is_err())
        .count()
}

/// Ignores every entry that is not one of the two leftovers.
fn remove_leftover(directory: &Directory, database: &str, name: &str) -> Result<()> {
    if name
        .strip_suffix(".partial")
        .is_some_and(|base| Kind::of(base, database).is_some())
    {
        let partial = File::from(open_entry(directory.descriptor(), name)?);
        if !owned_regular_file(&partial) {
            return Err(Error::conflict(
                "An interrupted dump is not safe to remove.",
            ));
        }
        unlink(directory.descriptor(), name, AtFlags::empty())?;
    } else if name
        .strip_prefix(".operation-")
        .is_some_and(|id| Uuid::parse_str(id).is_ok_and(|value| value.to_string() == id))
    {
        let working = Directory::open(&directory.path().join(name), false, true)?;
        let inside = names(&working)?;
        if inside.iter().any(|entry| entry != "backup.conf") {
            return Err(Error::conflict("A working folder holds something else."));
        }
        for entry in &inside {
            unlink(working.descriptor(), entry, AtFlags::empty())?;
        }
        unlink(directory.descriptor(), name, AtFlags::REMOVEDIR)?;
    }
    Ok(())
}

fn open_entry(parent: &File, name: &str) -> Result<rustix::fd::OwnedFd> {
    rustix::fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("An interrupted backup entry cannot be opened safely."))
}

fn owned_regular_file(file: &File) -> bool {
    file.metadata().is_ok_and(|metadata| {
        metadata.is_file()
            && metadata.uid() == rustix::process::geteuid().as_raw()
            && metadata.nlink() == 1
    })
}

fn unlink(parent: &File, name: &str, flags: AtFlags) -> Result<()> {
    rustix::fs::unlinkat(parent, name, flags)
        .and_then(|()| rustix::fs::fsync(parent))
        .map_err(|_| Error::unavailable("An interrupted backup entry could not be removed."))
}

/// Keeps the newest `count`. Returns how many scheduled sets were left in place because they
/// could not be proven whole.
pub(super) fn retain_newest(
    directory: &Directory,
    verified: &VerifiedBackup,
    count: usize,
) -> Result<usize> {
    Plan::prepare(directory, verified, count)?.remove_superseded(directory)
}

#[cfg(test)]
mod tests {
    use super::super::LedgerRecord;
    use super::super::{DatabaseState, SchemaIdentity, compact_baseline};
    use super::*;
    use chrono::Duration;
    use sha2::{Digest, Sha256};
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        path::Path,
    };

    const RETAINED_SETS: usize = 7;

    fn database() -> &'static str {
        "muselens_db"
    }

    fn directory() -> (tempfile::TempDir, Directory) {
        let temporary = tempfile::tempdir().unwrap();
        let directory = Directory::open(
            &temporary.path().canonicalize().unwrap().join("private"),
            true,
            true,
        )
        .unwrap();
        (temporary, directory)
    }

    fn write_set(directory: &Directory, name: String, created_at: DateTime<Utc>) -> VerifiedBackup {
        let payload = format!("synthetic-owned-backup-{}", Uuid::new_v4());
        let digest = hex::encode(Sha256::digest(payload.as_bytes()));
        let epoch = COMPACT_EPOCH;
        let manifest = BackupManifest {
            format_version: MANIFEST_VERSION,
            created_at,
            backup_file: name.clone(),
            backup_sha256: digest.clone(),
            expected_baseline: compact_baseline(),
            database_state: DatabaseState {
                database: database().into(),
                server_address: "192.0.2.1".into(),
                server_port: 5432,
                backup_role: "muselens_backup".into(),
                schema_identity: Some(SchemaIdentity {
                    epoch: epoch.into(),
                    baseline_version: 1,
                }),
                migration_ledger: vec![compact_baseline()],
            },
        };
        let path = directory.publish(&name, payload.as_bytes()).unwrap();
        directory
            .publish(
                &format!("{name}.manifest.json"),
                &manifest_payload(&manifest).unwrap(),
            )
            .unwrap();
        directory
            .publish(
                &format!("{name}.sha256"),
                format!("{digest}  {name}\n").as_bytes(),
            )
            .unwrap();
        VerifiedBackup { path, manifest }
    }

    fn seed(directory: &Directory, seconds_ago: i64) -> VerifiedBackup {
        let created_at = Utc::now() - Duration::seconds(seconds_ago);
        write_set(
            directory,
            Kind::Scheduled.name(database(), created_at),
            created_at,
        )
    }

    fn seed_manual(directory: &Directory, seconds_ago: i64) -> VerifiedBackup {
        let created_at = Utc::now() - Duration::seconds(seconds_ago);
        let name = format!(
            "{}-{}-{}.dump",
            database(),
            created_at.format("%Y%m%dT%H%M%SZ"),
            Uuid::new_v4()
        );
        write_set(directory, name, created_at)
    }

    fn complete(set: &VerifiedBackup) -> bool {
        ["", ".manifest.json", ".sha256"]
            .iter()
            .all(|suffix| Path::new(&format!("{}{suffix}", set.path.display())).exists())
    }

    fn rewrite(set: &VerifiedBackup, change: impl FnOnce(&mut BackupManifest)) {
        let mut manifest = set.manifest.clone();
        change(&mut manifest);
        std::fs::write(
            format!("{}.manifest.json", set.path.display()),
            manifest_payload(&manifest).unwrap(),
        )
        .unwrap();
    }

    /// Seven whole older sets behind a new one, so any counted set forces one removal.
    fn full(directory: &Directory) -> Vec<VerifiedBackup> {
        (0..=RETAINED_SETS as i64)
            .map(|step| seed(directory, step * 10))
            .collect()
    }

    #[test]
    fn retention_keeps_only_the_newest_bounded_scheduled_sets() {
        let (_temporary, directory) = directory();
        // Index 0 is the newest; every older set is one step further back.
        let sets: Vec<VerifiedBackup> = (0..RETAINED_SETS as i64 + 3)
            .map(|step| seed(&directory, step * 10))
            .collect();
        assert_eq!(
            retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
            0
        );
        for (index, set) in sets.iter().enumerate() {
            assert_eq!(complete(set), index < RETAINED_SETS, "set {index}");
        }
        assert_eq!(names(&directory).unwrap().len(), RETAINED_SETS * 3);
    }

    #[test]
    fn retention_with_fewer_sets_than_the_bound_removes_nothing() {
        let (_temporary, directory) = directory();
        let first = seed(&directory, 20);
        let second = seed(&directory, 10);
        let newest = seed(&directory, 0);
        assert_eq!(
            retain_newest(&directory, &newest, RETAINED_SETS).unwrap(),
            0
        );
        assert!(complete(&first) && complete(&second) && complete(&newest));
        assert_eq!(names(&directory).unwrap().len(), 9);
    }

    #[test]
    fn manual_backups_and_unrelated_entries_are_never_touched_or_counted() {
        let (_temporary, directory) = directory();
        let manual: Vec<VerifiedBackup> = (0..RETAINED_SETS as i64 + 2)
            .map(|step| seed_manual(&directory, 100_000 + step))
            .collect();
        directory
            .publish(".interrupted.partial", b"partial")
            .unwrap();
        directory.publish("notes.txt", b"keep").unwrap();
        let before_change = Directory::open(
            &directory.path().join("backups-before-photo-hashes"),
            true,
            true,
        )
        .unwrap();
        let guarded = seed_manual(&before_change, 200_000);
        // A copy of a scheduled set placed below the directory is not ours to prune either.
        let nested = seed(&before_change, 300_000);
        let sets = full(&directory);
        assert_eq!(
            retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
            0
        );
        assert!(!sets[RETAINED_SETS].path.exists());
        assert!(manual.iter().all(complete));
        assert!(complete(&guarded) && complete(&nested));
        assert!(directory.path().join(".interrupted.partial").exists());
        assert!(directory.path().join("notes.txt").exists());
    }

    #[test]
    fn a_manual_backup_cannot_start_retention() {
        let (_temporary, directory) = directory();
        let sets = full(&directory);
        let manual = seed_manual(&directory, 0);
        assert!(retain_newest(&directory, &manual, RETAINED_SETS).is_err());
        assert!(sets.iter().all(complete));
    }

    #[test]
    fn unprovable_sets_are_kept_and_do_not_take_a_verified_slot() {
        for kind in 0..6 {
            let (temporary, directory) = directory();
            let sets = full(&directory);
            let damaged = seed(&directory, 5);
            let outside = temporary.path().join("outside");
            match kind {
                0 => std::fs::remove_file(format!("{}.sha256", damaged.path.display())).unwrap(),
                1 => std::fs::write(&damaged.path, b"tampered-owned-backup").unwrap(),
                2 => rewrite(&damaged, |manifest| {
                    manifest.database_state.server_address = "192.0.2.2".into();
                }),
                3 => {
                    std::fs::rename(&damaged.path, &outside).unwrap();
                    symlink(&outside, &damaged.path).unwrap();
                }
                4 => std::fs::hard_link(&damaged.path, &outside).unwrap(),
                _ => {
                    std::fs::set_permissions(&damaged.path, std::fs::Permissions::from_mode(0o604))
                        .unwrap()
                }
            }
            assert_eq!(
                retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
                1,
                "{kind}"
            );
            assert!(damaged.path.exists(), "{kind}");
            // Seven proven sets stay; only the eighth proven one goes.
            assert!(sets[..RETAINED_SETS].iter().all(complete), "{kind}");
            assert!(!sets[RETAINED_SETS].path.exists(), "{kind}");
        }
    }

    #[test]
    fn a_damaged_new_set_prevents_any_removal() {
        let (_temporary, directory) = directory();
        let sets = full(&directory);
        std::fs::write(&sets[0].path, b"tampered-owned-backup").unwrap();
        assert!(retain_newest(&directory, &sets[0], RETAINED_SETS).is_err());
        assert!(sets.iter().all(complete));
    }

    #[test]
    fn a_clock_that_went_back_never_removes_the_new_set() {
        let (_temporary, directory) = directory();
        let newest = seed(&directory, 0);
        let ahead: Vec<VerifiedBackup> = (1..=RETAINED_SETS as i64)
            .map(|step| seed(&directory, -step * 10))
            .collect();
        retain_newest(&directory, &newest, RETAINED_SETS).unwrap();
        assert!(complete(&newest));
        assert_eq!(names(&directory).unwrap().len(), RETAINED_SETS * 3);
        assert!(!ahead[0].path.exists());
    }

    #[test]
    fn sets_from_before_a_schema_change_are_still_bounded() {
        let (_temporary, directory) = directory();
        let sets = full(&directory);
        for set in &sets[1..] {
            rewrite(set, |manifest| {
                let earlier = LedgerRecord {
                    sha256: "1".repeat(64),
                    ..manifest.expected_baseline.clone()
                };
                manifest.expected_baseline = earlier.clone();
                manifest.database_state.migration_ledger = vec![earlier];
            });
        }
        assert_eq!(
            retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
            0
        );
        assert!(sets[..RETAINED_SETS].iter().all(complete));
        assert!(!sets[RETAINED_SETS].path.exists());
    }

    #[test]
    fn a_planned_file_replaced_before_removal_refuses_before_any_unlink() {
        let (temporary, directory) = directory();
        let sets = full(&directory);
        let oldest = &sets[RETAINED_SETS];
        let plan = Plan::prepare(&directory, &sets[0], RETAINED_SETS).unwrap();
        std::fs::rename(&oldest.path, temporary.path().join("moved-original")).unwrap();
        directory
            .publish(
                oldest.path.file_name().unwrap().to_str().unwrap(),
                b"replacement",
            )
            .unwrap();
        assert!(plan.remove_superseded(&directory).is_err());
        assert!(sets.iter().all(complete));
    }

    #[test]
    fn only_the_remains_of_interrupted_runs_are_removed() {
        let (_temporary, directory) = directory();
        let kept = seed(&directory, 0);
        let scheduled = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
        let manual = format!(
            "{}-20261031T000000Z-{}.dump.partial",
            database(),
            Uuid::new_v4()
        );
        directory.publish(&scheduled, b"half a dump").unwrap();
        directory.publish(&manual, b"half a dump").unwrap();
        let working = format!(".operation-{}", Uuid::new_v4());
        Directory::open(&directory.path().join(&working), true, true)
            .unwrap()
            .publish("backup.conf", b"private")
            .unwrap();
        let foreign = format!(".operation-{}", Uuid::new_v4());
        Directory::open(&directory.path().join(&foreign), true, true)
            .unwrap()
            .publish("something-else", b"keep")
            .unwrap();
        // The folder holding something else is reported, not touched.
        assert_eq!(remove_interrupted(&directory, database()), 1);
        let left = names(&directory).unwrap();
        assert!(!left.contains(&scheduled) && !left.contains(&working));
        assert!(left.contains(&manual) && left.contains(&foreign));
        assert!(complete(&kept));
    }

    #[test]
    fn a_leftover_that_cannot_be_cleared_is_counted_and_stops_nothing() {
        let (temporary, directory) = directory();
        let outside = temporary.path().join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        let linked = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
        symlink(&outside, directory.path().join(&linked)).unwrap();
        let nested = format!(".operation-{}", Uuid::new_v4());
        Directory::open(&directory.path().join(&nested), true, true).unwrap();
        std::fs::create_dir(directory.path().join(&nested).join("backup.conf")).unwrap();
        let open = format!(".operation-{}", Uuid::new_v4());
        std::fs::create_dir(directory.path().join(&open)).unwrap();
        std::fs::set_permissions(
            directory.path().join(&open),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let clearable = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
        directory.publish(&clearable, b"half a dump").unwrap();
        assert_eq!(remove_interrupted(&directory, database()), 3);
        assert!(!directory.path().join(&clearable).exists());
        assert!(outside.exists());
    }

    #[test]
    fn backup_directory_lock_serializes_creators_without_a_lock_file() {
        let (_temporary, first) = directory();
        let second = Directory::open(first.path(), false, true).unwrap();
        first.lock_exclusive().unwrap();
        assert!(second.lock_exclusive().is_err());
        assert!(names(&first).unwrap().is_empty());
        drop(first);
        second.lock_exclusive().unwrap();
    }
}
