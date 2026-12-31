//! One atomic declaration establishes a stable contiguous asset identity.
mod statements;
use crate::photos::{
    carousel_kind_correction::effective_first_video, carousel_reopen_bound::approved_count,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::refusals::Refusal,
    photos::media::{AssetDescriptor, AssetKind},
};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

pub(crate) struct DeclaredAsset {
    pub(crate) profile_id: i64,
    pub(crate) post_id: i64,
    pub(crate) asset_id: i64,
    pub(crate) effective_maximum: i64,
}
/// Whether the job may still work on the post, from the row that locked it.
pub(crate) fn still_open(post: &PgRow) -> Result<()> {
    if post.get::<Option<String>, _>("date_action").as_deref() != Some("process")
        || !["actionable", "accepted"].contains(&post.get::<String, _>("job_state").as_str())
    {
        return Err(Error::refused(
            Refusal::PostClosed,
            "Post is not process-eligible for this job.",
        ));
    }
    Ok(())
}
pub(crate) async fn declare_asset(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
    descriptor: &AssetDescriptor,
    maximum_bytes: i64,
) -> Result<DeclaredAsset> {
    descriptor.validate()?;
    let context = sqlx::query(include_str!(
        "../../sql/compact/asset_declaration/lock_actionable_post.sql"
    ))
    .bind(&descriptor.post_shortcode)
    .bind(run_id)
    .bind(job_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(crate::database_error)?
    .ok_or_else(|| {
        Error::refused(
            Refusal::PostUnlisted,
            "Post was not accepted by this browser run.",
        )
    })?;
    still_open(&context)?;
    let post_id: i64 = context.get("post_id");
    if descriptor.slide_index == 1 && effective_first_video(connection, post_id).await?.is_some() {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Audited video history cannot be declared as a new asset.",
        ));
    }
    let source_expected: Option<i32> = context.get("source_expected_assets");
    let job_expected: Option<i32> = context.get("job_expected_assets");
    let maximum = allowed_bytes(&context.get("resolved_config"), descriptor, maximum_bytes)?;
    let now = DateTime::parse_from_rfc3339(&descriptor.observed_at)
        .map_err(|_| Error::invalid("Observation time is invalid."))?
        .with_timezone(&Utc)
        .to_rfc3339();
    let sequence = sqlx::query(statements::SEQUENCE)
        .bind(post_id)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let matches = sqlx::query(statements::MATCHES)
        .bind(post_id)
        .bind(descriptor.slide_index as i32)
        .bind(&descriptor.stable_key)
        .fetch_all(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    if matches
        .iter()
        .any(|asset| asset.get::<bool, _>("superseded"))
    {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Superseded carousel observations cannot be declared again.",
        ));
    }
    if matches.len() > 1 {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Asset slide and stable key identify different history rows.",
        ));
    }
    // The owner added a slide, or one of the records is not on the page any more.
    let added = matches.is_empty();
    let reopened_expected =
        approved_count(connection, post_id, source_expected, job_expected).await?;
    let source_complete = context.get::<i32, _>("source_carousel_complete") != 0;
    if source_complete && !added {
        validate_closed_count(
            descriptor,
            source_expected,
            "Carousel asset count conflicts with accepted history.",
        )?;
    }
    if context.get::<bool, _>("job_carousel_complete") && !added {
        validate_closed_count(
            descriptor,
            job_expected,
            "Job carousel count conflicts with accepted history.",
        )?;
    }
    if reopened_expected.is_some() && !added {
        validate_closed_count(
            descriptor,
            reopened_expected,
            "Carousel asset count conflicts with the approved reopening.",
        )?;
    }
    let asset_id = if let Some(asset) = matches.first() {
        observed_again(connection, descriptor, asset, &now).await?
    } else {
        if i64::from(descriptor.slide_index) != sequence.get::<i64, _>("max_slide") + 1 {
            return Err(Error::refused(
                Refusal::SlidesDiffer,
                "Carousel slides must be declared contiguously.",
            ));
        }
        if source_complete {
            // The post is complete with it, for the jobs that did not end yet, too.
            let count = descriptor.slide_index as i32;
            sqlx::query(statements::COMPLETE)
                .bind(count)
                .bind(&now)
                .bind(post_id)
                .execute(&mut *connection)
                .await
                .map_err(crate::database_error)?;
            sqlx::query(statements::GROW)
                .bind(count)
                .bind(post_id)
                .execute(&mut *connection)
                .await
                .map_err(crate::database_error)?;
        }
        sqlx::query_scalar(statements::CREATE)
            .bind(post_id)
            .bind(descriptor.slide_index as i32)
            .bind(&descriptor.stable_key)
            .bind(&descriptor.provider_media_id)
            .bind(descriptor.kind.as_str())
            .bind(&descriptor.source_host)
            .bind(&descriptor.source_path)
            .bind(&descriptor.source_url_sha256)
            .bind(&descriptor.file_suffix)
            .bind(&descriptor.declared_content_type)
            .bind(&now)
            .fetch_one(&mut *connection)
            .await
            .map_err(crate::database_error)?
    };
    if descriptor.carousel_complete {
        complete(connection, job_id, post_id, descriptor, &now).await?;
    }
    Ok(DeclaredAsset {
        profile_id: context.get("profile_id"),
        post_id,
        asset_id,
        effective_maximum: maximum,
    })
}

