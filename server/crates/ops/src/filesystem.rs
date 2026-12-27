//! Descriptor-relative, no-follow operations for private operator evidence.

use std::{
    fs::{File, Metadata},
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

use muselens_core::{Error, Result};
use rustix::fs::{AtFlags, Mode, OFlags};
use uuid::Uuid;

pub struct Directory {
    path: PathBuf,
    file: File,
}

/// Exclusive owner-only output reserved before a child writes through its pathname.
/// The retained descriptor pins the inode through hashing and immutable publication.
pub struct PendingFile {
    parent: Directory,
    name: String,
    file: File,
}

/// A published private file whose descriptor and metadata retain its exact inode.
/// Callers may use this token to remove only that publication during rollback.
pub(crate) struct PublishedFile {
    path: PathBuf,
    name: String,
    file: File,
    metadata: Metadata,
}

impl Directory {
    pub fn open(path: &Path, create: bool, private: bool) -> Result<Self> {
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(Error::invalid(
                "An operator directory must be an absolute canonical path.",
            ));
        }
        let mut current = File::from(
            rustix::fs::open(
                "/",
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| Error::unavailable("The operator directory root is unavailable."))?,
        );
        for component in path.components().filter_map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        }) {
            let opened = rustix::fs::openat(
                &current,
                component,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            );
            let next = match opened {
                Ok(next) => next,
                Err(rustix::io::Errno::NOENT) if create => {
                    match rustix::fs::mkdirat(
                        &current,
                        component,
                        Mode::RUSR | Mode::WUSR | Mode::XUSR,
                    ) {
                        Ok(()) => current.sync_all().map_err(|_| {
                            Error::unavailable(
                                "A new operator directory could not be synchronized.",
                            )
                        })?,
                        Err(rustix::io::Errno::EXIST) => {}
                        Err(_) => {
                            return Err(Error::unavailable(
                                "An operator directory could not be created.",
                            ));
                        }
                    }
                    rustix::fs::openat(
                        &current,
                        component,
                        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                        Mode::empty(),
                    )
                    .map_err(|_| {
                        Error::invalid("An operator directory contains an unsafe path component.")
                    })?
                }
                Err(_) => {
                    return Err(Error::invalid(
                        "An operator directory contains an unsafe path component.",
                    ));
                }
            };
            current = File::from(next);
        }
        let metadata = current
            .metadata()
            .map_err(|_| Error::unavailable("An operator directory could not be inspected."))?;
        if private
            && (metadata.uid() != rustix::process::geteuid().as_raw()
                || metadata.mode() & 0o077 != 0)
        {
            return Err(Error::invalid(
                "The operator directory must be owned by this account and private.",
            ));
        }
        Ok(Self {
            path: path.to_owned(),
            file: current,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn descriptor(&self) -> &File {
        &self.file
    }

    pub(crate) fn lock_exclusive(&self) -> Result<()> {
        rustix::fs::flock(
            &self.file,
            rustix::fs::FlockOperation::NonBlockingLockExclusive,
        )
        .map_err(|_| Error::conflict("Another backup operation owns this directory."))
    }

    pub(crate) fn verify_binding(&self) -> Result<()> {
        let current = Self::open(&self.path, false, true)?;
        let before = self
            .file
            .metadata()
            .map_err(|_| Error::unavailable("The protected directory identity is unavailable."))?;
        let after = current
            .file
            .metadata()
            .map_err(|_| Error::unavailable("The protected directory binding is unavailable."))?;
        if before.dev() != after.dev() || before.ino() != after.ino() {
            return Err(Error::conflict("The protected directory binding changed."));
        }
        Ok(())
    }

    pub fn device(&self) -> Result<u64> {
        self.file
            .metadata()
            .map(|metadata| metadata.dev())
            .map_err(|_| Error::unavailable("The storage device identity is unavailable."))
    }

    pub fn publish(&self, name: &str, payload: &[u8]) -> Result<PathBuf> {
        Ok(self.publish_tracked(name, payload)?.path)
    }

    pub(crate) fn publish_tracked(&self, name: &str, payload: &[u8]) -> Result<PublishedFile> {
        validate_name(name)?;
        let pending = format!(".{}.partial", Uuid::new_v4());
        let descriptor = rustix::fs::openat(
            &self.file,
            pending.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| Error::unavailable("Private evidence could not be created."))?;
        let mut linked = false;
        let mut identity = None;
        let result = (|| {
            let mut file = File::from(descriptor);
            let initial = file.metadata().map_err(|_| {
                Error::unavailable("Private evidence staging could not be inspected.")
            })?;
            identity = Some((initial.dev(), initial.ino()));
            file.write_all(payload)
                .and_then(|()| file.sync_all())
                .map_err(|_| {
                    Error::unavailable("Private evidence could not be written completely.")
                })?;
            rustix::fs::linkat(
                &self.file,
                pending.as_str(),
                &self.file,
                name,
                AtFlags::empty(),
            )
            .map_err(|_| {
                Error::conflict("Private evidence could not be published without overwriting.")
            })?;
            linked = true;
            rustix::fs::unlinkat(&self.file, pending.as_str(), AtFlags::empty()).map_err(|_| {
                Error::unavailable("Private evidence staging could not be removed.")
            })?;
            self.file.sync_all().map_err(|_| {
                Error::unavailable("Private evidence publication could not be synchronized.")
            })?;
            let metadata = file.metadata().map_err(|_| {
                Error::unavailable("Private evidence publication could not be inspected.")
            })?;
            let published = PublishedFile {
                path: self.path.join(name),
                name: name.to_owned(),
                file,
                metadata,
            };
            published.verify(self)?;
            Ok(published)
        })();
        match result {
            Ok(published) => Ok(published),
            Err(error) => {
                let Some(identity) = identity else {
                    return Err(Error::unavailable(
                        "Private evidence staging could not be rolled back safely.",
                    ));
                };
                let names: &[&str] = if linked {
                    &[name, pending.as_str()]
                } else {
                    &[pending.as_str()]
                };
                match cleanup_publication(self, identity, names) {
                    Ok(()) => Err(error),
                    Err(cleanup) => Err(cleanup),
                }
            }
        }
    }

    pub fn probe_durability(&self) -> Result<()> {
        let name = format!(".muselens-probe-{}", Uuid::new_v4());
        let file = rustix::fs::openat(
            &self.file,
            name.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| Error::unavailable("Storage does not permit private file creation."))?;
        let result = (|| {
            let mut file = File::from(file);
            file.write_all(b"storage-durability-probe\n")
                .and_then(|()| file.sync_all())
                .map_err(|_| Error::unavailable("Storage does not support durable file writes."))?;
            drop(file);
            rustix::fs::unlinkat(&self.file, name.as_str(), AtFlags::empty())
                .map_err(|_| Error::unavailable("Storage does not permit file removal."))?;
            self.file.sync_all().map_err(|_| {
                Error::unavailable("Storage does not support directory synchronization.")
            })
        })();
        let _ = rustix::fs::unlinkat(&self.file, name.as_str(), AtFlags::empty());
        result
    }

    pub fn reserve_file(&self, name: &str) -> Result<PendingFile> {
        validate_name(name)?;
        let metadata = self.file.metadata().map_err(|_| {
            Error::unavailable("The private output directory could not be inspected.")
        })?;
        if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err(Error::invalid(
                "An output reservation requires an owned private directory.",
            ));
        }
        let parent = Directory {
            path: self.path.clone(),
            file: self.file.try_clone().map_err(|_| {
                Error::unavailable("The private output directory could not be retained.")
            })?,
        };
        let descriptor = rustix::fs::openat(
            &parent.file,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| Error::conflict("The private output could not be reserved exclusively."))?;
        let pending = PendingFile {
            parent,
            name: name.to_owned(),
            file: File::from(descriptor),
        };
        pending
            .file
            .sync_all()
            .and_then(|()| pending.parent.file.sync_all())
            .map_err(|_| {
                Error::unavailable("The private output reservation could not be synchronized.")
            })?;
        Ok(pending)
    }
}

