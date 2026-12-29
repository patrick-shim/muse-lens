//! A file that one program at a time holds.
use super::*;

pub struct NativeLock(File);
impl FileLock for NativeLock {
    fn file(&self) -> &File {
        &self.0
    }
    fn acquire(file: File, wait: Duration) -> Result<Self> {
        let end = Instant::now() + wait;
        loop {
            let mut offset = OVERLAPPED::default();
            // SAFETY: offset is a local zero-initialized range, file is synchronous, and the call cannot wait.
            if unsafe {
                LockFileEx(
                    file.as_raw_handle(),
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut offset,
                )
            } != 0
            {
                return Ok(Self(file));
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(ERROR_LOCK_VIOLATION as i32)
                || Instant::now() >= end
            {
                return Err(Error::new(Kind::Busy));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
impl Drop for NativeLock {
    fn drop(&mut self) {
        let mut offset = OVERLAPPED::default();
        // SAFETY: this is the same live handle and range used by acquire.
        unsafe { UnlockFileEx(self.0.as_raw_handle(), 0, 1, 0, &mut offset) };
    }
}
