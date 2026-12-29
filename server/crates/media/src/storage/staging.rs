//! Uploads of the app, whole and checked before anything else sees them.
use super::*;
use muselens_core::base::refusals::Refusal;

/// Prove the configured staging root exists and is usable without creating or changing files.
pub fn verify_staging_root(path: &Path) -> Result<()> {
    let root = directory(path)?;
    posix::accessat(
        &root,
        ".",
        Access::READ_OK | Access::WRITE_OK | Access::EXEC_OK,
        AtFlags::EACCESS,
    )
    .map_err(|_| io_failure())
}
/// Enumerate only complete `.ready` staging objects; partial and unrelated entries are ignored.
pub fn staged_ready_keys(path: &Path) -> Result<Vec<String>> {
    let root = directory(path)?;
    let root_identity = FileState::file(&root)?.directory_identity();
    let mut shards = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| io_failure())? {
        let entry = entry.map_err(|_| io_failure())?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.len() != 2
            || !name
                .bytes()
                .all(|value| value.is_ascii_hexdigit() && !value.is_ascii_uppercase())
        {
            continue;
        }
        let shard = child_directory(&root, &name, false, Mode::empty())?;
        let path_identity = FileState::file(&directory(&entry.path())?)?.directory_identity();
        if FileState::file(&shard)?.directory_identity() != path_identity {
            return Err(integrity_failure());
        }
        shards.push((name, shard, entry.path(), path_identity));
    }
    if FileState::file(&root)?.directory_identity() != root_identity
        || FileState::file(&directory(path)?)?.directory_identity() != root_identity
    {
        return Err(integrity_failure());
    }
    let mut keys = Vec::new();
    for (shard_name, shard, shard_path, shard_identity) in shards {
        for entry in fs::read_dir(&shard_path).map_err(|_| io_failure())? {
            let entry = entry.map_err(|_| io_failure())?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let key = format!("{shard_name}/{name}");
            if staging_key(&key).is_err() {
                continue;
            }
            let state = FileState::live(&shard, &name)?;
            if !state.is_regular() {
                return Err(Error::broken("Ready staging object is not a regular file."));
            }
            keys.push(key);
        }
        if FileState::file(&shard)?.directory_identity() != shard_identity
            || FileState::file(&directory(&shard_path)?)?.directory_identity() != shard_identity
        {
            return Err(integrity_failure());
        }
    }
    keys.sort();
    Ok(keys)
}
pub(super) fn staging_key(value: &str) -> Result<(&str, &str)> {
    let (shard, name) = value
        .split_once('/')
        .ok_or_else(|| Error::broken("Invalid staging object key."))?;
    let id = name
        .strip_suffix(".ready")
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or_else(|| Error::broken("Invalid staging object key."))?;
    if shard.len() != 2
        || !shard
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        || format!("{id}.ready") != name
        || !id.simple().to_string().starts_with(shard)
    {
        return Err(Error::broken("Invalid staging object key."));
    }
    Ok((shard, name))
}
#[derive(Clone)]
pub struct StagingStore {
    pub(super) root: PathBuf,
    pub(super) maximum_bytes: u64,
}
pub enum UploadPreparation {
    Existing(ByteIdentity),
    Writer(Box<UploadWriter>),
}
impl StagingStore {
    pub fn new(root: PathBuf, maximum_bytes: u64) -> Self {
        Self {
            root,
            maximum_bytes: maximum_bytes.min(MAX_IMAGE_BYTES),
        }
    }
    pub fn verify_readiness(&self) -> Result<()> {
        verify_staging_root(&self.root)
    }
    pub fn begin(
        &self,
        object_key: &str,
        declared_size: u64,
        client_sha256: &str,
    ) -> Result<UploadPreparation> {
        if !(1..=self.maximum_bytes).contains(&declared_size)
            || client_sha256.len() != 64
            || !client_sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Upload declaration is invalid.",
            ));
        }
        let (shard, name) = staging_key(object_key)?;
        let root = directory(&self.root)?;
        let parent = child_directory(&root, shard, true, Mode::from_raw_mode(0o700))?;
        match posix::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => {
                let (_, identity, _) = checked_read(&parent, name, self.maximum_bytes)?;
                if identity.byte_size == declared_size && identity.sha256 == client_sha256 {
                    parent.sync_all().map_err(|_| io_failure())?;
                    return Ok(UploadPreparation::Existing(identity));
                }
                // The request that brought these bytes was cut off before anybody knew of them,
                // or this one could not have been reserved. Then the photo came as another file.
                tracing::info!(
                    event = "cut_off_upload_replaced",
                    stage = "staging",
                    "Bytes that a cut off upload left behind give way to another file"
                );
                posix::unlinkat(&parent, name, AtFlags::empty()).map_err(|_| io_failure())?;
            }
            Err(rustix::io::Errno::NOENT) => (),
            Err(_) => return Err(io_failure()),
        }
        let partial = format!(".{name}.{}.part", Uuid::new_v4());
        let fd = posix::openat(
            &parent,
            partial.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|_| io_failure())?;
        Ok(UploadPreparation::Writer(Box::new(UploadWriter {
            temporary: TemporaryFile {
                directory: parent,
                name: partial,
                file: Some(File::from(fd)),
                linked: false,
                archive_mount: None,
                closed_archive_state: None,
            },
            ready_name: name.into(),
            declared_size,
            client_sha256: client_sha256.into(),
            size: 0,
            sha256: Sha256::new(),
            sha512: Sha512::new(),
            blake3: blake3::Hasher::new(),
        })))
    }
}
pub struct UploadWriter {
    pub(super) temporary: TemporaryFile,
    ready_name: String,
    declared_size: u64,
    client_sha256: String,
    pub(super) size: u64,
    pub(super) sha256: Sha256,
    pub(super) sha512: Sha512,
    pub(super) blake3: blake3::Hasher,
}
impl UploadWriter {
    pub fn write_chunk(&mut self, chunk: &[u8]) -> Result<()> {
        let next = self.size.checked_add(chunk.len() as u64).ok_or_else(|| {
            Error::refused(Refusal::UploadCut, "Upload exceeds declared byte size.")
        })?;
        if next > self.declared_size {
            return Err(Error::refused(
                Refusal::UploadCut,
                "Upload exceeds declared byte size.",
            ));
        }
        write_complete(self.temporary.file.as_mut().ok_or_else(io_failure)?, chunk)?;
        self.sha256.update(chunk);
        self.sha512.update(chunk);
        self.blake3.update(chunk);
        self.size = next;
        Ok(())
    }
    pub fn finish(mut self) -> Result<ByteIdentity> {
        let identity = ByteIdentity {
            byte_size: self.size,
            sha256: hex::encode(self.sha256.clone().finalize()),
            sha512: hex::encode(self.sha512.clone().finalize()),
            blake3: self.blake3.clone().finalize().to_hex().to_string(),
        };
        identity.validate()?;
        if self.size != self.declared_size || identity.sha256 != self.client_sha256 {
            return Err(Error::refused(
                Refusal::UploadCut,
                "Upload length or SHA-256 disagrees with its declaration.",
            ));
        }
        self.temporary
            .file
            .as_ref()
            .ok_or_else(io_failure)?
            .sync_all()
            .map_err(|_| io_failure())?;
        drop(self.temporary.file.take());
        match posix::linkat(
            &self.temporary.directory,
            self.temporary.name.as_str(),
            &self.temporary.directory,
            self.ready_name.as_str(),
            AtFlags::empty(),
        ) {
            Ok(()) => (),
            Err(rustix::io::Errno::EXIST) => {
                let (_, existing, _) = checked_read(
                    &self.temporary.directory,
                    &self.ready_name,
                    self.declared_size,
                )?;
                if existing != identity {
                    return Err(Error::refused(
                        Refusal::UploadCut,
                        "Concurrent ready upload contains different bytes.",
                    ));
                }
            }
            Err(_) => return Err(io_failure()),
        }
        posix::unlinkat(
            &self.temporary.directory,
            self.temporary.name.as_str(),
            AtFlags::empty(),
        )
        .map_err(|_| io_failure())?;
        self.temporary.linked = true;
        self.temporary
            .directory
            .sync_all()
            .map_err(|_| io_failure())?;
        Ok(identity)
    }
}
