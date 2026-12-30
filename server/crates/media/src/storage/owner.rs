//! The file at the root of the archive that names the server which stores photos there. Two that
//! did at once, as when an old computer is switched on again, would each miss what the other did.
use super::*;

pub const ARCHIVE_OWNER: &str = ".muselens-server";
const PARTIAL: &str = ".muselens-server.partial";

impl FilesystemArchive {
    pub(super) fn named_owner(&self) -> Result<Option<Uuid>> {
        let mut root = self.verified_root(self.archive_uuid)?;
        let mut file = match posix::openat(
            &root.directory,
            ARCHIVE_OWNER,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(file) => File::from(file),
            Err(rustix::io::Errno::NOENT) => {
                // Not there, and not only out of sight.
                root.verify()?;
                return Ok(None);
            }
            Err(_) => return Err(io_failure()),
        };
        let bytes = sentinel_bytes(&mut file)?;
        root.verify()?;
        // A damaged file names a server that nobody is, so the owner decides.
        let named = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| Uuid::parse_str(text.trim()).ok());
        Ok(Some(named.unwrap_or(Uuid::nil())))
    }
    pub(super) fn name_owner(&self, server: Uuid) -> Result<()> {
        let mut root = self.verified_root(self.archive_uuid)?;
        let mut file = File::from(
            posix::openat(
                &root.directory,
                PARTIAL,
                OFlags::WRONLY
                    | OFlags::CREATE
                    | OFlags::TRUNC
                    | OFlags::NOFOLLOW
                    | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o644),
            )
            .map_err(|_| io_failure())?,
        );
        write_complete(&mut file, server.to_string().as_bytes())?;
        file.sync_all().map_err(|_| io_failure())?;
        root.verify()?;
        posix::renameat(&root.directory, PARTIAL, &root.directory, ARCHIVE_OWNER)
            .map_err(|_| io_failure())?;
        root.directory.sync_all().map_err(|_| io_failure())
    }
}
