//! The files of a backup folder, held open, so that what was checked is what is copied or removed.
use super::MAX_BACKUP_BYTES;
use crate::base::filesystem::Directory;
use muselens_core::{Error, Result};
use rustix::fs::{AtFlags, Dir, Mode, OFlags};
use std::{
    collections::BTreeSet,
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
};

pub(super) const MANIFEST_LIMIT: u64 = 1_048_576;

pub(super) struct BoundFile {
    pub(super) name: String,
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

pub(super) fn open_entry(parent: &File, name: &str) -> Result<rustix::fd::OwnedFd> {
    rustix::fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("An interrupted backup entry cannot be opened safely."))
}

pub(super) fn owned_regular_file(file: &File) -> bool {
    file.metadata().is_ok_and(|metadata| {
        metadata.is_file()
            && metadata.uid() == rustix::process::geteuid().as_raw()
            && metadata.nlink() == 1
    })
}

pub(super) fn unlink(parent: &File, name: &str, flags: AtFlags) -> Result<()> {
    rustix::fs::unlinkat(parent, name, flags)
        .and_then(|()| rustix::fs::fsync(parent))
        .map_err(|_| Error::unavailable("An interrupted backup entry could not be removed."))
}
