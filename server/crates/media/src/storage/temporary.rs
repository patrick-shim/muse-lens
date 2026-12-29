//! A file being written, which only its owner removes.
use super::*;

pub(super) struct TemporaryFile {
    pub(super) directory: File,
    pub(super) name: String,
    pub(super) file: Option<File>,
    pub(super) linked: bool,
    pub(super) archive_mount: Option<ArchiveMount>,
    pub(super) closed_archive_state: Option<FileState>,
}
impl TemporaryFile {
    pub(super) fn archive(directory: File, mount: ArchiveMount) -> Result<Self> {
        mount.check_file(&directory)?;
        let name = format!("{}.part", Uuid::new_v4());
        let file = File::from(
            posix::openat(
                &directory,
                name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )
            .map_err(|_| io_failure())?,
        );
        let temporary = Self {
            directory,
            name,
            file: Some(file),
            linked: false,
            archive_mount: Some(mount),
            closed_archive_state: None,
        };
        temporary.verify_owned()?;
        Ok(temporary)
    }

    pub(super) fn verify_owned(&self) -> Result<()> {
        if let Some(mount) = self.archive_mount {
            self.verified_archive_state(mount)?;
        }
        Ok(())
    }

    fn verified_archive_state(&self, mount: ArchiveMount) -> Result<FileState> {
        let expected = if let Some(file) = &self.file {
            mount.check_file(file)?;
            FileState::file(file)?
        } else {
            self.closed_archive_state.ok_or_else(integrity_failure)?
        };
        if !expected.is_regular() || expected != mount.live_file(&self.directory, &self.name)? {
            return Err(integrity_failure());
        }
        Ok(expected)
    }

    pub(super) fn unlink_owned(&mut self) -> Result<()> {
        self.unlink_owned_with(|temporary| {
            posix::unlinkat(
                &temporary.directory,
                temporary.name.as_str(),
                AtFlags::empty(),
            )
            .map_err(|_| io_failure())
        })
    }

    pub(super) fn unlink_owned_with(
        &mut self,
        unlink: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        if let Some(mount) = self.archive_mount {
            let verified = self.verified_archive_state(mount)?;
            if self.file.is_some() {
                // NFS may defer unlink of an open name until the last close,
                // changing the final hard link after its proof was captured.
                self.closed_archive_state = Some(verified);
                drop(self.file.take());
                self.verified_archive_state(mount)?;
            }
        }
        unlink(self)?;
        self.linked = true;
        Ok(())
    }
}
impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if !self.linked {
            let _ = self.unlink_owned();
        }
    }
}
