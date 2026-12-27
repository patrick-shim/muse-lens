//! Descriptor-relative durable staging and no-overwrite archive publication.
use crate::{
    bytes::{hash_bytes, hash_reader},
    mover::{ArchiveFiles, Folder},
};
use muselens_core::{
    Error, Result,
    archive_path::ArchivePath,
    media::{
        ArchiveCandidate, ArchiveStorage, ArchiveVerificationRequest, ByteIdentity,
        MAX_IMAGE_BYTES, PublicationEvidence, PublicationRequest, PublishedFile, StagedPayload,
    },
    profiles::{folder_identity, validate_folder_component},
};
use rustix::fs::{self as posix, Access, AtFlags, Mode, OFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn write_complete(writer: &mut impl Write, payload: &[u8]) -> Result<()> {
    writer.write_all(payload).map_err(|_| io_failure())
}
pub(crate) fn io_failure() -> Error {
    Error::unavailable("Filesystem operation could not be completed safely.")
}
fn integrity_failure() -> Error {
    Error::new(
        muselens_core::ErrorKind::Conflict,
        "publication_integrity",
        "Archive publication bytes or live pathname changed.",
    )
}
fn directory(path: &Path) -> Result<File> {
    let fd = posix::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| io_failure())?;
    Ok(File::from(fd))
}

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
                return Err(Error::conflict(
                    "Ready staging object is not a regular file.",
                ));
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
fn child_directory(parent: &File, name: &str, create: bool, mode: Mode) -> Result<File> {
    if create {
        match posix::mkdirat(parent, name, mode) {
            Ok(()) => parent.sync_all().map_err(|_| io_failure())?,
            Err(rustix::io::Errno::EXIST) => (),
            Err(_) => return Err(io_failure()),
        }
    }
    let fd = posix::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| io_failure())?;
    Ok(File::from(fd))
}
fn child_file(parent: &File, name: &str) -> Result<File> {
    posix::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|_| io_failure())
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileState {
    device: u64,
    inode: u64,
    mode: u32,
    pub(crate) size: u64,
    pub(crate) mtime_ns: i64,
    pub(crate) ctime_ns: i64,
}
impl FileState {
    fn metadata(meta: &fs::Metadata) -> Result<Self> {
        let mtime_ns = meta
            .mtime()
            .checked_mul(1_000_000_000)
            .and_then(|v| v.checked_add(meta.mtime_nsec()))
            .ok_or_else(io_failure)?;
        let ctime_ns = meta
            .ctime()
            .checked_mul(1_000_000_000)
            .and_then(|v| v.checked_add(meta.ctime_nsec()))
            .ok_or_else(io_failure)?;
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            mode: meta.mode(),
            size: meta.len(),
            mtime_ns,
            ctime_ns,
        })
    }
    pub(crate) fn file(file: &File) -> Result<Self> {
        Self::metadata(&file.metadata().map_err(|_| io_failure())?)
    }
    fn live(parent: &File, name: &str) -> Result<Self> {
        let status = posix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| integrity_failure())?;
        Self::from_stat(status)
    }
    // rustix exposes platform-native stat field widths (macOS and Linux differ).
    #[allow(clippy::useless_conversion)]
    fn from_stat(status: posix::Stat) -> Result<Self> {
        Ok(Self {
            device: u64::try_from(status.st_dev).map_err(|_| integrity_failure())?,
            inode: status.st_ino,
            mode: u32::from(status.st_mode),
            size: u64::try_from(status.st_size).map_err(|_| integrity_failure())?,
            mtime_ns: status
                .st_mtime
                .checked_mul(1_000_000_000)
                .and_then(|v| v.checked_add(i64::try_from(status.st_mtime_nsec).ok()?))
                .ok_or_else(integrity_failure)?,
            ctime_ns: status
                .st_ctime
                .checked_mul(1_000_000_000)
                .and_then(|v| v.checked_add(i64::try_from(status.st_ctime_nsec).ok()?))
                .ok_or_else(integrity_failure)?,
        })
    }
    pub(crate) fn is_regular(self) -> bool {
        self.mode & 0o170000 == 0o100000
    }
    fn directory_identity(self) -> (u64, u64, u32) {
        (self.device, self.inode, self.mode)
    }
}
fn checked_read(
    parent: &File,
    name: &str,
    maximum: u64,
) -> Result<(Vec<u8>, ByteIdentity, FileState)> {
    let before = FileState::live(parent, name)?;
    if !before.is_regular() || !(1..=maximum.min(MAX_IMAGE_BYTES)).contains(&before.size) {
        return Err(Error::conflict("Image file is not a bounded regular file."));
    }
    let mut file = child_file(parent, name)?;
    if FileState::file(&file)? != before {
        return Err(integrity_failure());
    }
    let mut payload = Vec::with_capacity(usize::try_from(before.size).map_err(|_| io_failure())?);
    std::io::Read::by_ref(&mut file)
        .take(before.size + 1)
        .read_to_end(&mut payload)
        .map_err(|_| io_failure())?;
    let identity = hash_bytes(&payload)?;
    if identity.byte_size != before.size
        || FileState::file(&file)? != before
        || FileState::live(parent, name)? != before
    {
        return Err(integrity_failure());
    }
    Ok((payload, identity, before))
}
fn staging_key(value: &str) -> Result<(&str, &str)> {
    let (shard, name) = value
        .split_once('/')
        .ok_or_else(|| Error::conflict("Invalid staging object key."))?;
    let id = name
        .strip_suffix(".ready")
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or_else(|| Error::conflict("Invalid staging object key."))?;
    if shard.len() != 2
        || !shard
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        || format!("{id}.ready") != name
        || !id.simple().to_string().starts_with(shard)
    {
        return Err(Error::conflict("Invalid staging object key."));
    }
    Ok((shard, name))
}

