//! Approved Ollama discovery and machine-local routing. This cache grants no consent.
mod cache;
mod probe;
mod select;
mod store;

use select::select;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
pub use store::{MemoryStore, RouteStore};

#[derive(Clone, Serialize, Deserialize)]
pub struct Target {
    pub id: usize,
    pub origin: String,
    pub model: String,
    pub digest: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub order: Vec<usize>,
    pub observations: Vec<Observation>,
}
impl Plan {
    /// Another check was running, so nothing is known about the computers.
    pub fn is_busy(&self) -> bool {
        !self.observations.is_empty()
            && self
                .observations
                .iter()
                .all(|o| o.reason == "discovery_busy")
    }
    /// Hosted services come after all own computers. An own computer that answered
    /// but was passed over, or a check that did not run, is not a failure of all of them.
    pub fn allows_hosted(&self) -> bool {
        !self
            .observations
            .iter()
            .any(|o| matches!(o.reason.as_str(), "slow" | "discovery_busy"))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub id: usize,
    pub local: bool,
    pub reason: String,
    pub ms: Option<u64>,
}
/// Whether this address is of the computer that asks. Nothing is sent to find out.
pub fn is_own(target: &Target) -> bool {
    probe::validate(target).is_some_and(|(_, own)| own)
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
/// Inputs are saved, consent-approved Ollama slots; slot identity never encodes locality.
pub async fn discover<S: RouteStore>(
    store: &S,
    targets: &[Target],
    threshold: Option<u32>,
) -> Plan {
    discover_as(store, targets, threshold, None).await
}
/// Like [`discover`], but `running` names the slot of the computer that runs the job,
/// where the address alone cannot tell, such as a server in a container.
pub async fn discover_as<S: RouteStore>(
    store: &S,
    targets: &[Target],
    threshold: Option<u32>,
    running: Option<usize>,
) -> Plan {
    let is_local = |target: &Target| {
        probe::validate(target).is_some_and(|(_, own)| running.map_or(own, |id| id == target.id))
    };
    let mut guard = store.lock();
    for _ in 0..10 {
        if guard.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        guard = store.lock();
    }
    let Some(_guard) = guard else {
        return Plan {
            order: Vec::new(),
            observations: targets
                .iter()
                .take(3)
                .map(|t| Observation {
                    id: t.id,
                    local: is_local(t),
                    reason: "discovery_busy".into(),
                    ms: None,
                })
                .collect(),
        };
    };
    let mut state = cache::load(store);
    let timestamp = now();
    let mut seen = std::collections::HashSet::new();
    let mut endpoints = std::collections::HashSet::new();
    let mut listing = Vec::new();
    let mut observations = Vec::new();
    for target in targets.iter().take(3) {
        let validated = probe::validate(target);
        let local = is_local(target);
        let reason = if validated.is_none() || !seen.insert(target.id) {
            Some("invalid_target")
        } else if validated.as_ref().is_some_and(|(url, _)| {
            !endpoints.insert((
                url.host_str().unwrap_or_default().to_owned(),
                url.port_or_known_default(),
            ))
        }) {
            Some("duplicate_host")
        } else {
            None
        };
        if let Some(reason) = reason {
            observations.push(Observation {
                id: target.id,
                local,
                reason: reason.into(),
                ms: None,
            });
            continue;
        }
        let mut previous = state.get(target).cloned();
        if let Some(entry) = previous.as_mut()
            && entry.threshold != threshold.filter(|s| (1..=300).contains(s))
        {
            entry.hold_until = 0;
        }
        if let Some(entry) = &previous
            && entry.retry_after > timestamp
        {
            observations.push(Observation {
                id: target.id,
                local,
                reason: entry.failure.as_deref().unwrap_or("offline").into(),
                ms: None,
            });
            continue;
        }
        // Made here, so its time is not taken from the time the computer has to answer.
        if let Some((origin, _)) = &validated {
            let _ = probe::client(origin);
        }
        listing.push(async move {
            let found = tokio::time::timeout(Duration::from_secs(4), probe::list(target))
                .await
                .unwrap_or(Err("timed_out"));
            (target, local, previous, found)
        });
    }
    let mut listed = futures_util::future::join_all(listing).await;
    // One computer may answer under several addresses. It is counted and measured
    // once: as the running computer when one of them is, else under the lowest slot.
    listed.sort_by_key(|(target, local, ..)| (!*local, target.id));
    let mut own_seen = false;
    let mut computers = std::collections::HashMap::new();
    let mut pending = Vec::new();
    let mut failed = Vec::new();
    for (target, local, previous, found) in listed {
        let found = match found {
            Ok(found) => found,
            Err(reason) => {
                failed.push((target, local, Err(reason)));
                continue;
            }
        };
        let known = found
            .fingerprint
            .as_ref()
            .and_then(|f| computers.get(f).copied());
        if (local && own_seen) || known.is_some() {
            observations.push(Observation {
                id: target.id,
                local,
                reason: if local || known == Some(true) {
                    "self_alias"
                } else {
                    "duplicate_host"
                }
                .into(),
                ms: None,
            });
            continue;
        }
        own_seen |= local;
        if let Some(fingerprint) = found.fingerprint.clone() {
            computers.insert(fingerprint, local);
        }
        pending.push(async move {
            let result = tokio::time::timeout(
                Duration::from_secs(63),
                probe::inspect(target, &found, previous.as_ref(), timestamp),
            )
            .await;
            (target, local, result.unwrap_or(Err("timed_out")))
        });
    }
    failed.extend(futures_util::future::join_all(pending).await);
    for (target, local, result) in failed {
        let entry = state.upsert(target);
        let (reason, ms) = match result {
            Ok(measurement) => {
                if let Some(measurement) = measurement {
                    entry.benchmark = Some(measurement.ms);
                    entry.benchmark_confirm = Some(measurement.confirm);
                    entry.load_ms = Some(measurement.load);
                    entry.measured = timestamp;
                    entry.sequence = entry.sequence.saturating_add(1);
                    entry.samples.clear();
                    if entry.recovery_due(timestamp) {
                        entry.hold_until = 0;
                        entry.slow_count = 0;
                    }
                }
                entry.failure = None;
                entry.retry_after = 0;
                ("ready", entry.speed(timestamp))
            }
            Err(reason) => {
                entry.failure = Some(reason.into());
                entry.retry_after = timestamp + 30;
                (reason, None)
            }
        };
        observations.push(Observation {
            id: target.id,
            local,
            reason: reason.into(),
            ms,
        });
    }
    observations.sort_by_key(|o| o.id);
    let order = select(&mut observations, &mut state, targets, threshold, timestamp);
    state.save(store);
    Plan {
        order,
        observations,
    }
}
/// Only validated, successful normal inference elapsed time belongs here.
pub fn record<S: RouteStore>(store: &S, target: &Target, ms: u64) {
    if probe::validate(target).is_none() || !(1..=300_000).contains(&ms) {
        return;
    }
    let Some(_guard) = store.lock() else {
        return;
    };
    let mut state = cache::load(store);
    let entry = state.upsert(target);
    if now().saturating_sub(entry.measured) >= cache::EXPIRY {
        return;
    }
    entry.samples.push(ms);
    entry.sequence = entry.sequence.saturating_add(1);
    if entry.samples.len() > 5 {
        entry.samples.remove(0);
    }
    state.save(store);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(id: usize, origin: &str) -> Target {
        Target {
            id,
            origin: origin.into(),
            model: "vision:latest".into(),
            digest: "a".repeat(64),
        }
    }
    #[test]
    fn literal_private_origins_only_and_locality_independent_of_slot() {
        assert!(
            probe::validate(&target(2, "http://127.0.0.1:11434"))
                .unwrap()
                .1
        );
        for origin in [
            "https://example.com",
            "http://8.8.8.8",
            "http://10.0.0.1/a",
            "http://u:p@10.0.0.1",
            "http://10.0.0.1?secret=x",
            "http://[::ffff:8.8.8.8]",
        ] {
            assert!(probe::validate(&target(0, origin)).is_none());
        }
        assert!(probe::validate(&target(3, "http://127.0.0.1")).is_none());
    }
    #[test]
    fn median_expiry_and_model_binding() {
        let target = target(1, "http://10.1.2.3:11434");
        let mut state = cache::Cache::default();
        let e = state.upsert(&target);
        e.measured = 10;
        e.benchmark = Some(100);
        e.samples = vec![900, 120, 110, 100, 130];
        assert_eq!(e.speed(20), Some(120));
        assert_eq!(e.speed(10 + cache::EXPIRY), None);
        let mut changed = target.clone();
        changed.digest = "b".repeat(64);
        assert!(state.get(&changed).is_none());
    }
}
