//! File operations of the archive writer on the mounted archive. Every one proves the
//! mount and the sentinel first, and none of them can replace a file.
use super::{ArchiveFiles, Checked, Expected, FilePath, Folder, IN_USE, Linked, Slot, WORK_FOLDER};
use crate::{
    base::bytes::hash_reader,
    storage::{
        FilesystemArchive, Opened, VerifiedArchiveRoot, component, entries, failure, io_failure,
        open_directory, open_folder, refused, sync,
    },
};
use muselens_core::{Error, ErrorKind, Result};
use rustix::{
    fs::{self as posix, AtFlags, FileType, Mode, OFlags},
    io::Errno,
};
use std::{fs::File, os::unix::fs::MetadataExt};
use uuid::Uuid;

impl FilesystemArchive {
    fn writer_root(&self) -> Result<VerifiedArchiveRoot> {
        self.verified_root(self.archive_uuid)
    }
    fn check_once(&self, at: &FilePath, expected: &Expected) -> Result<Option<Checked>> {
        let mut root = self.writer_root()?;
        let Opened::Folder(parent, _) = open_folder(&root, &at.folder, false)? else {
            root.verify()?;
            return Ok(None);
        };
        let status = match posix::statat(&parent, component(&at.name)?, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(status) => status,
            Err(Errno::NOENT) => {
                root.verify()?;
                return Ok(None);
            }
            Err(error) => return Err(failure(error)),
        };
        let other = Checked {
            inode: status.st_ino,
            same: false,
            readable: true,
        };
        let unreadable = Checked {
            readable: false,
            ..other
        };
        if FileType::from_raw_mode(status.st_mode) != FileType::RegularFile {
            return Ok(Some(other));
        }
        let mut file = match posix::openat(
            &parent,
            at.name.as_str(),
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(file) => File::from(file),
            Err(Errno::LOOP) => return Ok(Some(other)),
            Err(Errno::NOENT) => return Ok(None),
            // The rest of the archive answers, so it is this file. Waiting would hold up
            // every other change.
            Err(_) => return root.verify().map(|()| Some(unreadable)),
        };
        root.mount.check_file(&file)?;
        let before = state(&file)?;
        let same = if before.1 != expected.byte_size {
            false
        } else {
            match hash_reader(&mut file, expected.byte_size) {
                Ok(found) => {
                    found.sha256 == expected.sha256
                        && found.blake3 == expected.blake3
                        && expected.sha512.as_ref().is_none_or(|v| *v == found.sha512)
                        && state(&file)? == before
                }
                Err(error) if error.kind == ErrorKind::Unavailable => {
                    return root.verify().map(|()| Some(unreadable));
                }
                Err(_) => false,
            }
        };
        root.verify()?;
        Ok(Some(Checked {
            inode: before.0,
            same,
            readable: true,
        }))
    }
}
fn work_folder(root: &VerifiedArchiveRoot, create: bool) -> Result<Option<File>> {
    match open_folder(root, WORK_FOLDER, create)? {
        Opened::Folder(folder, _) => Ok(Some(folder)),
        Opened::Missing => Ok(None),
        Opened::Blocked => Err(io_failure()),
    }
}
fn state(file: &File) -> Result<(u64, u64, i64, i64)> {
    let meta = file.metadata().map_err(|_| io_failure())?;
    Ok((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec()))
}

