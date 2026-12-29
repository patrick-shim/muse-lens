//! Folders and files opened by descriptor, so that a replaced path is noticed.
use super::*;

pub(super) fn write_complete(writer: &mut impl Write, payload: &[u8]) -> Result<()> {
    writer.write_all(payload).map_err(|_| io_failure())
}
pub(super) fn directory(path: &Path) -> Result<File> {
    let fd = posix::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| io_failure())?;
    Ok(File::from(fd))
}
pub(super) fn child_directory(parent: &File, name: &str, create: bool, mode: Mode) -> Result<File> {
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
pub(super) fn child_file(parent: &File, name: &str) -> Result<File> {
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
    pub(super) device: u64,
    pub(super) inode: u64,
    pub(super) mode: u32,
    pub(crate) size: u64,
    pub(crate) mtime_ns: i64,
    pub(crate) ctime_ns: i64,
}
impl FileState {
    pub(super) fn metadata(meta: &fs::Metadata) -> Result<Self> {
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
    pub(super) fn live(parent: &File, name: &str) -> Result<Self> {
        let status = posix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| integrity_failure())?;
        Self::from_stat(status)
    }
    // rustix exposes platform-native stat field widths (macOS and Linux differ).
    #[allow(clippy::useless_conversion)]
    pub(super) fn from_stat(status: posix::Stat) -> Result<Self> {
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
    pub(super) fn directory_identity(self) -> (u64, u64, u32) {
        (self.device, self.inode, self.mode)
    }
}
pub(super) fn checked_read(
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
pub(super) fn parts(folder: &str) -> impl Iterator<Item = &str> {
    folder.split('/').filter(|_| !folder.is_empty())
}
