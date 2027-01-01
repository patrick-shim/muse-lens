//! What the next run may keep of a reading of the list that an earlier one did not finish.
use super::reactivate_older_deferrals;
use crate::database_error;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    contracts::{
        discovery::DiscoveryScanMode,
        jobs::{ResumeDiscovery, ResumeDiscoveryMode, ResumeDiscoveryPass},
    },
    setup::configuration::ValidatedConfiguration,
};
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

const PACING_DELAY_FIELDS: [&str; 4] = [
    "navigation_delay_seconds",
    "scroll_delay_seconds",
    "post_delay_seconds",
    "carousel_delay_seconds",
];

pub(crate) struct DiscoveryReclaim<'a> {
    pub(crate) job_id: Uuid,
    pub(crate) run_id: Uuid,
    pub(crate) agent_id: Uuid,
    pub(crate) fence: i64,
    pub(crate) browser: &'a str,
    pub(crate) job_type: &'a str,
    pub(crate) cutoff: DateTime<Utc>,
    pub(crate) configuration: &'a ValidatedConfiguration,
    pub(crate) storage: &'a Value,
}

#[derive(sqlx::FromRow)]
struct ReclaimPass {
    pass_number: i32,
    reload_id: Option<Uuid>,
    last_batch_sequence: i32,
    reached_end: bool,
    discovery_closed: bool,
    coverage_incomplete: bool,
    canonical_shortcode_count: Option<i32>,
    canonical_shortcode_sha256: Option<String>,
}

