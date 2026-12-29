//! The posts of a job: how many are in which state, and which were put off or left out.
use super::*;

#[derive(Serialize)]
pub struct DeferredPostObservation {
    pub post_id: i64,
    pub shortcode: String,
    pub stage: PostDeferRequestStage,
    pub reason: PostDeferRequestReason,
    pub carousel_complete: bool,
    pub expected_assets: Option<i32>,
    pub source_ordinals: Vec<i32>,
    pub current_receipt_ordinals: Vec<i32>,
    pub current_report_ordinals: Vec<i32>,
    pub terminal_receipt_ordinals: Vec<i32>,
}
pub(super) fn validate_ordinals(ordinals: &[i32]) -> Result<()> {
    bounded(
        ordinals.len(),
        muselens_core::photos::media::MAX_CAROUSEL_ASSETS as usize,
    )?;
    if ordinals.iter().any(|ordinal| {
        !(1..=muselens_core::photos::media::MAX_CAROUSEL_ASSETS as i32).contains(ordinal)
    }) || ordinals.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(metadata_failure());
    }
    Ok(())
}
pub(super) fn deferred_post(post: &sqlx::postgres::PgRow) -> Result<DeferredPostObservation> {
    let post_id: i64 = post.try_get("post_id").map_err(database_failure)?;
    let shortcode: String = post.try_get("shortcode").map_err(database_failure)?;
    if post_id <= 0
        || shortcode.is_empty()
        || shortcode.len() > 64
        || !shortcode
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(metadata_failure());
    }
    let stage: String = post.try_get("defer_stage").map_err(database_failure)?;
    let reason: String = post.try_get("defer_reason").map_err(database_failure)?;
    let state: String = post.try_get("job_state").map_err(database_failure)?;
    let acquisition_failure = matches!(
        (stage.as_str(), reason.as_str()),
        ("navigation", "navigation_failed")
            | ("publication", "publication_unavailable")
            | ("media", "media_unavailable")
            | ("carousel", "carousel_incomplete")
            | ("download", "download_failed")
            | ("analysis", "analysis_failed")
    );
    let membership_ignore = state == "acquisition_skipped"
        && stage == "membership"
        && matches!(
            reason.as_str(),
            "membership_unverified" | "membership_unavailable"
        );
    if !matches!(state.as_str(), "deferred_error" | "acquisition_skipped")
        || !(acquisition_failure || membership_ignore)
    {
        return Err(metadata_failure());
    }
    let source: Vec<i32> = post.try_get("source_ordinals").map_err(database_failure)?;
    let receipt: Vec<i32> = post.try_get("receipt_ordinals").map_err(database_failure)?;
    let report: Vec<i32> = post.try_get("report_ordinals").map_err(database_failure)?;
    let terminal: Vec<i32> = post
        .try_get("terminal_ordinals")
        .map_err(database_failure)?;
    for ordinals in [&source, &receipt, &report, &terminal] {
        validate_ordinals(ordinals)?;
    }
    Ok(DeferredPostObservation {
        post_id,
        shortcode,
        stage: serde_json::from_value(json!(stage)).map_err(|_| metadata_failure())?,
        reason: serde_json::from_value(json!(reason)).map_err(|_| metadata_failure())?,
        carousel_complete: post
            .try_get("carousel_complete")
            .map_err(database_failure)?,
        expected_assets: post.try_get("expected_assets").map_err(database_failure)?,
        source_ordinals: source,
        current_receipt_ordinals: receipt,
        current_report_ordinals: report,
        terminal_receipt_ordinals: terminal,
    })
}

pub(super) struct JobPosts {
    pub(super) registered: u64,
    pub(super) states: BTreeMap<String, u64>,
    pub(super) sealed: u64,
    pub(super) noncontiguous: u64,
    pub(super) identity_sha256: String,
    pub(super) deferred: Vec<DeferredPostObservation>,
    pub(super) ownership_skipped: Vec<String>,
    pub(super) acquisition_skipped: Vec<DeferredPostObservation>,
}

pub(super) async fn job_posts(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
) -> Result<JobPosts> {
    let scope = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/job_scope.sql"
    ))
    .bind(job_id)
    .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(scope.len(), MAX_ROWS)?;
    let mut states = BTreeMap::new();
    let mut sealed = 0u64;
    let mut noncontiguous = 0u64;
    let mut post_ids = Vec::with_capacity(scope.len());
    let mut deferred = Vec::new();
    let mut ownership_skipped = Vec::new();
    let mut acquisition_skipped = Vec::new();
    for post in &scope {
        let state: String = post.try_get("job_state").map_err(database_failure)?;
        increment(&mut states, &state)?;
        if state == "deferred_error" {
            bounded(deferred.len() + 1, MAX_DEFERRED_POSTS)?;
            deferred.push(deferred_post(post)?);
        }
        if state == "acquisition_skipped" {
            acquisition_skipped.push(deferred_post(post)?);
        }
        if state == "ownership_skipped" {
            ownership_skipped.push(post_code(post)?);
        }
        post_ids.push(json!([
            post.try_get::<i64, _>("post_id")
                .map_err(database_failure)?,
            post.try_get::<String, _>("shortcode")
                .map_err(database_failure)?
        ]));
        if post
            .try_get::<bool, _>("carousel_complete")
            .map_err(database_failure)?
        {
            sealed += 1;
            if !contiguous(post)? {
                noncontiguous += 1;
            }
        }
    }
    Ok(JobPosts {
        registered: u64::try_from(scope.len()).map_err(|_| metadata_failure())?,
        states,
        sealed,
        noncontiguous,
        identity_sha256: canonical::sha256(&post_ids)?,
        deferred,
        ownership_skipped,
        acquisition_skipped,
    })
}

fn post_code(post: &sqlx::postgres::PgRow) -> Result<String> {
    let code: String = post.try_get("shortcode").map_err(database_failure)?;
    if code.is_empty()
        || code.len() > 64
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(metadata_failure());
    }
    Ok(code)
}

/// Does a sealed post hold every slide from the first to the last?
fn contiguous(post: &sqlx::postgres::PgRow) -> Result<bool> {
    let expected: Option<i32> = post.try_get("expected_assets").map_err(database_failure)?;
    let count: i64 = post.try_get("asset_count").map_err(database_failure)?;
    let first: Option<i32> = post.try_get("first_slide").map_err(database_failure)?;
    let last: Option<i32> = post.try_get("last_slide").map_err(database_failure)?;
    Ok(
        expected.is_some_and(|expected| i64::from(expected) == count)
            && first == Some(1)
            && last == expected,
    )
}
