//! Bounded retention for the sets that the daily schedule and the updates of the server made, run
//! only after a new one is verified.
//!
//! Only dumps named `<database>-<kind>-<time>-<uuid>.dump` of the kind of the new one, and their two
//! sidecars, are ever considered: an update never removes a daily set. Manual backups and those from
//! before a change, directories and every other entry are left alone. A set that cannot be proven
//! whole is neither counted nor removed.

use std::{collections::BTreeSet, fs::File};

use chrono::{DateTime, Utc};
use muselens_core::{Error, Result};
use rustix::fs::AtFlags;
use uuid::Uuid;

use super::{
    BackupManifest, COMPACT_EPOCH, VerifiedBackup,
    bound::{BoundFile, names, open_entry, owned_regular_file, unlink},
    checksum_file, manifest_payload,
    names::{Kind, set_of},
};
use crate::base::filesystem::Directory;

/// A set made before a schema change stays a valid backup, so the compact schema digest
/// it recorded need not be the one of this build.
fn same_family(manifest: &BackupManifest, newest: &BackupManifest) -> bool {
    let identity = &manifest.database_state;
    let expected = &newest.database_state;
    if !manifest.known_version()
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

/// One set whose three members were proven to belong together.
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
        let kind = Kind::of(newest, database).filter(|kind| *kind != Kind::BeforeChange);
        let Some(kind) = kind.filter(|_| verified.path.parent() == Some(directory.path())) else {
            return Err(Error::invalid(
                "Retention follows only a daily backup or one before an update, in its own directory.",
            ));
        };
        let mut bases = BTreeSet::new();
        for name in names(directory)? {
            let base = set_of(&name);
            if Kind::of(base, database) == Some(kind) {
                bases.insert(base.to_owned());
            }
        }
        bases.remove(newest);
        let mut sets = vec![VerifiedSet::inspect(directory, newest, &verified.manifest)?];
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
        sets.append(&mut older);
        let names: Vec<_> = sets.iter().map(|set| set.name.clone()).collect();
        let staying = kind.staying(database, names.iter().map(String::as_str), count.max(1));
        let (keep, remove) = sets
            .into_iter()
            .partition(|set| staying.contains(set.name.as_str()));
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

/// Removes what a killed run left: unfinished dumps of our kinds, which are not backups, and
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

/// Keeps the newest sets. The new one is no less a backup when an older one could not be removed: the
/// next run tries that again.
pub(super) fn thin_out(
    directory: &Directory,
    verified: &VerifiedBackup,
    count: usize,
) -> Result<usize> {
    let done = retain_newest(directory, verified, count);
    unless_damaged(directory, verified, done)
}

/// What came of removing older sets fails the backup only when the new set itself is not whole.
fn unless_damaged(
    directory: &Directory,
    verified: &VerifiedBackup,
    done: Result<usize>,
) -> Result<usize> {
    let Err(error) = done else { return done };
    let name = verified.path.file_name().and_then(|name| name.to_str());
    let name = name.ok_or_else(|| Error::invalid("The verified backup filename is invalid."))?;
    VerifiedSet::inspect(directory, name, &verified.manifest)?;
    tracing::warn!(event="backup_sets_not_removed",stage="backup",detail=%error,"Older sets could not be removed and stay until the next backup");
    Ok(0)
}

/// Keeps `count` sets of the kind of the new one. Returns how many of them were left in place because they
/// could not be proven whole.
fn retain_newest(directory: &Directory, verified: &VerifiedBackup, count: usize) -> Result<usize> {
    Plan::prepare(directory, verified, count)?.remove_superseded(directory)
}

#[cfg(test)]
mod tests;