impl PendingFile {
    pub fn path(&self) -> PathBuf {
        self.parent.path.join(&self.name)
    }

    pub fn open_verified(&self, maximum: u64) -> Result<File> {
        let file = open_private(&self.path(), maximum)?;
        let original = self
            .file
            .metadata()
            .map_err(|_| Error::unavailable("The reserved output identity is unavailable."))?;
        let current = file
            .metadata()
            .map_err(|_| Error::unavailable("The reserved output binding is unavailable."))?;
        if original.dev() != current.dev() || original.ino() != current.ino() {
            return Err(Error::conflict("The reserved private output was replaced."));
        }
        Ok(file)
    }

    pub fn publish(self, name: &str) -> Result<PathBuf> {
        Ok(self.publish_tracked(name)?.path)
    }

    pub(crate) fn publish_tracked(self, name: &str) -> Result<PublishedFile> {
        validate_name(name)?;
        let file = self.open_verified(u64::MAX - 1)?;
        let before = file
            .metadata()
            .map_err(|_| Error::unavailable("Backup staging could not be inspected."))?;
        self.file
            .sync_all()
            .map_err(|_| Error::unavailable("Backup staging could not be synchronized."))?;
        rustix::fs::linkat(
            &self.parent.file,
            self.name.as_str(),
            &self.parent.file,
            name,
            AtFlags::empty(),
        )
        .map_err(|_| Error::conflict("A backup could not be published without overwriting."))?;
        let result = (|| {
            let binding = rustix::fs::statat(&self.parent.file, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| {
                    Error::unavailable("The backup publication binding could not be inspected.")
                })?;
            if binding.st_ino != before.ino() || binding.st_dev != before.dev() as rustix::fs::Dev {
                return Err(Error::conflict(
                    "Backup staging changed before publication.",
                ));
            }
            rustix::fs::unlinkat(&self.parent.file, self.name.as_str(), AtFlags::empty())
                .map_err(|_| Error::unavailable("Backup staging could not be removed."))?;
            self.parent
                .file
                .sync_all()
                .map_err(|_| Error::unavailable("Backup publication could not be synchronized."))?;
            let metadata = file
                .metadata()
                .map_err(|_| Error::unavailable("Backup publication could not be inspected."))?;
            let published = PublishedFile {
                path: self.parent.path.join(name),
                name: name.to_owned(),
                file,
                metadata,
            };
            published.verify(&self.parent)?;
            Ok(published)
        })();
        match result {
            Ok(published) => Ok(published),
            Err(error) => match cleanup_publication(
                &self.parent,
                (before.dev(), before.ino()),
                &[name, self.name.as_str()],
            ) {
                Ok(()) => Err(error),
                Err(cleanup) => Err(cleanup),
            },
        }
    }
}

