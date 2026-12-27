//! Where one computer keeps what it measured. The engine never touches files.
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

pub trait RouteStore: Sync {
    /// Held while the measurements are read, changed and written back.
    type Guard: Send;
    /// `None` when another check holds it.
    fn lock(&self) -> Option<Self::Guard>;
    fn load(&self) -> Option<Vec<u8>>;
    /// Losing a write only means measuring again.
    fn save(&self, bytes: &[u8]);
}

/// For a long-running process such as the server, and for tests.
#[derive(Default)]
pub struct MemoryStore {
    owner: Arc<Mutex<()>>,
    bytes: std::sync::Mutex<Option<Vec<u8>>>,
}
impl RouteStore for MemoryStore {
    type Guard = OwnedMutexGuard<()>;
    fn lock(&self) -> Option<Self::Guard> {
        self.owner.clone().try_lock_owned().ok()
    }
    fn load(&self) -> Option<Vec<u8>> {
        self.bytes.lock().ok()?.clone()
    }
    fn save(&self, bytes: &[u8]) {
        if let Ok(mut saved) = self.bytes.lock() {
            *saved = Some(bytes.to_vec());
        }
    }
}
