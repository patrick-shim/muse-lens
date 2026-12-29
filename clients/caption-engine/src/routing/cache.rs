use super::{RouteStore, Target, now};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub(super) const EXPIRY: u64 = 24 * 60 * 60;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    key: String,
    pub benchmark: Option<u64>,
    pub benchmark_confirm: Option<u64>,
    pub sequence: u64,
    pub evaluated: u64,
    pub threshold: Option<u32>,
    pub retry_after: u64,
    pub failure: Option<String>,
    pub load_ms: Option<u64>,
    pub measured: u64,
    pub samples: Vec<u64>,
    pub slow_count: u8,
    pub hold_until: u64,
}
impl Entry {
    pub fn recovery_due(&self, timestamp: u64) -> bool {
        self.hold_until != 0 && self.hold_until <= timestamp
    }

    pub fn speed(&self, timestamp: u64) -> Option<u64> {
        if timestamp < self.measured || timestamp.saturating_sub(self.measured) >= EXPIRY {
            return None;
        }
        if self.samples.len() >= 3 {
            let mut samples = self.samples.clone();
            samples.sort_unstable();
            Some(samples[samples.len() / 2])
        } else {
            self.benchmark
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cache {
    entries: Vec<Entry>,
}
fn key(target: &Target) -> String {
    let mut hash = Sha256::new();
    hash.update(b"routing-v2-client-wall-fruit-think-false\0");
    for part in [&target.origin, &target.model, &target.digest] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    hex::encode(hash.finalize())
}
impl Cache {
    pub fn get(&self, target: &Target) -> Option<&Entry> {
        let key = key(target);
        self.entries.iter().find(|e| e.key == key)
    }
    pub fn upsert(&mut self, target: &Target) -> &mut Entry {
        let key = key(target);
        let index = self
            .entries
            .iter()
            .position(|e| e.key == key)
            .unwrap_or_else(|| {
                if self.entries.len() >= 3 {
                    self.entries.remove(0);
                }
                self.entries.push(Entry {
                    key,
                    ..Entry::default()
                });
                self.entries.len() - 1
            });
        &mut self.entries[index]
    }
    pub fn save<S: RouteStore>(&self, store: &S) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            store.save(&bytes);
        }
    }
}
pub(super) fn load<S: RouteStore>(store: &S) -> Cache {
    store
        .load()
        .and_then(|bytes| serde_json::from_slice::<Cache>(&bytes).ok())
        .filter(|cache| {
            cache.entries.len() <= 3
                && cache.entries.iter().all(|e| {
                    e.key.len() == 64
                        && e.samples.len() <= 5
                        && e.samples.iter().all(|ms| (1..=300_000).contains(ms))
                        && e.benchmark.is_none_or(|ms| (1..=300_000).contains(&ms))
                        && e.benchmark_confirm
                            .is_none_or(|ms| (1..=300_000).contains(&ms))
                        && e.failure.as_ref().is_none_or(|reason| {
                            matches!(
                                reason.as_str(),
                                "offline"
                                    | "timed_out"
                                    | "changed_model"
                                    | "missing_model"
                                    | "cloud_model"
                                    | "no_vision"
                                    | "no_gpu"
                                    | "service_error"
                                    | "invalid_response"
                                    | "invalid_target"
                            )
                        })
                        && e.slow_count <= 2
                        && e.hold_until <= now().saturating_add(300)
                        && e.retry_after <= now().saturating_add(30)
                })
        })
        .unwrap_or_default()
}