/// How large the file may be, by the job and by the server. A photo says its size and kind now.
fn allowed_bytes(
    config: &serde_json::Value,
    descriptor: &AssetDescriptor,
    maximum_bytes: i64,
) -> Result<i64> {
    let maximum = maximum_bytes.min(
        config["upload"]["max_bytes"]
            .as_i64()
            .ok_or_else(|| Error::broken("Pinned upload policy is invalid."))?,
    );
    if descriptor.kind == AssetKind::Photo {
        if descriptor
            .declared_byte_size
            .is_none_or(|size| size > maximum as u64)
        {
            return Err(Error::refused(
                Refusal::PhotoTooLarge,
                "Declared upload exceeds the job upload bound.",
            ));
        }
        let mime = descriptor
            .declared_content_type
            .as_deref()
            .ok_or_else(|| Error::invalid("Photo content type is required."))?
            .split(';')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if config["upload"]["accepted_content_types"]
            .as_array()
            .is_none_or(|types| !types.iter().any(|item| item.as_str() == Some(&mime)))
        {
            return Err(Error::refused(
                Refusal::PhotoKindRefused,
                "Declared image content type is not allowed.",
            ));
        }
    }
    Ok(maximum)
}

/// A slide that was seen before keeps its place, name and kind.
async fn observed_again(
    connection: &mut PgConnection,
    descriptor: &AssetDescriptor,
    asset: &PgRow,
    now: &str,
) -> Result<i64> {
    if asset.get::<i64, _>("slide_index") != i64::from(descriptor.slide_index)
        || asset.get::<String, _>("stable_key") != descriptor.stable_key
    {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Asset identity conflicts with accepted carousel history.",
        ));
    }
    let kind: String = asset.get("kind");
    if kind != "unknown" && kind != descriptor.kind.as_str() {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Terminal asset kind conflicts with accepted history.",
        ));
    }
    let id: i64 = asset.get("id");
    sqlx::query(statements::UPDATE)
        .bind(&descriptor.provider_media_id)
        .bind(descriptor.kind.as_str())
        .bind(&descriptor.source_host)
        .bind(&descriptor.source_path)
        .bind(&descriptor.source_url_sha256)
        .bind(&descriptor.file_suffix)
        .bind(&descriptor.declared_content_type)
        .bind(now)
        .bind(id)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    Ok(id)
}

/// The app saw the end of the post: every slide of it is recorded.
async fn complete(
    connection: &mut PgConnection,
    job_id: Uuid,
    post_id: i64,
    descriptor: &AssetDescriptor,
    now: &str,
) -> Result<()> {
    let expected = descriptor
        .expected_assets
        .ok_or_else(|| Error::invalid("Carousel expected count is required."))?
        as i32;
    let observed = sqlx::query(statements::SEQUENCE)
        .bind(post_id)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    if observed.get::<i64, _>("asset_count") != i64::from(expected)
        || observed.get::<i64, _>("max_slide") != i64::from(expected)
    {
        return Err(Error::refused(
            Refusal::SlidesUnfinished,
            "Carousel completion requires the exact contiguous slide set.",
        ));
    }
    sqlx::query(statements::COMPLETE)
        .bind(expected)
        .bind(now)
        .bind(post_id)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(statements::FINISH)
        .bind(expected)
        .bind(job_id)
        .bind(post_id)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}

fn validate_closed_count(
    descriptor: &AssetDescriptor,
    expected: Option<i32>,
    conflict: &'static str,
) -> Result<()> {
    let expected = expected
        .filter(|count| *count > 0)
        .ok_or_else(|| Error::refused(Refusal::SlidesDiffer, conflict))? as u32;
    if descriptor.slide_index > expected
        || (descriptor.carousel_complete && descriptor.expected_assets != Some(expected))
    {
        return Err(Error::refused(Refusal::SlidesDiffer, conflict));
    }
    Ok(())
}
