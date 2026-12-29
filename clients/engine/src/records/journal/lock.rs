//! Only one engine at a time changes the file of a run.
use super::*;

pub struct StateLock {
    _lock: NativeLock,
    pub(super) directory: Directory,
}
impl StateLock {
    pub fn acquire(path: &Path, create: bool, wait: Duration) -> Result<Self> {
        let directory = Directory::open(
            path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?,
            false,
        )?;
        directory.private()?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::new(Kind::Bootstrap))?;
        let file = directory.open_file(name, create, true)?;
        let lock = NativeLock::acquire(file, wait)?;
        directory.verify_file(name, lock.file(), true)?;
        Ok(Self {
            _lock: lock,
            directory,
        })
    }
}
impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = self.directory.verify();
    }
}
