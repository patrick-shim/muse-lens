//! The digest of a file that must not change while it is read.
use super::*;

pub(super) fn checksum(path: &Path) -> Result<String> {
    checksum_file(path, open_private(path, MAX_BACKUP_BYTES)?)
}
pub(super) fn checksum_file(path: &Path, mut file: std::fs::File) -> Result<String> {
    let before = file
        .metadata()
        .map_err(|_| Error::unavailable("The backup could not be inspected."))?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| Error::unavailable("The backup could not be hashed."))?;
        if count == 0 {
            break;
        }
        size += count as u64;
        if size > MAX_BACKUP_BYTES {
            return Err(Error::invalid("The backup exceeds its size bound."));
        }
        digest.update(&buffer[..count]);
    }
    let after = file
        .metadata()
        .map_err(|_| Error::unavailable("The backup could not be reinspected."))?;
    let binding = open_private(path, MAX_BACKUP_BYTES)?
        .metadata()
        .map_err(|_| Error::unavailable("The backup binding could not be reinspected."))?;
    if size != before.len()
        || before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || before.dev() != binding.dev()
        || before.ino() != binding.ino()
    {
        return Err(Error::conflict("The backup changed during hashing."));
    }
    file.sync_all()
        .map_err(|_| Error::unavailable("The backup could not be synchronized."))?;
    Ok(hex::encode(digest.finalize()))
}