fn cleanup_publication(directory: &Directory, identity: (u64, u64), names: &[&str]) -> Result<()> {
    directory.verify_binding()?;
    let mut failed = false;
    for name in names {
        match rustix::fs::statat(directory.descriptor(), *name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(rustix::io::Errno::NOENT) => {}
            Ok(binding)
                if binding.st_dev == identity.0 as rustix::fs::Dev
                    && binding.st_ino == identity.1 =>
            {
                if rustix::fs::unlinkat(directory.descriptor(), *name, AtFlags::empty()).is_err() {
                    failed = true;
                }
            }
            _ => failed = true,
        }
    }
    if directory.descriptor().sync_all().is_err() {
        failed = true;
    }
    for name in names {
        if !matches!(
            rustix::fs::statat(directory.descriptor(), *name, AtFlags::SYMLINK_NOFOLLOW),
            Err(rustix::io::Errno::NOENT)
        ) {
            failed = true;
        }
    }
    if failed {
        Err(Error::unavailable(
            "An incomplete private publication could not be rolled back completely.",
        ))
    } else {
        Ok(())
    }
}

impl PublishedFile {
    fn verify(&self, directory: &Directory) -> Result<()> {
        directory.verify_binding()?;
        if self.path.parent() != Some(directory.path()) {
            return Err(Error::conflict(
                "A published private file belongs to another directory.",
            ));
        }
        let retained = self.file.metadata().map_err(|_| {
            Error::unavailable("A published private file could not be reinspected.")
        })?;
        let binding = rustix::fs::statat(
            directory.descriptor(),
            self.name.as_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        )
        .map_err(|_| Error::conflict("A published private file binding disappeared."))?;
        let expected = &self.metadata;
        if expected.dev() != retained.dev()
            || expected.ino() != retained.ino()
            || expected.len() != retained.len()
            || expected.uid() != retained.uid()
            || expected.gid() != retained.gid()
            || expected.mode() != retained.mode()
            || expected.nlink() != retained.nlink()
            || expected.mtime() != retained.mtime()
            || expected.mtime_nsec() != retained.mtime_nsec()
            || expected.ctime() != retained.ctime()
            || expected.ctime_nsec() != retained.ctime_nsec()
            || binding.st_dev != expected.dev() as rustix::fs::Dev
            || binding.st_ino != expected.ino()
            || expected.uid() != rustix::process::geteuid().as_raw()
            || expected.mode() & 0o7777 != 0o600
            || expected.nlink() != 1
            || expected.len() == 0
            || expected.dev() != directory.device()?
        {
            return Err(Error::conflict(
                "A published private file changed after publication.",
            ));
        }
        Ok(())
    }

