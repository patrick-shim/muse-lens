//! What a new reading of a list begins with: its record, and the posts that wait from before.
use crate::database_error;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    setup::configuration::{PostSelection, ValidatedConfiguration},
};
use sqlx::PgConnection;
use uuid::Uuid;

pub(super) async fn start_scan(
    connection: &mut PgConnection,
    profile_id: i64,
    config: &ValidatedConfiguration,
    digest: &str,
    mode: &str,
    now: &str,
) -> Result<i64> {
    let limit = config.as_value()["run"]["scan_post_limit"]
        .as_i64()
        .ok_or_else(|| Error::broken("Pinned scan limit is invalid."))?;
    sqlx::query_scalar(include_str!(
        "../../../sql/compact/discovery/discovery_31.sql"
    ))
    .bind(profile_id)
    .bind(if limit == 0 { None } else { Some(limit as i32) })
    .bind(
        config.as_value()["limits"]["max_scrolls"]
            .as_i64()
            .ok_or_else(|| Error::broken("Pinned scroll bound is invalid."))? as i32,
    )
    .bind(digest)
    .bind(mode)
    .bind(now)
    .fetch_one(connection)
    .await
    .map_err(database_error)
}
pub(super) async fn apply_remembered_acquisition_skips(
    connection: &mut PgConnection,
    job_id: Uuid,
    scan_id: i64,
) -> Result<()> {
    sqlx::query(include_str!(
        "../../../sql/compact/discovery/remembered_acquisition_skips.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn adopt_pending_source_posts(
    connection: &mut PgConnection,
    job_id: Uuid,
    scan_id: i64,
    profile_id: i64,
) -> Result<()> {
    sqlx::query(include_str!(
        "../../../sql/compact/discovery/adopt_pending_source_posts.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .bind(profile_id)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

/// A post whose date an earlier job read, and which is outside of the dates that apply now,
/// is not opened again to read the same date. When the dates change, the next job takes it.
pub(super) async fn pass_known_dates(
    connection: &mut PgConnection,
    job_id: Uuid,
    scan_id: i64,
    config: &ValidatedConfiguration,
) -> Result<()> {
    let dated: Vec<(i64, String)> = sqlx::query_as(include_str!(
        "../../../sql/compact/discovery/dated_pending.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database_error)?;
    for (post_id, published) in dated {
        let Ok(published) = DateTime::parse_from_rfc3339(&published) else {
            continue;
        };
        let published = published.with_timezone(&Utc);
        let day = config.publication_date(&published)?;
        if config.select_post(day, 0) != PostSelection::OutsideWindow {
            continue;
        }
        sqlx::query(include_str!(
            "../../../sql/compact/discovery/outside_dates.sql"
        ))
        .bind(job_id)
        .bind(post_id)
        .bind(published)
        .bind(day)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    }
    Ok(())
}
