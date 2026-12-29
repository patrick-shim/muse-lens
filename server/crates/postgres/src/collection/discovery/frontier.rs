//! Whether a reading for new posts, by an app that does not know the covered posts, reached
//! the ones of the last complete reading.
use crate::database_error;
use muselens_core::{Error, Result, setup::configuration::ValidatedConfiguration};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

pub(super) async fn trusted_head_boundary(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    scan_id: i64,
    pass: i32,
    profile_id: i64,
    config: &ValidatedConfiguration,
) -> Result<bool> {
    let rows = sqlx::query(include_str!(
        "../../../sql/compact/discovery/discovery_32.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .bind(pass)
    .fetch_all(&mut **transaction)
    .await
    .map_err(database_error)?;
    let policy = &config.as_value()["incremental_sync"];
    let minimum = policy["minimum_links"]
        .as_u64()
        .ok_or_else(|| Error::broken("Pinned frontier policy is invalid."))?
        as usize;
    if rows.len() < minimum
        || rows.iter().any(|row| {
            row.get::<String, _>("pin_state") == "unknown"
                || row.get::<String, _>("membership_state") != "verified"
        })
    {
        return Ok(false);
    }
    let baseline: Vec<String> = sqlx::query_scalar(include_str!(
        "../../../sql/compact/discovery/frontier_anchors.sql"
    ))
    .bind(profile_id)
    .bind(
        policy["anchor_window"]
            .as_i64()
            .ok_or_else(|| Error::broken("Pinned frontier policy is invalid."))?,
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(database_error)?;
    if baseline.is_empty() {
        return Ok(false);
    }
    let current: Vec<String> = rows
        .iter()
        .filter(|row| row.get::<String, _>("pin_state") == "unpinned")
        .map(|row| row.get("shortcode"))
        .collect();
    let mut anchors = 0usize;
    let mut after = 0usize;
    for anchor in baseline {
        if let Some(position) = current[after..].iter().position(|name| *name == anchor) {
            anchors += 1;
            after += position + 1;
        }
    }
    if anchors
        < policy["anchor_quorum"]
            .as_u64()
            .ok_or_else(|| Error::broken("Pinned frontier policy is invalid."))? as usize
    {
        return Ok(false);
    }
    let start = rows
        .iter()
        .rposition(|row| {
            row.get::<String, _>("pin_state") == "unpinned"
                && !row.get::<bool, _>("frontier_member")
        })
        .map_or(0, |index| index + 1);
    let mut tail = 0usize;
    for row in &rows[start..] {
        let pin: String = row.get("pin_state");
        if pin == "pinned" {
            continue;
        }
        if pin != "unpinned" || row.get::<String, _>("discovery_disposition") != "known_terminal" {
            tail = 0;
            continue;
        }
        tail += 1;
        if tail
            >= policy["known_tail"]
                .as_u64()
                .ok_or_else(|| Error::broken("Pinned frontier policy is invalid."))?
                as usize
        {
            return Ok(true);
        }
    }
    Ok(false)
}