    pub(crate) fn remove(self, directory: &Directory) -> Result<()> {
        self.verify(directory)?;
        rustix::fs::unlinkat(directory.descriptor(), self.name.as_str(), AtFlags::empty())
            .map_err(|_| Error::unavailable("A private publication could not be rolled back."))?;
        directory.descriptor().sync_all().map_err(|_| {
            Error::unavailable("Private publication rollback could not be synchronized.")
        })?;
        match rustix::fs::statat(
            directory.descriptor(),
            self.name.as_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Err(rustix::io::Errno::NOENT) => Ok(()),
            _ => Err(Error::conflict(
                "A private publication remained after rollback.",
            )),
        }
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if rustix::fs::unlinkat(&self.parent.file, self.name.as_str(), AtFlags::empty()).is_ok() {
            let _ = self.parent.file.sync_all();
        }
    }
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', '\0', '\n', '\r'])
    {
        return Err(Error::invalid("The operator evidence filename is invalid."));
    }
    Ok(())
}

pub fn read_private(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    let mut file = open_private(path, maximum)?;
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("The protected file path is invalid."))?;
    let directory = Directory::open(parent, false, false)?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::invalid("The protected file path is invalid."))?;
    let before = file
        .metadata()
        .map_err(|_| Error::invalid("A protected file could not be inspected."))?;
    let mut result = Vec::new();
    (&mut file)
        .take(maximum + 1)
        .read_to_end(&mut result)
        .map_err(|_| Error::unavailable("A protected file could not be read."))?;
    let after = file
        .metadata()
        .map_err(|_| Error::unavailable("A protected file could not be reinspected."))?;
    let binding = rustix::fs::statat(&directory.file, name, AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|_| Error::unavailable("A protected file binding disappeared."))?;
    if result.len() as u64 != before.len()
        || before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || binding.st_dev != before.dev() as rustix::fs::Dev
        || binding.st_ino != before.ino()
    {
        return Err(Error::conflict(
            "A protected file changed during inspection.",
        ));
    }
    Ok(result)
}

pub fn open_private(path: &Path, maximum: u64) -> Result<File> {
    open_protected(path, maximum, true)
}

fn open_protected(path: &Path, maximum: u64, private: bool) -> Result<File> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("The protected file path is invalid."))?;
    let directory = Directory::open(parent, false, false)?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::invalid("The protected file path is invalid."))?;
    let descriptor = rustix::fs::openat(
        &directory.file,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("A protected file could not be opened safely."))?;
    let file = File::from(descriptor);
    let metadata = file
        .metadata()
        .map_err(|_| Error::invalid("A protected file could not be inspected."))?;
    let owner = metadata.uid();
    let current = rustix::process::geteuid().as_raw();
    let unsafe_permissions = if private {
        owner != current || metadata.mode() & 0o077 != 0
    } else {
        (owner != current && owner != 0) || metadata.mode() & 0o022 != 0
    };
    if !metadata.is_file() || unsafe_permissions || metadata.len() == 0 || metadata.len() > maximum
    {
        return Err(Error::invalid(
            "A protected file must be bounded, owner-only and regular.",
        ));
    }
    Ok(file)
}

