//! The proof that the archive takes a file.
use super::*;

impl FilesystemArchive {
    /// Write a small file durably and remove it again, as a photo is written.
    pub(super) fn write_and_remove(&self) -> Result<()> {
        let mut root = self.verified_root(self.archive_uuid)?;
        let expected = self.archive_uuid.to_string();
        if root.sentinel_bytes != expected.as_bytes()
            && root.sentinel_bytes != format!("{expected}\n").as_bytes()
        {
            return Err(Error::conflict(
                "The mounted archive identity does not match configuration.",
            ));
        }
        let directory =
            root.open_child_directory(ARCHIVE_TEMP_DIRECTORY, true, Mode::from_raw_mode(0o700))?;
        let metadata = directory.metadata().map_err(|_| io_failure())?;
        let directory_identity = FileState::metadata(&metadata)?.directory_identity();
        root.verify()?;
        root.verify_child(ARCHIVE_TEMP_DIRECTORY, directory_identity)?;
        let mut temporary = TemporaryFile::archive(directory, root.mount)?;
        let file = temporary.file.as_mut().ok_or_else(io_failure)?;
        write_complete(file, b"storage-durability-probe\n")?;
        file.sync_all().map_err(|_| io_failure())?;
        temporary.unlink_owned()?;
        temporary.directory.sync_all().map_err(|_| io_failure())?;
        root.verify_child(ARCHIVE_TEMP_DIRECTORY, directory_identity)?;
        root.verify()
    }
}