pub(crate) async fn reclaim_checkpoint(
    transaction: &mut Transaction<'_, Postgres>,
    reclaim: DiscoveryReclaim<'_>,
) -> Result<Option<ResumeDiscovery>> {
    let candidate = sqlx::query(include_str!(
        "../../../sql/compact/discovery/reclaim_checkpoint.sql"
    ))
    .bind(reclaim.job_id)
    .bind(reclaim.agent_id)
    .bind(reclaim.fence)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(database_error)?;
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    let previous_config: Value = candidate.get("resolved_config");
    if candidate.get::<String, _>("browser_name") != reclaim.browser
        || &candidate.get::<Value, _>("storage_snapshot") != reclaim.storage
        || canonical::sha256(&previous_config)?
            != candidate.get::<String, _>("resolved_config_sha256")
        || !same_discovery_policy(&previous_config, reclaim.configuration.as_value())
    {
        return Ok(None);
    }
    let scan: i64 = candidate.get("scan_id");
    let mode: DiscoveryScanMode = candidate
        .get::<String, _>("mode")
        .parse()
        .map_err(|_| Error::broken("The retained discovery mode is invalid."))?;
    let full = mode == DiscoveryScanMode::FullRescan;
    if full != (reclaim.job_type == "scan") {
        return Ok(None);
    }
    let reached_end: bool = candidate.get("reached_end");
    let closed: bool = candidate.get("discovery_closed");
    let unfinished = !reached_end && !closed;
    if !reached_end && (full || (closed && mode != DiscoveryScanMode::Head)) {
        return Ok(None);
    }
    let passes = sqlx::query_as::<_, ReclaimPass>(include_str!(
        "../../../sql/compact/discovery/reclaim_passes.sql"
    ))
    .bind(reclaim.job_id)
    .bind(scan)
    .fetch_all(&mut **transaction)
    .await
    .map_err(database_error)?;
    let required_passes = if full { 2 } else { 1 };
    if passes.is_empty()
        || passes.len() > required_passes
        || passes.iter().enumerate().any(|(index, pass)| {
            pass.pass_number != index as i32 + 1
                || pass.last_batch_sequence < 1
                || pass.reload_id.is_some() != full
                || pass.reload_id.is_some_and(|id| id.is_nil())
        })
        || (full
            && passes.len() == 2
            && (passes[0].reload_id == passes[1].reload_id
                || (!passes[0].discovery_closed && passes[1].discovery_closed)))
        || reached_end != passes.iter().any(|pass| pass.reached_end)
    {
        return Ok(None);
    }
    let complete_passes = passes.len() == required_passes
        && (!reached_end || passes.iter().all(|pass| pass.reached_end))
        && !candidate.get::<bool, _>("coverage_incomplete")
        && !passes.iter().any(|pass| pass.coverage_incomplete);
    let scan_limit = reclaim.configuration.as_value()["run"]["scan_post_limit"]
        .as_i64()
        .ok_or_else(|| Error::broken("Pinned scan policy is invalid."))?;
    let blocked = sqlx::query_scalar::<_, bool>(include_str!(
        "../../../sql/compact/discovery/reclaim_coverage.sql"
    ))
    .bind(reclaim.job_id)
    .bind(scan)
    .bind(scan_limit)
    .fetch_one(&mut **transaction)
    .await
    .map_err(database_error)?;
    let state = if unfinished {
        ResumeDiscoveryMode::Refresh
    } else if closed {
        if !complete_passes
            || blocked
            || !passes.iter().all(|pass| {
                pass.discovery_closed
                    && pass.canonical_shortcode_count.is_some()
                    && pass.canonical_shortcode_sha256.is_some()
            })
            || (full
                && (passes[0].canonical_shortcode_count != passes[1].canonical_shortcode_count
                    || passes[0].canonical_shortcode_sha256
                        != passes[1].canonical_shortcode_sha256))
        {
            return Ok(None);
        }
        ResumeDiscoveryMode::Closed
    } else if complete_passes
        && !blocked
        && !passes.last().is_some_and(|pass| pass.discovery_closed)
    {
        let incompatible_passes = full
            && sqlx::query_scalar::<_, bool>(include_str!(
                "../../../sql/compact/discovery/reclaim_eligible_difference.sql"
            ))
            .bind(reclaim.job_id)
            .bind(scan)
            .bind(reclaim.cutoff)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
        if incompatible_passes
            || passes
                .iter()
                .any(|pass| !pass.discovery_closed && pass.last_batch_sequence == i32::MAX)
        {
            ResumeDiscoveryMode::Refresh
        } else {
            ResumeDiscoveryMode::Finalize
        }
    } else {
        ResumeDiscoveryMode::Refresh
    };
    let pending = if state == ResumeDiscoveryMode::Finalize {
        passes
            .into_iter()
            .filter(|pass| !pass.discovery_closed)
            .map(|pass| ResumeDiscoveryPass {
                pass_number: i64::from(pass.pass_number),
                next_batch_sequence: i64::from(pass.last_batch_sequence) + 1,
                reload_id: pass.reload_id,
            })
            .collect()
    } else {
        Vec::new()
    };
    let updated = sqlx::query(include_str!(
        "../../../sql/compact/discovery/discovery_1.sql"
    ))
    .bind(reclaim.run_id)
    .bind(reclaim.job_id)
    .bind(candidate.get::<Uuid, _>("run_id"))
    .bind(scan)
    .execute(&mut **transaction)
    .await
    .map_err(database_error)?
    .rows_affected();
    if updated != 1 {
        return Err(Error::refused(
            Refusal::ChangedMeanwhile,
            "The retained discovery checkpoint changed.",
        ));
    }
    crate::collection::reopened_posts::rest(transaction, reclaim.job_id, reclaim.run_id).await?;
    reactivate_older_deferrals(transaction, reclaim.job_id, reclaim.run_id).await?;
    let known = sqlx::query(include_str!(
        "../../../sql/compact/discovery/known_meanwhile.sql"
    ))
    .bind(reclaim.job_id)
    .bind(reclaim.cutoff)
    .execute(&mut **transaction)
    .await
    .map_err(database_error)?
    .rows_affected();
    if known > 0 {
        tracing::info!(event="posts_known_meanwhile",trace_id=%reclaim.job_id,posts=known,stage="discovery","Finished posts of the list are not opened again");
    }
    Ok(Some(ResumeDiscovery {
        mode,
        reached_end,
        state,
        passes: pending,
    }))
}

fn same_discovery_policy(previous: &Value, current: &Value) -> bool {
    // The supported idle pacing and processing upgrades can change these
    // fields without changing what constitutes complete discovery.
    let normalize = |value: &Value| {
        let mut value = value.clone();
        if let Some(document) = value.as_object_mut() {
            for field in ["config_version", "human_filter", "person_filter"] {
                document.remove(field);
            }
            // How many posts a job opens says nothing about its list.
            if let Some(run) = document.get_mut("run").and_then(Value::as_object_mut) {
                run.remove("post_limit");
            }
            if let Some(browsing) = document.get_mut("browsing").and_then(Value::as_object_mut) {
                for field in PACING_DELAY_FIELDS {
                    browsing.remove(field);
                }
            }
        }
        value
    };
    normalize(previous) == normalize(current)
}
