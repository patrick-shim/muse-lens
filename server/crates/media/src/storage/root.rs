//! The folder of all photos, proven to be the right one before and while it is used.
use super::*;

/// The file at the root of an archive that names it.
pub const ARCHIVE_SENTINEL: &str = ".instagram-archive-id";
fn archive_root_unavailable() -> Error {
    Error::unavailable("The live archive root or sentinel identity changed.")
}
pub(super) fn sentinel_bytes(file: &mut File) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0)).map_err(|_| io_failure())?;
    let mut bytes = Vec::new();
    std::io::Read::by_ref(file)
        .take(129)
        .read_to_end(&mut bytes)
        .map_err(|_| io_failure())?;
    Ok(bytes)
}
// The catalog reserves managed names. Also check for inherited or unmanaged
// aliases on case-sensitive filesystems before creating a new entry.
pub(super) fn reject_alias(parent: &File, requested: &str) -> Result<()> {
    let key = folder_identity(requested);
    for entry in posix::Dir::read_from(parent).map_err(|_| io_failure())? {
        let entry = entry.map_err(|_| io_failure())?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if name != requested && folder_identity(name) == key {
            return Err(Error::conflict(
                "An equivalent archive name already exists. Review the original spelling.",
            ));
        }
    }
    Ok(())
}
/// The path of a folder below the archive. An empty path is the archive itself.
pub(super) fn validate_existing_folder(folder: &str) -> Result<()> {
    if folder.len() >= 4096 {
        return Err(Error::invalid("The archive folder is invalid."));
    }
    parts(folder).try_for_each(validate_folder_component)
}
pub(crate) struct VerifiedArchiveRoot {
    pub(crate) directory: File,
    pub(super) path: PathBuf,
    pub(super) identity: (u64, u64, u32),
    pub(crate) mount: ArchiveMount,
    pub(super) sentinel: File,
    pub(super) sentinel_state: FileState,
    pub(super) sentinel_bytes: Vec<u8>,
}
impl VerifiedArchiveRoot {
    pub(super) fn verify_live(&self) -> Result<()> {
        // Reopen the configured name for proof only. All archive work stays relative to the held descriptors.
        let live = directory(&self.path)?;
        self.mount.check_file(&live)?;
        if FileState::file(&live)?.directory_identity() != self.identity
            || FileState::file(&self.directory)?.directory_identity() != self.identity
            || FileState::file(&self.sentinel)? != self.sentinel_state
            || self
                .live_file(&live, ARCHIVE_SENTINEL)
                .map_err(|_| archive_root_unavailable())?
                != self.sentinel_state
        {
            return Err(archive_root_unavailable());
        }
        Ok(())
    }

    pub(crate) fn verify(&mut self) -> Result<()> {
        self.verify_live()?;
        if sentinel_bytes(&mut self.sentinel)? != self.sentinel_bytes {
            return Err(archive_root_unavailable());
        }
        self.verify_live()
    }

    /// Only the folder of a profile can be made. A photo that is there already can also be
    /// in a folder inside of another one, or in the archive itself.
    pub(super) fn profile(&mut self, folder: &str, create: bool) -> Result<File> {
        if !create {
            validate_existing_folder(folder)?;
            self.verify()?;
            return self.open_existing(folder);
        }
        validate_folder_component(folder)?;
        self.verify()?;
        // Another spelling beside the folder itself is another folder, and holds nothing up.
        if self.spelled_folder(folder)?.as_deref() != Some(folder) {
            reject_alias(&self.directory, folder)?;
        }
        let child = self.open_child_directory(folder, true, Mode::from_raw_mode(0o755))?;
        self.directory.sync_all().map_err(|_| io_failure())?;
        Ok(child)
    }

    /// The folder in the archive that people take for this one: the exact name, or else one
    /// that differs only in case or Unicode form.
    pub(crate) fn spelled_folder(&self, folder: &str) -> Result<Option<String>> {
        let key = folder_identity(folder);
        let mut found: Option<String> = None;
        for entry in posix::Dir::read_from(&self.directory).map_err(|_| io_failure())? {
            let entry = entry.map_err(|_| io_failure())?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if name == folder {
                return Ok(Some(name.to_owned()));
            }
            if folder_identity(name) == key
                && found.as_deref().is_none_or(|other| name < other)
                && self.open_directory(&self.directory, name).is_ok()
            {
                found = Some(name.to_owned());
            }
        }
        Ok(found)
    }

    /// Follows no link on the whole way.
    fn open_existing(&self, folder: &str) -> Result<File> {
        let mut directory = self.directory.try_clone().map_err(|_| io_failure())?;
        for part in parts(folder) {
            directory = self.open_directory(&directory, part)?;
        }
        Ok(directory)
    }

    pub(super) fn open_child_directory(
        &self,
        name: &str,
        create: bool,
        mode: Mode,
    ) -> Result<File> {
        if create {
            match posix::mkdirat(&self.directory, name, mode) {
                Ok(()) => self.directory.sync_all().map_err(|_| io_failure())?,
                Err(rustix::io::Errno::EXIST) => (),
                Err(_) => return Err(io_failure()),
            }
        }
        self.open_directory(&self.directory, name)
    }

    pub(crate) fn open_directory(&self, parent: &File, name: &str) -> Result<File> {
        self.mount.check_name(parent, name)?;
        let child = File::from(
            posix::openat(
                parent,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(archive_entry_failure)?,
        );
        self.mount.check_file(&child)?;
        Ok(child)
    }

    pub(super) fn verify_child(&self, name: &str, expected: (u64, u64, u32)) -> Result<()> {
        let live = self.open_existing(name)?;
        if FileState::file(&live)?.directory_identity() != expected {
            return Err(integrity_failure());
        }
        Ok(())
    }

    pub(crate) fn open_file(&self, parent: &File, name: &str) -> Result<File> {
        self.mount.check_name(parent, name)?;
        let file = File::from(
            posix::openat(
                parent,
                name,
                OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(archive_entry_failure)?,
        );
        self.mount.check_file(&file)?;
        Ok(file)
    }

    pub(crate) fn live_file(&self, parent: &File, name: &str) -> Result<FileState> {
        self.mount.live_file(parent, name)
    }
}
