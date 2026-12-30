//! The archive on the NAS: reading, comparing and adding photos.
use super::*;

#[derive(Clone)]
pub struct FilesystemArchive {
    pub staging_root: PathBuf,
    pub archive_root: PathBuf,
    pub archive_uuid: Uuid,
    pub require_mount: bool,
}
/// What the name stands for, when that is a file of this size.
fn file_of_size(directory: &File, name: &str, size: u64) -> Result<Option<FileState>> {
    match posix::statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(status) => {
            let state = FileState::from_stat(status)?;
            Ok((state.is_regular() && state.size == size).then_some(state))
        }
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(_) => Err(io_failure()),
    }
}
impl FilesystemArchive {
    /// Test exact membership only. Never substitute a byte proof or follow
    /// symlinks. Only ENOENT in a stable, readable registered folder counts.
    pub fn absent_names(&self, folder: &str, names: &[(String, i64)]) -> Result<Vec<bool>> {
        let mut root = self.verified_root(self.archive_uuid)?;
        let dir = root.profile(folder, false)?;
        let before = FileState::file(&dir)?;
        let mut exact = std::collections::HashSet::new();
        let mut observed = std::collections::HashSet::new();
        for item in posix::Dir::read_from(&dir).map_err(|_| io_failure())? {
            let item = item.map_err(|_| io_failure())?;
            let name = item.file_name().to_str().map_err(|_| integrity_failure())?;
            exact.insert(name.to_owned());
            observed.insert(folder_identity(name));
        }
        let mut absent = Vec::with_capacity(names.len());
        for (name, size) in names {
            validate_folder_component(name)?;
            match posix::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => {
                    let entry = FileState::from_stat(stat)?;
                    if !entry.is_regular()
                        || i64::try_from(entry.size).ok() != Some(*size)
                        || !exact.contains(name)
                    {
                        return Err(integrity_failure());
                    }
                    root.mount.check_name(&dir, name)?;
                    absent.push(false);
                }
                Err(rustix::io::Errno::NOENT) if !observed.contains(&folder_identity(name)) => {
                    absent.push(true)
                }
                Err(_) => return Err(io_failure()),
            }
        }
        root.verify_child(folder, before.directory_identity())?;
        if before != FileState::file(&dir)? {
            return Err(integrity_failure());
        }
        root.verify()?;
        Ok(absent)
    }
    /// The bytes of a photo, when they are the expected ones. Never searches adjacent names or
    /// repairs anything.
    pub fn photo_bytes(
        &self,
        folder: &str,
        name: &str,
        expected: &ByteIdentity,
    ) -> Result<Vec<u8>> {
        expected.validate()?;
        validate_folder_component(name)?;
        let mut root = self.verified_root(self.archive_uuid)?;
        let dir = root.profile(folder, false)?;
        let key = FileState::file(&dir)?.directory_identity();
        let before = root.live_file(&dir, name)?;
        let (bytes, actual, state) = checked_read(&dir, name, expected.byte_size)?;
        if before != state || actual != *expected || root.live_file(&dir, name)? != state {
            return Err(integrity_failure());
        }
        root.verify_child(folder, key)?;
        root.verify()?;
        Ok(bytes)
    }

    pub(crate) fn verified_root(&self, archive_uuid: Uuid) -> Result<VerifiedArchiveRoot> {
        if archive_uuid != self.archive_uuid {
            return Err(Error::conflict(
                "Database and local archive identities differ.",
            ));
        }
        let root = directory(&self.archive_root)?;
        let identity = FileState::file(&root)?.directory_identity();
        let mount = ArchiveMount::held(&root)?;
        if self.require_mount {
            let parent = self.archive_root.parent().ok_or_else(io_failure)?;
            if identity.0 == fs::metadata(parent).map_err(|_| io_failure())?.dev() {
                return Err(Error::unavailable(
                    "Archive root is not a mounted filesystem.",
                ));
            }
        }
        mount.check_name(&root, ARCHIVE_SENTINEL).map_err(|error| {
            if error.code == "publication_integrity" {
                io_failure()
            } else {
                error
            }
        })?;
        let mut sentinel = File::from(
            posix::openat(
                &root,
                ARCHIVE_SENTINEL,
                OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| io_failure())?,
        );
        mount.check_file(&sentinel)?;
        let sentinel_state = FileState::file(&sentinel)?;
        if !sentinel_state.is_regular() {
            return Err(io_failure());
        }
        let bytes = sentinel_bytes(&mut sentinel)?;
        let value = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|v| Uuid::parse_str(v.trim()).ok());
        if bytes.len() > 128 || value != Some(self.archive_uuid) {
            return Err(Error::unavailable("Archive sentinel identity is invalid."));
        }
        let root = VerifiedArchiveRoot {
            directory: root,
            path: self.archive_root.clone(),
            identity,
            mount,
            sentinel,
            sentinel_state,
            sentinel_bytes: bytes,
        };
        root.verify_live()?;
        Ok(root)
    }

    fn matching_name(
        &self,
        root: &VerifiedArchiveRoot,
        directory: &File,
        identity: &ByteIdentity,
        name: &str,
        source: &str,
    ) -> Result<Option<PublishedFile>> {
        if validate_folder_component(name).is_err() {
            return Ok(None);
        }
        let Some(state) = file_of_size(directory, name, identity.byte_size)? else {
            return Ok(None);
        };
        let mut file = root.open_file(directory, name)?;
        if FileState::file(&file)? != state {
            return Err(integrity_failure());
        }
        let observed = hash_reader(&mut file, identity.byte_size)?;
        if FileState::file(&file)? != state || root.live_file(directory, name)? != state {
            return Err(integrity_failure());
        }
        Ok((&observed == identity).then(|| PublishedFile {
            filename: name.into(),
            byte_size: state.size,
            mtime_ns: state.mtime_ns,
            adopted: true,
            adoption_source: Some(source.into()),
        }))
    }
    pub(super) fn matching(
        &self,
        root: &VerifiedArchiveRoot,
        directory: &File,
        identity: &ByteIdentity,
        candidates: &[ArchiveCandidate],
    ) -> Result<Option<PublishedFile>> {
        let mut seen = std::collections::HashSet::new();
        for candidate in candidates {
            if seen.insert(candidate.filename.clone())
                && let Some(published) = self.matching_name(
                    root,
                    directory,
                    identity,
                    &candidate.filename,
                    &candidate.source,
                )?
            {
                return Ok(Some(published));
            }
        }
        // Every name is asked for its size, and only the few of the right one are put in order.
        let mut fallback = Vec::new();
        for entry in posix::Dir::read_from(directory).map_err(|_| io_failure())? {
            let entry = entry.map_err(|_| io_failure())?;
            if let Ok(name) = entry.file_name().to_str()
                && !matches!(name, "." | "..")
                && !seen.contains(name)
                && file_of_size(directory, name, identity.byte_size)?.is_some()
            {
                fallback.push(name.to_owned());
            }
        }
        fallback.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
        for name in fallback {
            if let Some(published) =
                self.matching_name(root, directory, identity, &name, "profile_folder")?
            {
                return Ok(Some(published));
            }
        }
        Ok(None)
    }
}
impl ArchiveStorage for FilesystemArchive {
    fn confirms_absence(&self, folder: &str, name: &str, byte_size: u64) -> bool {
        self.sees(folder, name, byte_size) == Some(false)
    }
    fn sees(&self, folder: &str, name: &str, byte_size: u64) -> Option<bool> {
        let size = i64::try_from(byte_size).ok()?;
        let absent = self.absent_names(folder, &[(name.to_owned(), size)]).ok()?;
        absent.first().map(|absent| !absent)
    }
    fn folder_names(&self, folder: &str) -> Result<Vec<String>> {
        match self.read_folder(folder)? {
            Folder::Open { entries, .. } => {
                Ok(entries.into_iter().map(|entry| entry.name).collect())
            }
            Folder::Missing => Ok(Vec::new()),
            Folder::Blocked => Err(io_failure()),
        }
    }
    fn owner(&self) -> Result<Option<Uuid>> {
        self.named_owner()
    }
    fn belongs_to(&self, server: Uuid) -> Result<()> {
        self.name_owner(server)
    }
    fn verify_archive(&self, archive_uuid: Uuid) -> Result<()> {
        let mut root = self.verified_root(archive_uuid)?;
        // Effective access uses the service identity and refuses a read-only mount.
        // Readiness must not create test data or change the archive.
        let writable = |dir: &File| {
            posix::accessat(
                dir,
                ".",
                Access::READ_OK | Access::WRITE_OK | Access::EXEC_OK,
                AtFlags::EACCESS,
            )
            .map_err(|_| Error::unavailable("Archive write access is unavailable."))
        };
        writable(&root.directory)?;
        match posix::statat(
            &root.directory,
            ARCHIVE_TEMP_DIRECTORY,
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Ok(_) => {
                let temp =
                    root.open_child_directory(ARCHIVE_TEMP_DIRECTORY, false, Mode::empty())?;
                writable(&temp)?;
                root.verify_child(
                    ARCHIVE_TEMP_DIRECTORY,
                    FileState::file(&temp)?.directory_identity(),
                )?;
            }
            Err(rustix::io::Errno::NOENT) => (),
            Err(_) => return Err(io_failure()),
        }
        root.verify()
    }
    fn prove_writable(&self) -> Result<()> {
        self.write_and_remove()
    }
    fn has_room(&self) -> Result<bool> {
        Ok(enough_room(room(&self.archive_root)?))
    }
    fn clear_unfinished(&self) -> Result<usize> {
        let now = SystemTime::now();
        let mut cleared = 0;
        for shard in 0..=u8::MAX {
            let staging = directory(&self.staging_root)?;
            let shard = format!("{shard:02x}");
            match posix::statat(&staging, &shard, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(_) => {
                    let folder = child_directory(&staging, &shard, false, Mode::empty())?;
                    cleared += clear_unfinished(&folder, now)?;
                }
                Err(rustix::io::Errno::NOENT) => (),
                Err(_) => return Err(io_failure()),
            }
        }
        let mut root = self.verified_root(self.archive_uuid)?;
        match posix::statat(
            &root.directory,
            ARCHIVE_TEMP_DIRECTORY,
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Ok(_) => {
                let folder =
                    root.open_child_directory(ARCHIVE_TEMP_DIRECTORY, false, Mode::empty())?;
                root.verify()?;
                cleared += clear_unfinished(&folder, now)?;
            }
            Err(rustix::io::Errno::NOENT) => (),
            Err(_) => return Err(io_failure()),
        }
        root.verify()?;
        Ok(cleared)
    }
    fn read_staged(&self, object_key: &str, maximum_bytes: u64) -> Result<StagedPayload> {
        let (shard, name) = staging_key(object_key)?;
        let root = directory(&self.staging_root)?;
        let parent = child_directory(&root, shard, false, Mode::empty())?;
        let (payload, identity, state) = checked_read(&parent, name, maximum_bytes)?;
        Ok(StagedPayload {
            payload,
            identity,
            mtime_ns: state.mtime_ns,
        })
    }
    fn remove_staged(&self, object_key: &str) -> Result<()> {
        let (shard, name) = staging_key(object_key)?;
        let root = directory(&self.staging_root)?;
        let parent = child_directory(&root, shard, false, Mode::empty())?;
        match posix::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(rustix::io::Errno::NOENT) => return Ok(()),
            Err(_) => return Err(io_failure()),
            Ok(state) if state.st_mode & 0o170000 != 0o100000 => {
                return Err(Error::conflict(
                    "Terminal staged object is not a regular file.",
                ));
            }
            Ok(_) => (),
        }
        posix::unlinkat(&parent, name, AtFlags::empty()).map_err(|_| io_failure())?;
        parent.sync_all().map_err(|_| io_failure())
    }
    fn verify_existing(
        &self,
        request: ArchiveVerificationRequest<'_>,
    ) -> Result<Option<Box<dyn PublicationEvidence>>> {
        let mut root = self.verified_root(request.archive_uuid)?;
        validate_existing_folder(request.folder)?;
        let mut holder = root.directory.try_clone().map_err(|_| io_failure())?;
        for part in parts(request.folder) {
            match posix::statat(&holder, part, AtFlags::SYMLINK_NOFOLLOW) {
                Err(rustix::io::Errno::NOENT) => {
                    root.verify()?;
                    return Ok(None);
                }
                Err(_) => return Err(io_failure()),
                // A file or a link has the name of the folder now.
                Ok(state) if state.st_mode & 0o170000 != 0o040000 => {
                    root.verify()?;
                    return Ok(None);
                }
                Ok(_) => (),
            }
            holder = root.open_directory(&holder, part)?;
        }
        let parent = root.profile(request.folder, false)?;
        let parent_identity = FileState::file(&parent)?.directory_identity();
        match self.matching(&root, &parent, request.identity, request.candidates)? {
            Some(file) => Ok(Some(Box::new(ArchiveGuard::new(
                root,
                parent,
                request.folder,
                file,
                request.identity.clone(),
            )?))),
            None => {
                root.verify_child(request.folder, parent_identity)?;
                root.verify()?;
                Ok(None)
            }
        }
    }

    fn reopen_publication(
        &self,
        archive_uuid: Uuid,
        folder: &str,
        identity: &ByteIdentity,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>> {
        validate_folder_component(&expected.filename)?;
        if expected.byte_size != identity.byte_size
            || expected.adopted != expected.adoption_source.is_some()
        {
            return Err(integrity_failure());
        }
        let mut root = self.verified_root(archive_uuid)?;
        let parent = root.profile(folder, false)?;
        let guard = ArchiveGuard::new(root, parent, folder, expected.clone(), identity.clone())?;
        if guard.published() != expected {
            return Err(integrity_failure());
        }
        Ok(Box::new(guard))
    }

    fn publish(&self, request: PublicationRequest<'_>) -> Result<Box<dyn PublicationEvidence>> {
        let mut root = self.verified_root(request.archive_uuid)?;
        validate_folder_component(request.folder)?;
        validate_folder_component(request.filename)?;
        ArchivePath::destination(
            request.archive_uuid,
            &format!("{}/{}", request.folder, request.filename),
        )?;
        if hash_bytes(request.payload)? != *request.identity {
            return Err(Error::conflict(
                "Publication bytes do not match their identity.",
            ));
        }
        let parent = root.profile(request.folder, true)?;
        reject_alias(&parent, request.filename)?;
        let parent_identity = FileState::file(&parent)?.directory_identity();
        if let Some(published) =
            self.matching(&root, &parent, request.identity, request.candidates)?
        {
            return Ok(Box::new(ArchiveGuard::new(
                root,
                parent,
                request.folder,
                published,
                request.identity.clone(),
            )?));
        }
        let temporary =
            root.open_child_directory(ARCHIVE_TEMP_DIRECTORY, true, Mode::from_raw_mode(0o700))?;
        let temporary_identity = FileState::file(&temporary)?.directory_identity();
        root.verify_child(ARCHIVE_TEMP_DIRECTORY, temporary_identity)?;
        let mut cleanup = TemporaryFile::archive(temporary, root.mount)?;
        let file = cleanup.file.as_mut().ok_or_else(io_failure)?;
        write_complete(file, request.payload)?;
        file.sync_all().map_err(|_| io_failure())?;
        let written_state = FileState::file(file)?;
        root.verify_child(request.folder, parent_identity)?;
        root.verify()?;
        root.verify_child(ARCHIVE_TEMP_DIRECTORY, temporary_identity)?;
        cleanup.verify_owned()?;
        let adopted = match posix::linkat(
            &cleanup.directory,
            cleanup.name.as_str(),
            &parent,
            request.filename,
            AtFlags::empty(),
        ) {
            Ok(()) => false,
            Err(rustix::io::Errno::EXIST) => true,
            Err(_) => return Err(io_failure()),
        };
        cleanup.unlink_owned()?;
        parent.sync_all().map_err(|_| io_failure())?;
        cleanup.directory.sync_all().map_err(|_| io_failure())?;
        let published = PublishedFile {
            filename: request.filename.into(),
            byte_size: written_state.size,
            mtime_ns: written_state.mtime_ns,
            adopted,
            adoption_source: adopted.then(|| "final_path".into()),
        };
        let guard = ArchiveGuard::new(
            root,
            parent,
            request.folder,
            published,
            request.identity.clone(),
        )?;
        if !adopted
            && (guard.file_state.device, guard.file_state.inode)
                != (written_state.device, written_state.inode)
        {
            return Err(integrity_failure());
        }
        Ok(Box::new(guard))
    }
}