impl ArchiveFiles for FilesystemArchive {
    fn archive(&self) -> Uuid {
        self.archive_uuid
    }
    fn names(&self, folder: &str) -> Result<Folder> {
        self.read_folder(folder)
    }
    fn check(&self, at: &FilePath, expected: &Expected) -> Result<Option<Checked>> {
        let first = self.check_once(at, expected)?;
        // The server can have replaced the file while it was read.
        if first.is_some_and(|seen| !seen.readable) {
            return self.check_once(at, expected);
        }
        Ok(first)
    }
    fn take(&self, from: &FilePath, slot: &Slot) -> Result<bool> {
        let mut root = self.writer_root()?;
        let Opened::Folder(parent, _) = open_folder(&root, &from.folder, false)? else {
            root.verify()?;
            return Ok(false);
        };
        let work = work_folder(&root, true)?.ok_or_else(io_failure)?;
        // The name contains the operation and its claim, so nothing else ever uses it.
        match posix::statat(&work, slot.name(), AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => (),
            Ok(_) => return Err(Error::conflict("The working name is in use.")),
            Err(_) => return Err(io_failure()),
        }
        root.verify()?;
        // The only place where a name moves. Whatever has the name now comes along whole,
        // also a file that the owner put there a moment ago.
        match posix::renameat(&parent, component(&from.name)?, &work, slot.name()) {
            Ok(()) => (),
            Err(Errno::NOENT) => return Ok(false),
            Err(Errno::BUSY | Errno::TXTBSY) => {
                return Err(Error::new(
                    ErrorKind::Unavailable,
                    IN_USE,
                    "Another program uses the file.",
                ));
            }
            Err(error) => return Err(failure(error)),
        }
        sync(&work)?;
        sync(&parent)?;
        root.verify()?;
        Ok(true)
    }
    fn link(&self, from: &FilePath, to: &FilePath) -> Result<Linked> {
        let mut root = self.writer_root()?;
        let Opened::Folder(source, _) = open_folder(&root, &from.folder, false)? else {
            return Ok(Linked::Missing);
        };
        let target = match open_folder(&root, &to.folder, true) {
            Ok(Opened::Folder(folder, _)) => folder,
            Ok(_) => return Ok(Linked::Refused),
            Err(error) if error.kind == ErrorKind::Conflict => return Ok(Linked::Refused),
            Err(error) => return Err(error),
        };
        root.verify()?;
        // Creates a second name for the same file, or fails when the name exists.
        match posix::linkat(
            &source,
            component(&from.name)?,
            &target,
            component(&to.name)?,
            AtFlags::empty(),
        ) {
            Ok(()) => (),
            Err(Errno::EXIST) => return Ok(Linked::Taken),
            Err(Errno::NOENT) => return Ok(Linked::Missing),
            Err(error) if refused(error) => return Ok(Linked::Refused),
            Err(_) => return Err(io_failure()),
        }
        sync(&target)?;
        root.verify()?;
        Ok(Linked::Done)
    }
    fn drop_slot(&self, slot: &Slot) -> Result<()> {
        let mut root = self.writer_root()?;
        let Some(work) = work_folder(&root, false)? else {
            return Ok(());
        };
        match posix::unlinkat(&work, slot.name(), AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => (),
            Err(error) => return Err(failure(error)),
        }
        sync(&work)?;
        root.verify()
    }
    fn set_aside(&self, slot: &Slot, to: &FilePath) -> Result<Linked> {
        let mut root = self.writer_root()?;
        let Some(work) = work_folder(&root, false)? else {
            return Ok(Linked::Missing);
        };
        let (above, name) = to.folder.rsplit_once('/').unwrap_or(("", &to.folder));
        let target = match open_folder(&root, above, true) {
            Ok(Opened::Folder(folder, _)) => folder,
            Ok(_) => return Ok(Linked::Refused),
            Err(error) if error.kind == ErrorKind::Conflict => return Ok(Linked::Refused),
            Err(error) => return Err(error),
        };
        let packed = slot.folder();
        match posix::mkdirat(&work, &packed, Mode::from_raw_mode(0o755)) {
            Ok(()) | Err(Errno::EXIST) => (),
            Err(error) => return Err(failure(error)),
        }
        let folder = open_directory(&work, &packed).map_err(failure)?;
        if !entries(&folder)?.is_empty() {
            return Err(Error::unavailable("The working folder is in use."));
        }
        root.verify()?;
        // Into the new folder, which only this claim knows.
        match posix::renameat(&work, slot.name(), &folder, component(&to.name)?) {
            Ok(()) => (),
            Err(Errno::NOENT) => {
                self.unpack(slot)?;
                return Ok(Linked::Missing);
            }
            Err(error) => {
                self.unpack(slot)?;
                return Err(failure(error));
            }
        }
        sync(&folder)?;
        // A folder never replaces a file or a folder with something in it.
        let moved = match posix::renameat(&work, &packed, &target, component(name)?) {
            Ok(()) => Linked::Done,
            Err(Errno::EXIST | Errno::NOTEMPTY | Errno::NOTDIR) => Linked::Taken,
            Err(error) if refused(error) => Linked::Refused,
            Err(_) => return Err(io_failure()),
        };
        if moved != Linked::Done {
            self.unpack(slot)?;
            return Ok(moved);
        }
        sync(&target)?;
        sync(&work)?;
        root.verify()?;
        Ok(Linked::Done)
    }
    fn unpack(&self, slot: &Slot) -> Result<()> {
        let mut root = self.writer_root()?;
        let Some(work) = work_folder(&root, false)? else {
            return Ok(());
        };
        let folder = match open_directory(&work, &slot.folder()) {
            Ok(folder) => folder,
            Err(Errno::NOENT) => return Ok(()),
            Err(error) => return Err(failure(error)),
        };
        let unused = |name: &str| match posix::statat(&work, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => Ok(true),
            Ok(_) => Ok(false),
            Err(_) => Err(io_failure()),
        };
        let inside = entries(&folder)?;
        if inside.len() > 1 || !inside.is_empty() && !unused(slot.name())? {
            // The NAS or the owner put something beside the file. It all goes back together.
            for spare in slot.spares() {
                if unused(spare.name())? {
                    root.verify()?;
                    posix::renameat(&work, slot.folder(), &work, spare.name()).map_err(failure)?;
                    break;
                }
            }
            sync(&work)?;
            return root.verify();
        }
        if let Some(entry) = inside.first() {
            root.verify()?;
            posix::renameat(&folder, entry.name.as_str(), &work, slot.name()).map_err(failure)?;
            sync(&work)?;
        }
        // Only an empty folder can go.
        match posix::unlinkat(&work, slot.folder(), AtFlags::REMOVEDIR) {
            Ok(()) | Err(Errno::NOENT) => (),
            Err(_) => return Err(io_failure()),
        }
        root.verify()
    }
}