pub fn read_trusted(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    let mut file = open_protected(path, maximum, false)?;
    let before = file
        .metadata()
        .map_err(|_| Error::unavailable("A trusted file could not be inspected."))?;
    let mut result = Vec::new();
    (&mut file)
        .take(maximum + 1)
        .read_to_end(&mut result)
        .map_err(|_| Error::unavailable("A trusted file could not be read."))?;
    let after = file
        .metadata()
        .map_err(|_| Error::unavailable("A trusted file could not be reinspected."))?;
    if result.len() as u64 != before.len()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
    {
        return Err(Error::conflict("A trusted file changed during inspection."));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn reserved_outputs_start_private_and_keep_their_inode_through_external_writes() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap().join("private");
        let directory = Directory::open(&root, true, true).unwrap();
        let pending = directory.reserve_file("backup.partial").unwrap();
        let initial = std::fs::metadata(pending.path()).unwrap();
        assert_eq!(initial.mode() & 0o777, 0o600);
        let mut writer = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(pending.path())
            .unwrap();
        writer.write_all(b"complete-child-output").unwrap();
        drop(writer);
        assert_eq!(
            pending
                .open_verified(1024)
                .unwrap()
                .metadata()
                .unwrap()
                .ino(),
            initial.ino()
        );
        let path = pending.publish("backup.dump").unwrap();
        assert_eq!(read_private(&path, 1024).unwrap(), b"complete-child-output");
        assert_eq!(std::fs::metadata(path).unwrap().mode() & 0o777, 0o600);
    }

    #[test]
    fn reserved_output_rebinding_is_refused_before_publication() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap().join("private");
        let directory = Directory::open(&root, true, true).unwrap();
        let pending = directory.reserve_file("backup.partial").unwrap();
        std::fs::remove_file(pending.path()).unwrap();
        let mut replacement = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(pending.path())
            .unwrap();
        replacement.write_all(b"replacement").unwrap();
        std::fs::set_permissions(pending.path(), std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(pending.publish("backup.dump").is_err());
        assert!(!root.join("backup.dump").exists());
    }

    #[test]
    fn evidence_is_private_complete_durable_and_never_overwrites() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let directory = Directory::open(&root.join("private"), true, true).unwrap();
        let path = directory.publish("proof.json", b"complete-proof").unwrap();
        assert_eq!(read_private(&path, 1024).unwrap(), b"complete-proof");
        assert_eq!(std::fs::metadata(path).unwrap().mode() & 0o777, 0o600);
        assert!(directory.publish("proof.json", b"replace").is_err());
        directory.probe_durability().unwrap();
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn publication_cleanup_removes_only_its_exact_inode() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap().join("private");
        let directory = Directory::open(&root, true, true).unwrap();
        let owned = directory
            .publish_tracked("owned", b"owned-publication")
            .unwrap();
        let metadata = std::fs::metadata(root.join("owned")).unwrap();
        directory
            .publish("foreign", b"foreign-publication")
            .unwrap();
        assert!(
            cleanup_publication(
                &directory,
                (metadata.dev(), metadata.ino()),
                &["owned", "foreign"]
            )
            .is_err()
        );
        assert!(!root.join("owned").exists());
        assert_eq!(
            std::fs::read(root.join("foreign")).unwrap(),
            b"foreign-publication"
        );
        drop(owned);
    }

    #[test]
    fn symlink_rejection_never_changes_or_populates_external_target() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let outside = root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&outside, root.join("linked")).unwrap();
        assert!(Directory::open(&root.join("linked"), true, true).is_err());
        assert!(Directory::open(&root.join("linked/child"), true, true).is_err());
        assert_eq!(std::fs::metadata(&outside).unwrap().mode() & 0o777, 0o755);
        assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
    }
}