/// The file at the root of an archive that names it.
pub const ARCHIVE_SENTINEL: &str = ".instagram-archive-id";
pub(crate) const ARCHIVE_TEMP_DIRECTORY: &str = ".instagram-tmp";

fn archive_root_unavailable() -> Error {
    Error::unavailable("The live archive root or sentinel identity changed.")
}

fn archive_entry_failure(error: rustix::io::Errno) -> Error {
    match error {
        rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR | rustix::io::Errno::LOOP => {
            integrity_failure()
        }
        _ => io_failure(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArchiveMount(u64);
impl ArchiveMount {
    #[cfg(target_os = "linux")]
    fn statx(
        directory: &File,
        name: &str,
        flags: AtFlags,
        requested: posix::StatxFlags,
        required: posix::StatxFlags,
    ) -> Result<posix::Statx> {
        let status =
            posix::statx(directory, name, flags, requested).map_err(archive_entry_failure)?;
        if !posix::StatxFlags::from_bits_retain(status.stx_mask).contains(required) {
            return Err(Error::unavailable(
                "Archive mount identity or entry metadata is unavailable.",
            ));
        }
        Ok(status)
    }

    #[cfg(target_os = "linux")]
    fn at(directory: &File, name: &str, flags: AtFlags) -> Result<Self> {
        use posix::StatxFlags;
        let status = Self::statx(
            directory,
            name,
            flags,
            StatxFlags::MNT_ID,
            StatxFlags::MNT_ID,
        )?;
        Ok(Self(status.stx_mnt_id))
    }

    fn held(file: &File) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            Self::at(file, "", AtFlags::EMPTY_PATH)
        }

        // The deployed worker is Linux. macOS builds exercise local filesystem fixtures.
        #[cfg(not(target_os = "linux"))]
        file.metadata()
            .map(|metadata| Self(metadata.dev()))
            .map_err(|_| io_failure())
    }

    fn require(self, observed: Self) -> Result<()> {
        if self != observed {
            return Err(Error::unavailable(
                "Archive entry is outside the verified mount.",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_file(self, file: &File) -> Result<()> {
        self.require(Self::held(file)?)
    }

    fn check_name(self, parent: &File, name: &str) -> Result<()> {
        #[cfg(target_os = "linux")]
        let observed = Self::at(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;

        #[cfg(not(target_os = "linux"))]
        let observed = Self(
            u64::try_from(
                posix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
                    .map_err(archive_entry_failure)?
                    .st_dev,
            )
            .map_err(|_| io_failure())?,
        );
        self.require(observed)
    }

    #[cfg(target_os = "linux")]
    fn live_file(self, parent: &File, name: &str) -> Result<FileState> {
        use posix::StatxFlags;
        let status = Self::statx(
            parent,
            name,
            AtFlags::SYMLINK_NOFOLLOW,
            StatxFlags::MNT_ID | StatxFlags::BASIC_STATS,
            StatxFlags::MNT_ID
                | StatxFlags::TYPE
                | StatxFlags::MODE
                | StatxFlags::INO
                | StatxFlags::SIZE
                | StatxFlags::MTIME
                | StatxFlags::CTIME,
        )?;
        self.require(Self(status.stx_mnt_id))?;
        let nanos = |time: posix::StatxTimestamp| {
            time.tv_sec
                .checked_mul(1_000_000_000)
                .and_then(|v| v.checked_add(i64::from(time.tv_nsec)))
                .ok_or_else(integrity_failure)
        };
        Ok(FileState {
            device: posix::makedev(status.stx_dev_major, status.stx_dev_minor),
            inode: status.stx_ino,
            mode: u32::from(status.stx_mode),
            size: status.stx_size,
            mtime_ns: nanos(status.stx_mtime)?,
            ctime_ns: nanos(status.stx_ctime)?,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn live_file(self, parent: &File, name: &str) -> Result<FileState> {
        let status = posix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(archive_entry_failure)?;
        let state = FileState::from_stat(status)?;
        self.require(Self(state.device))?;
        Ok(state)
    }
}

fn sentinel_bytes(file: &mut File) -> Result<Vec<u8>> {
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
fn reject_alias(parent: &File, requested: &str) -> Result<()> {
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

fn parts(folder: &str) -> impl Iterator<Item = &str> {
    folder.split('/').filter(|_| !folder.is_empty())
}
/// The path of a folder below the archive. An empty path is the archive itself.
fn validate_existing_folder(folder: &str) -> Result<()> {
    if folder.len() >= 4096 {
        return Err(Error::invalid("The archive folder is invalid."));
    }
    parts(folder).try_for_each(validate_folder_component)
}

pub(crate) struct VerifiedArchiveRoot {
    pub(crate) directory: File,
    path: PathBuf,
    identity: (u64, u64, u32),
    pub(crate) mount: ArchiveMount,
    sentinel: File,
    sentinel_state: FileState,
    sentinel_bytes: Vec<u8>,
}
impl VerifiedArchiveRoot {
    fn verify_live(&self) -> Result<()> {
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
    fn profile(&mut self, folder: &str, create: bool) -> Result<File> {
        if !create {
            validate_existing_folder(folder)?;
            self.verify()?;
            return self.open_existing(folder);
        }
        validate_folder_component(folder)?;
        self.verify()?;
        reject_alias(&self.directory, folder)?;
        let child = self.open_child_directory(folder, true, Mode::from_raw_mode(0o755))?;
        self.directory.sync_all().map_err(|_| io_failure())?;
        Ok(child)
    }

    /// Follows no link on the whole way.
    fn open_existing(&self, folder: &str) -> Result<File> {
        let mut directory = self.directory.try_clone().map_err(|_| io_failure())?;
        for part in parts(folder) {
            directory = self.open_directory(&directory, part)?;
        }
        Ok(directory)
    }

    fn open_child_directory(&self, name: &str, create: bool, mode: Mode) -> Result<File> {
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

    fn verify_child(&self, name: &str, expected: (u64, u64, u32)) -> Result<()> {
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

/// A stable guard is an owning capability; dropping it releases each FD exactly once.
pub struct ArchiveGuard {
    root: VerifiedArchiveRoot,
    directory: File,
    file: File,
    folder: String,
    directory_identity: (u64, u64, u32),
    file_state: FileState,
    identity: ByteIdentity,
    published: PublishedFile,
}
impl ArchiveGuard {
    fn new(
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

#[derive(Clone)]
pub struct FilesystemArchive {
    pub staging_root: PathBuf,
    pub archive_root: PathBuf,
    pub archive_uuid: Uuid,
    pub require_mount: bool,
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
    /// The bytes of a photo of at most 20 MB, when they are the expected ones. Never searches
    /// adjacent names or repairs anything.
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
        let (bytes, actual, state) =
            checked_read(&dir, name, expected.byte_size.min(20 * 1024 * 1024))?;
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

    /// Test that the configured archive supports durable writes using its held mount.
    pub fn probe_archive_durability(&self, staging_device: u64) -> Result<()> {
        let mut root = self.verified_root(self.archive_uuid)?;
        if root.identity.0 == staging_device {
            return Err(Error::invalid(
                "Upload staging must use a local filesystem separate from the archive.",
            ));
        }
        let expected = self.archive_uuid.to_string();
        if root.sentinel_bytes != expected.as_bytes()
            && root.sentinel_bytes != format!("{expected}\n").as_bytes()
        {
            return Err(Error::conflict(
                "The mounted archive identity does not match configuration.",
            ));
        }
        let directory = root.open_child_directory(ARCHIVE_TEMP_DIRECTORY, false, Mode::empty())?;
        let metadata = directory.metadata().map_err(|_| io_failure())?;
        if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err(Error::invalid(
                "The archive temporary directory must be owned by this account and private.",
            ));
        }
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
        let state = match posix::statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(status) => FileState::from_stat(status)?,
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(_) => return Err(io_failure()),
        };
        if !state.is_regular() || state.size != identity.byte_size {
            return Ok(None);
        }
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
    fn matching(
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
        let mut fallback = Vec::new();
        for entry in posix::Dir::read_from(directory).map_err(|_| io_failure())? {
            let entry = entry.map_err(|_| io_failure())?;
            if let Ok(name) = entry.file_name().to_str()
                && !matches!(name, "." | "..")
            {
                fallback.push(name.to_owned());
            }
        }
        fallback.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        for name in fallback {
            if seen.insert(name.clone())
                && let Some(published) =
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
        match ArchiveFiles::names(self, folder)? {
            Folder::Open { entries, .. } => {
                Ok(entries.into_iter().map(|entry| entry.name).collect())
            }
            Folder::Missing => Ok(Vec::new()),
            Folder::Blocked => Err(io_failure()),
        }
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
struct TemporaryFile {
    directory: File,
    name: String,
    file: Option<File>,
    linked: bool,
    archive_mount: Option<ArchiveMount>,
    closed_archive_state: Option<FileState>,
}
impl TemporaryFile {
    fn archive(directory: File, mount: ArchiveMount) -> Result<Self> {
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

    fn verify_owned(&self) -> Result<()> {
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

    fn unlink_owned(&mut self) -> Result<()> {
        self.unlink_owned_with(|temporary| {
            posix::unlinkat(
                &temporary.directory,
                temporary.name.as_str(),
                AtFlags::empty(),
            )
            .map_err(|_| io_failure())
        })
    }

    fn unlink_owned_with(&mut self, unlink: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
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

#[derive(Clone)]
pub struct StagingStore {
    root: PathBuf,
    maximum_bytes: u64,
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
            return Err(Error::conflict("Upload declaration is invalid."));
        }
        let (shard, name) = staging_key(object_key)?;
        let root = directory(&self.root)?;
        let parent = child_directory(&root, shard, true, Mode::from_raw_mode(0o700))?;
        match posix::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => {
                let (_, identity, _) = checked_read(&parent, name, declared_size)?;
                if identity.byte_size != declared_size || identity.sha256 != client_sha256 {
                    return Err(Error::conflict("Upload ready file has conflicting bytes."));
                }
                parent.sync_all().map_err(|_| io_failure())?;
                return Ok(UploadPreparation::Existing(identity));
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
    temporary: TemporaryFile,
    ready_name: String,
    declared_size: u64,
    client_sha256: String,
    size: u64,
    sha256: Sha256,
    sha512: Sha512,
    blake3: blake3::Hasher,
}
impl UploadWriter {
    pub fn write_chunk(&mut self, chunk: &[u8]) -> Result<()> {
        let next = self
            .size
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| Error::conflict("Upload exceeds declared byte size."))?;
        if next > self.declared_size {
            return Err(Error::conflict("Upload exceeds declared byte size."));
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
            return Err(Error::conflict(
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
                    return Err(Error::conflict(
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

#[cfg(test)]
mod tests {
    use super::*;
    struct ZeroProgress;
    impl Write for ZeroProgress {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Ok(0)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct ShortWrites(Vec<u8>);
    impl Write for ShortWrites {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let count = bytes.len().min(2);
            self.0.extend_from_slice(&bytes[..count]);
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn archive_unlink_closes_its_writer_first_and_drop_refuses_a_replaced_name() {
        let root = tempfile::TempDir::new().unwrap();
        let parent = directory(root.path()).unwrap();
        let mount = ArchiveMount::held(&parent).unwrap();
        let mut temporary = TemporaryFile::archive(parent, mount).unwrap();
        let original = root.path().join(&temporary.name);
        let published = root.path().join("photo.jpg");
        let payload = b"archive original";
        let writer = temporary.file.as_mut().unwrap();
        write_complete(writer, payload).unwrap();
        writer.sync_all().unwrap();
        std::fs::hard_link(&original, &published).unwrap();

        let error = temporary
            .unlink_owned_with(|owned| {
                assert!(owned.file.is_none());
                assert!(original.is_file());
                Err(io_failure())
            })
            .unwrap_err();
        assert_eq!(error.kind, muselens_core::ErrorKind::Unavailable);

        std::fs::remove_file(&original).unwrap();
        std::fs::write(&original, b"replacement").unwrap();
        assert_eq!(
            temporary.unlink_owned().unwrap_err().code,
            "publication_integrity"
        );
        drop(temporary);
        assert_eq!(std::fs::read(&original).unwrap(), b"replacement");
        assert_eq!(std::fs::read(&published).unwrap(), payload);
    }

    #[test]
    fn verified_root_refuses_profile_creation_after_its_path_is_replaced() {
        let root = tempfile::TempDir::new().unwrap();
        let archive = FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().join("archive"),
            archive_uuid: Uuid::new_v4(),
            require_mount: false,
        };
        std::fs::create_dir(&archive.archive_root).unwrap();
        std::fs::write(
            archive.archive_root.join(ARCHIVE_SENTINEL),
            archive.archive_uuid.to_string(),
        )
        .unwrap();
        let mut verified = archive.verified_root(archive.archive_uuid).unwrap();
        let displaced = root.path().join("displaced");
        std::fs::rename(&archive.archive_root, &displaced).unwrap();
        std::fs::create_dir(&archive.archive_root).unwrap();

        assert_eq!(
            verified.profile("Profile", true).unwrap_err().kind,
            muselens_core::ErrorKind::Unavailable
        );
        assert!(!archive.archive_root.join("Profile").exists());
        assert!(!displaced.join("Profile").exists());
    }

    #[test]
    fn published_metadata_comes_from_the_same_durable_descriptor_as_the_byte_proof() {
        let root = tempfile::TempDir::new().unwrap();
        let archive = FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().into(),
            archive_uuid: Uuid::new_v4(),
            require_mount: false,
        };
        std::fs::write(
            root.path().join(ARCHIVE_SENTINEL),
            archive.archive_uuid.to_string(),
        )
        .unwrap();
        let mut verified = archive.verified_root(archive.archive_uuid).unwrap();
        let directory = verified.profile("Profile", true).unwrap();
        let photo = root.path().join("Profile/photo.jpg");
        let payload = b"original";
        std::fs::write(&photo, payload).unwrap();
        let identity = hash_bytes(payload).unwrap();
        let metadata = std::fs::metadata(photo).unwrap();
        let observed_mtime = metadata.mtime() * 1_000_000_000 + metadata.mtime_nsec();
        let published = PublishedFile {
            filename: "photo.jpg".into(),
            byte_size: 999,
            mtime_ns: 0,
            adopted: true,
            adoption_source: Some("catalog".into()),
        };
        let mut guard =
            ArchiveGuard::new(verified, directory, "Profile", published, identity).unwrap();
        assert_eq!(guard.published().byte_size, payload.len() as u64);
        assert_eq!(guard.published().mtime_ns, observed_mtime);
        guard.verify().unwrap();
    }
    #[test]
    fn zero_progress_is_an_error_and_partial_progress_finishes_all_original_bytes() {
        assert!(write_complete(&mut ZeroProgress, b"original").is_err());
        let mut writer = ShortWrites(Vec::new());
        write_complete(&mut writer, b"original").unwrap();
        assert_eq!(writer.0, b"original");
    }

    #[test]
    fn absent_names_needs_a_stable_parent_and_exact_absence() {
        let root = tempfile::TempDir::new().unwrap();
        let id = Uuid::new_v4();
        let fs = FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().into(),
            archive_uuid: id,
            require_mount: false,
        };
        std::fs::write(root.path().join(ARCHIVE_SENTINEL), id.to_string()).unwrap();
        let dir = root.path().join("폴더");
        let names = [("a.jpg".into(), 1), ("b.jpg".into(), 2)];
        assert!(fs.absent_names("폴더", &names).is_err());
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), b"A").unwrap();
        assert_eq!(fs.absent_names("폴더", &names).unwrap(), [false, true]);
        assert!(fs.confirms_absence("폴더", "b.jpg", 2));
        assert!(!fs.confirms_absence("폴더", "a.jpg", 1));
        assert!(!fs.confirms_absence("폴더", "a.jpg", 2), "other bytes");
        assert!(!fs.confirms_absence("없음", "a.jpg", 1), "no folder");
        std::os::unix::fs::symlink("a.jpg", dir.join("b.jpg")).unwrap();
        assert!(fs.absent_names("폴더", &names).is_err());
        std::fs::remove_file(dir.join("b.jpg")).unwrap();
        std::fs::write(dir.join("B.JPG"), b"xx").unwrap();
        #[cfg(target_os = "linux")]
        assert!(fs.absent_names("폴더", &names).is_err());
        std::fs::remove_file(dir.join("B.JPG")).unwrap();
        assert!(fs.confirms_absence("폴더", "b.jpg", 2));
        std::fs::remove_file(root.path().join(ARCHIVE_SENTINEL)).unwrap();
        assert!(!fs.confirms_absence("폴더", "b.jpg", 2), "no sentinel");
        assert!(fs.absent_names("폴더", &names).is_err());
    }
    #[test]
    fn archive_preserves_spelling_reopens_and_refuses_aliases() {
        let root = tempfile::TempDir::new().unwrap();
        let id = Uuid::new_v4();
        let archive = FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().into(),
            archive_uuid: id,
            require_mount: false,
        };
        std::fs::write(root.path().join(ARCHIVE_SENTINEL), id.to_string()).unwrap();
        let payload = b"original";
        let identity = hash_bytes(payload).unwrap();
        let folder = "사진-Cafe\u{301}";
        let filename = "か\u{3099}そ\u{3099}う-照片-ガ.jpg";
        let publish = |folder: &str, filename: &str| {
            archive.publish(PublicationRequest {
                archive_uuid: id,
                folder,
                filename,
                payload,
                identity: &identity,
                candidates: &[],
            })
        };
        let guard = publish(folder, filename).unwrap();
        let recorded = guard.published().clone();
        assert_eq!(
            archive.photo_bytes(folder, filename, &identity).unwrap(),
            payload
        );
        assert!(
            archive
                .photo_bytes(folder, filename, &hash_bytes(b"tampered").unwrap())
                .is_err()
        );
        assert!(
            archive
                .photo_bytes(folder, "missing.jpg", &identity)
                .is_err()
        );
        assert!(
            archive
                .photo_bytes(folder, "../outside", &identity)
                .is_err()
        );
        assert_eq!(recorded.filename, filename);
        drop(guard);
        archive
            .reopen_publication(id, folder, &identity, &recorded)
            .unwrap()
            .verify()
            .unwrap();
        assert!(publish("사진-CAFÉ", filename).is_err());
        assert!(publish(folder, "がぞう-照片-ガ.JPG").is_err());
        assert!(publish("untouched", "LPT³.jpg").is_err());
        assert!(!root.path().join("untouched").exists());
        assert_eq!(
            std::fs::read_dir(root.path().join(folder)).unwrap().count(),
            1
        );
        assert_eq!(
            std::fs::read(root.path().join(folder).join(filename)).unwrap(),
            payload
        );
    }

    #[test]
    fn exact_candidate_takes_precedence_over_profile_folder_order() {
        let root = tempfile::TempDir::new().unwrap();
        let payload = b"exact candidate";
        std::fs::write(root.path().join("a.jpg"), payload).unwrap();
        std::fs::write(root.path().join("candidate.jpg"), payload).unwrap();
        let directory = directory(root.path()).unwrap();
        let archive = FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().into(),
            archive_uuid: Uuid::new_v4(),
            require_mount: false,
        };
        std::fs::write(
            root.path().join(ARCHIVE_SENTINEL),
            archive.archive_uuid.to_string(),
        )
        .unwrap();
        let verified = archive.verified_root(archive.archive_uuid).unwrap();
        let found = archive
            .matching(
                &verified,
                &directory,
                &hash_bytes(payload).unwrap(),
                &[ArchiveCandidate {
                    filename: "candidate.jpg".into(),
                    source: "catalog".into(),
                }],
            )
            .unwrap()
            .unwrap();
        assert_eq!(found.filename, "candidate.jpg");
        assert_eq!(found.adoption_source.as_deref(), Some("catalog"));
    }

    #[test]
    fn staging_readiness_is_non_mutating_and_rejects_non_directories() {
        let root = tempfile::TempDir::new().unwrap();
        verify_staging_root(root.path()).unwrap();
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

        let file = root.path().join("not-a-directory");
        std::fs::write(&file, b"unchanged").unwrap();
        assert!(verify_staging_root(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"unchanged");
    }

    #[test]
    fn staging_reconciliation_lists_only_valid_ready_objects() {
        let root = tempfile::TempDir::new().unwrap();
        let id = Uuid::new_v4();
        let shard = &id.simple().to_string()[..2];
        let directory = root.path().join(shard);
        std::fs::create_dir(&directory).unwrap();
        let key = format!("{shard}/{id}.ready");
        std::fs::write(root.path().join(&key), b"ready").unwrap();
        std::fs::write(directory.join(".partial.part"), b"partial").unwrap();
        std::fs::write(directory.join("not-an-upload.ready"), b"unrelated").unwrap();
        std::fs::write(root.path().join("unrelated"), b"unrelated").unwrap();

        assert_eq!(staged_ready_keys(root.path()).unwrap(), vec![key]);
    }
}
