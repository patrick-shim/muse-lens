//! The order in which computers are asked, decided from what was just observed.
use super::{Observation, Target, cache};

pub(super) fn select(
    observations: &mut [Observation],
    state: &mut cache::Cache,
    targets: &[Target],
    threshold: Option<u32>,
    timestamp: u64,
) -> Vec<usize> {
    let ready_remotes: Vec<_> = observations
        .iter()
        .filter(|o| !o.local && o.reason == "ready")
        .collect();
    let all_normal = ready_remotes.iter().all(|o| {
        targets
            .iter()
            .find(|t| t.id == o.id)
            .and_then(|t| state.get(t))
            .is_some_and(|e| e.samples.len() >= 3 && e.speed(timestamp).is_some())
    });
    let mut remotes: Vec<_> = ready_remotes
        .iter()
        .map(|o| {
            let entry = targets
                .iter()
                .find(|t| t.id == o.id)
                .and_then(|t| state.get(t));
            (
                o.id,
                entry.and_then(|e| {
                    if all_normal {
                        e.speed(timestamp)
                    } else {
                        e.benchmark
                    }
                }),
            )
        })
        .collect();
    remotes.sort_by_key(|(id, ms)| (ms.unwrap_or(u64::MAX), *id));
    let explicit = threshold.filter(|s| (1..=300).contains(s));
    let over_limit = |ms: Option<u64>| {
        explicit.is_some_and(|seconds| ms.is_some_and(|ms| ms > u64::from(seconds) * 1000))
    };
    let mut order = Vec::new();
    for (id, _) in &remotes {
        if let Some(o) = observations.iter_mut().find(|o| o.id == *id) {
            let over = over_limit(o.ms);
            // Like the running computer, it is passed over for a while and then
            // measured again. Without a hold its old speed would count all day.
            if let Some(target) = targets.iter().find(|t| t.id == o.id) {
                let entry = state.upsert(target);
                entry.threshold = explicit;
                entry.hold_until = match (over, entry.hold_until) {
                    (false, _) => 0,
                    (true, 0) => timestamp + 300,
                    (true, until) => until,
                };
            }
            if over {
                o.reason = "slow".into();
            } else {
                order.push(o.id);
            }
        }
    }
    if let Some(local) = observations
        .iter_mut()
        .find(|o| o.local && o.reason == "ready")
        && let Some(target) = targets.iter().find(|t| t.id == local.id)
    {
        let local_entry = state.get(target).cloned().unwrap_or_default();
        // Use normal medians only when both routes have enough observations;
        // otherwise compare the identical bundled fixture on both machines.
        let comparison = remotes
            .iter()
            .filter_map(|(id, _)| targets.iter().find(|t| t.id == *id))
            .filter_map(|t| state.get(t))
            .filter_map(|remote| {
                if all_normal && local_entry.samples.len() >= 3 {
                    Some((
                        local_entry.speed(timestamp)?,
                        remote.speed(timestamp)?,
                        None,
                    ))
                } else {
                    Some((
                        local_entry.benchmark?,
                        remote.benchmark?,
                        local_entry.benchmark_confirm,
                    ))
                }
            })
            .min_by_key(|(_, remote, _)| *remote);
        let (slow, twice) = if explicit.is_some() {
            (over_limit(local.ms), false)
        } else if let Some((ms, remote, confirm)) = comparison {
            (
                ms.saturating_mul(100) > remote.saturating_mul(120),
                confirm.is_some_and(|ms| ms.saturating_mul(100) > remote.saturating_mul(120)),
            )
        } else {
            (false, false)
        };
        let entry = state.upsert(target);
        let changed_threshold = entry.threshold != explicit;
        if changed_threshold {
            entry.threshold = explicit;
            entry.hold_until = 0;
            entry.slow_count = 0;
        }
        // Re-reading the same cached benchmark is never a new observation.
        if entry.sequence != entry.evaluated || changed_threshold {
            entry.evaluated = entry.sequence;
            if slow {
                entry.slow_count = if twice {
                    2
                } else {
                    entry.slow_count.saturating_add(1).min(2)
                };
                if entry.hold_until == 0 && (explicit.is_some() || entry.slow_count >= 2) {
                    entry.hold_until = timestamp + 300;
                }
            } else {
                entry.slow_count = 0;
            }
        }
        // The running computer is never dropped. When it is too slow it waits
        // behind the others, and it is used when nothing else is left.
        if entry.hold_until <= timestamp {
            order.insert(0, local.id);
        } else {
            local.reason = if order.is_empty() {
                "slow_only".into()
            } else {
                "slow_local".into()
            };
            order.push(local.id);
        }
    }
    order
}

#[cfg(test)]
mod tests;
