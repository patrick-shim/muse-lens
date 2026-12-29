//! Which mount a file is on. Nothing is followed onto another one.
use super::*;

pub(super) fn archive_entry_failure(error: rustix::io::Errno) -> Error {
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
    pub(super) fn at(directory: &File, name: &str, flags: AtFlags) -> Result<Self> {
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

    pub(super) fn held(file: &File) -> Result<Self> {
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

    pub(super) fn check_name(self, parent: &File, name: &str) -> Result<()> {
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
    pub(super) fn live_file(self, parent: &File, name: &str) -> Result<FileState> {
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
    pub(super) fn live_file(self, parent: &File, name: &str) -> Result<FileState> {
        let status = posix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(archive_entry_failure)?;
        let state = FileState::from_stat(status)?;
        self.require(Self(state.device))?;
        Ok(state)
    }
}
