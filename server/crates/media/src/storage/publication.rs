//! A photo that was put into the archive, and the proof of it.
use super::*;

/// A stable guard is an owning capability; dropping it releases each FD exactly once.
pub struct ArchiveGuard {
    pub(super) root: VerifiedArchiveRoot,
    pub(super) directory: File,
    pub(super) file: File,
    pub(super) folder: String,
    pub(super) directory_identity: (u64, u64, u32),
    pub(super) file_state: FileState,
    pub(super) identity: ByteIdentity,
    pub(super) published: PublishedFile,
}
impl ArchiveGuard {
    pub(super) fn new(
        root: VerifiedArchiveRoot,
        directory: File,
        folder: &str,
        mut published: PublishedFile,
        identity: ByteIdentity,
    ) -> Result<Self> {
        let file = root.open_file(&directory, &published.filename)?;
        let file_state = FileState::file(&file)?;
        if !file_state.is_regular() {
            return Err(integrity_failure());
        }
        file.sync_all().map_err(|_| io_failure())?;
        directory.sync_all().map_err(|_| io_failure())?;
        published.byte_size = file_state.size;
        published.mtime_ns = file_state.mtime_ns;
        let mut result = Self {
            root,
            directory_identity: FileState::file(&directory)?.directory_identity(),
            directory,
            file,
            folder: folder.into(),
            file_state,
            identity,
            published,
        };
        result.verify()?;
        Ok(result)
    }
}
impl PublicationEvidence for ArchiveGuard {
    fn published(&self) -> &PublishedFile {
        &self.published
    }
    fn verify(&mut self) -> Result<()> {
        self.root.verify()?;
        self.root
            .verify_child(&self.folder, self.directory_identity)?;
        if FileState::file(&self.directory)?.directory_identity() != self.directory_identity
            || !self.file_state.is_regular()
            || FileState::file(&self.file)? != self.file_state
            || self
                .root
                .live_file(&self.directory, &self.published.filename)?
                != self.file_state
        {
            return Err(integrity_failure());
        }
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|_| io_failure())?;
        if hash_reader(&mut self.file, self.identity.byte_size).map_err(|error| {
            if error.kind == muselens_core::ErrorKind::Unavailable {
                error
            } else {
                integrity_failure()
            }
        })? != self.identity
            || FileState::file(&self.file)? != self.file_state
            || self
                .root
                .live_file(&self.directory, &self.published.filename)?
                != self.file_state
        {
            return Err(integrity_failure());
        }
        self.root
            .verify_child(&self.folder, self.directory_identity)?;
        self.root.verify()
    }
    fn read_payload(&mut self, maximum_bytes: u64) -> Result<Vec<u8>> {
        self.verify()?;
        if self.identity.byte_size > maximum_bytes {
            return Err(Error::conflict("Verified image exceeds the byte limit."));
        }
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|_| io_failure())?;
        let mut payload = Vec::with_capacity(self.identity.byte_size as usize);
        std::io::Read::by_ref(&mut self.file)
            .take(self.identity.byte_size + 1)
            .read_to_end(&mut payload)
            .map_err(|_| io_failure())?;
        if hash_bytes(&payload).map_err(|_| integrity_failure())? != self.identity {
            return Err(integrity_failure());
        }
        self.verify()?;
        Ok(payload)
    }
    fn evidence(&self, verification_stage: &str) -> Value {
        json!({"verification_stage":verification_stage,"filename":self.published.filename,"adopted":self.published.adopted,
            "adoption_source":self.published.adoption_source,"byte_size":self.identity.byte_size,"sha256":self.identity.sha256,
            "sha512":self.identity.sha512,"blake3":self.identity.blake3,"initial_device":self.file_state.device,
            "initial_inode":self.file_state.inode,"initial_mtime_ns":self.file_state.mtime_ns,"initial_ctime_ns":self.file_state.ctime_ns})
    }
}
