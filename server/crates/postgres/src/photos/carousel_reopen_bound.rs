//! Immutable expected count for an audited carousel reopening. It ends when the post got more
//! slides than that.
use muselens_core::{Error, Result, photos::media::MAX_CAROUSEL_ASSETS};
use serde_json::Value;
use sqlx::PgConnection;

pub(crate) async fn approved_count(
    connection: &mut PgConnection,
    post_id: i64,
    source_expected: Option<i32>,
    job_expected: Option<i32>,
) -> Result<Option<i32>> {
    let rows: Vec<Option<Value>> = sqlx::query_scalar(include_str!(
        "../../sql/compact/corrections/carousel_reopen_bound_1.sql"
    ))
    .bind(post_id.to_string())
    .fetch_all(connection)
    .await
    .map_err(crate::database_error)?;
    let count = match rows.as_slice() {
        [] => return Ok(None),
        [Some(value)] => value
            .as_i64()
            .filter(|count| (2..=i64::from(MAX_CAROUSEL_ASSETS)).contains(count))
            .map(|count| count as i32)
            .ok_or_else(|| Error::broken("Approved carousel reopening count is invalid."))?,
        _ => {
            return Err(Error::broken(
                "Approved carousel reopening evidence is invalid.",
            ));
        }
    };
    let stored = || [source_expected, job_expected].into_iter().flatten();
    if stored().any(|expected| expected > count) {
        return Ok(None);
    }
    if stored().any(|expected| expected != count) {
        return Err(Error::broken(
            "Stored carousel closure conflicts with the approved reopening.",
        ));
    }
    Ok(Some(count))
}
