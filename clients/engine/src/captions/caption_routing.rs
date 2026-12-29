//! The apps keep routing measurements in their private state directory.
//! The rules themselves live in `caption-engine`.
use crate::platform::{Directory, PrivateDirectory};
use muselens_caption_engine::routing::{self, RouteStore};
pub use muselens_caption_engine::routing::{Observation, Plan, Target, is_own};
use std::path::Path;

const NAME: &str = "caption-routing.json";

struct Private<'a>(&'a Path);
impl RouteStore for Private<'_> {
    type Guard = std::fs::File;
    fn lock(&self) -> Option<std::fs::File> {
        let directory = Directory::open(self.0, false).ok()?;
        directory.private().ok()?;
        let file = directory
            .open_file(std::ffi::OsStr::new("caption-routing.lock"), true, true)
            .ok()?;
        file.try_lock().ok()?;
        directory.verify().ok()?;
        Some(file)
    }
    fn load(&self) -> Option<Vec<u8>> {
        crate::app::bootstrap::private_directory(self.0, false).ok()?;
        crate::app::bootstrap::read_regular(&self.0.join(NAME), 8192, true).ok()
    }
    fn save(&self, bytes: &[u8]) {
        if crate::app::bootstrap::private_directory(self.0, false).is_ok() {
            let _ = crate::app::bootstrap::atomic_private(&self.0.join(NAME), bytes, true);
        }
    }
}
pub async fn discover(dir: &Path, targets: &[Target], threshold: Option<u32>) -> Plan {
    routing::discover(&Private(dir), targets, threshold).await
}
/// Only validated, successful normal inference elapsed time belongs here.
pub fn record(dir: &Path, target: &Target, ms: u64) {
    routing::record(&Private(dir), target, ms)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn lock_serializes_owners_and_rejects_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let temporary = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let dir = std::fs::canonicalize(temporary.path()).unwrap();
        let store = Private(&dir);
        let first = store.lock().unwrap();
        assert!(store.lock().is_none());
        drop(first);
        assert!(store.lock().is_some());
        std::fs::remove_file(dir.join("caption-routing.lock")).unwrap();
        std::os::unix::fs::symlink("absent", dir.join("caption-routing.lock")).unwrap();
        assert!(store.lock().is_none());
        assert!(!dir.join("absent").exists());
    }
}
