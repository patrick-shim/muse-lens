//! One atomic declaration establishes a stable contiguous asset identity.
#[path = "compact/asset_declaration.rs"]
mod compact;
use super::{
    carousel_kind_correction::effective_first_video, carousel_reopen_bound::approved_count,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    media::{AssetDescriptor, AssetKind},
};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

pub(crate) struct DeclaredAsset {
    pub(crate) profile_id: i64,
    pub(crate) post_id: i64,
    pub(crate) asset_id: i64,
    pub(crate) effective_maximum: i64,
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
        "../sql/compact/asset_declaration/lock_actionable_post.sql"
    ))
    .bind(&descriptor.post_shortcode)
    .bind(run_id)
    .bind(job_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(super::database_error)?
    .ok_or_else(|| Error::not_found("Post was not accepted by this browser run."))?;
    if context.get::<Option<String>, _>("date_action").as_deref() != Some("process")
        || !["actionable", "accepted"].contains(&context.get::<String, _>("job_state").as_str())
    {
        return Err(Error::conflict(
            "Post is not process-eligible for this job.",
        ));
    }
    let post_id: i64 = context.get("post_id");
    if descriptor.slide_index == 1 && effective_first_video(connection, post_id).await?.is_some() {
        return Err(Error::conflict(
            "Audited video history cannot be declared as a new asset.",
        ));
    }
    let source_expected: Option<i32> = context.get("source_expected_assets");
    let job_expected: Option<i32> = context.get("job_expected_assets");
    let reopened_expected =
        approved_count(connection, post_id, source_expected, job_expected).await?;
    if context.get::<i32, _>("source_carousel_complete") != 0 {
        validate_closed_count(
            descriptor,
            source_expected,
            "Carousel asset count conflicts with accepted history.",
        )?;
    }
    if context.get::<bool, _>("job_carousel_complete") {
        validate_closed_count(
            descriptor,
            job_expected,
            "Job carousel count conflicts with accepted history.",
        )?;
    }
    if reopened_expected.is_some() {
        validate_closed_count(
            descriptor,
            reopened_expected,
            "Carousel asset count conflicts with the approved reopening.",
        )?;
    }
    let config: serde_json::Value = context.get("resolved_config");
    let maximum = maximum_bytes.min(
        config["upload"]["max_bytes"]
            .as_i64()
            .ok_or_else(|| Error::conflict("Pinned upload policy is invalid."))?,
    );
    if descriptor.kind == AssetKind::Photo {
        if descriptor
            .declared_byte_size
            .is_none_or(|size| size > maximum as u64)
        {
            return Err(Error::conflict(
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
            return Err(Error::conflict(
                "Declared image content type is not allowed.",
            ));
        }
    }
    let now = DateTime::parse_from_rfc3339(&descriptor.observed_at)
        .map_err(|_| Error::invalid("Observation time is invalid."))?
        .with_timezone(&Utc)
        .to_rfc3339();
    let sequence = sqlx::query(compact::SEQUENCE)
        .bind(post_id)
        .fetch_one(&mut *connection)
        .await
        .map_err(super::database_error)?;
    let matches = sqlx::query(compact::MATCHES)
        .bind(post_id)
        .bind(descriptor.slide_index as i32)
        .bind(&descriptor.stable_key)
        .fetch_all(&mut *connection)
        .await
        .map_err(super::database_error)?;
    if matches
        .iter()
        .any(|asset| asset.get::<bool, _>("superseded"))
    {
        return Err(Error::conflict(
            "Superseded carousel observations cannot be declared again.",
        ));
    }
    if matches.len() > 1 {
        return Err(Error::conflict(
            "Asset slide and stable key identify different history rows.",
        ));
    }
    let asset_id = if let Some(asset) = matches.first() {
        if asset.get::<i64, _>("slide_index") != i64::from(descriptor.slide_index)
            || asset.get::<String, _>("stable_key") != descriptor.stable_key
        {
            return Err(Error::conflict(
                "Asset identity conflicts with accepted carousel history.",
            ));
        }
        let kind: String = asset.get("kind");
        if kind != "unknown" && kind != descriptor.kind.as_str() {
            return Err(Error::conflict(
                "Terminal asset kind conflicts with accepted history.",
            ));
        }
        let id: i64 = asset.get("id");
        sqlx::query(compact::UPDATE)
            .bind(&descriptor.provider_media_id)
            .bind(descriptor.kind.as_str())
            .bind(&descriptor.source_host)
            .bind(&descriptor.source_path)
            .bind(&descriptor.source_url_sha256)
            .bind(&descriptor.file_suffix)
            .bind(&descriptor.declared_content_type)
            .bind(&now)
            .bind(id)
            .execute(&mut *connection)
            .await
            .map_err(super::database_error)?;
        id
    } else {
        if i64::from(descriptor.slide_index) != sequence.get::<i64, _>("max_slide") + 1 {
            return Err(Error::conflict(
                "Carousel slides must be declared contiguously.",
            ));
        }
        sqlx::query_scalar(compact::CREATE)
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
            .map_err(super::database_error)?
    };
    if descriptor.carousel_complete {
        let expected = descriptor
            .expected_assets
            .ok_or_else(|| Error::invalid("Carousel expected count is required."))?
            as i32;
        let observed = sqlx::query(compact::SEQUENCE)
            .bind(post_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(super::database_error)?;
        if observed.get::<i64, _>("asset_count") != i64::from(expected)
            || observed.get::<i64, _>("max_slide") != i64::from(expected)
        {
            return Err(Error::conflict(
                "Carousel completion requires the exact contiguous slide set.",
            ));
        }
        sqlx::query(compact::COMPLETE)
            .bind(expected)
            .bind(&now)
            .bind(post_id)
            .execute(&mut *connection)
            .await
            .map_err(super::database_error)?;
        sqlx::query(compact::FINISH)
            .bind(expected)
            .bind(job_id)
            .bind(post_id)
            .execute(&mut *connection)
            .await
            .map_err(super::database_error)?;
    }
    Ok(DeclaredAsset {
        profile_id: context.get("profile_id"),
        post_id,
        asset_id,
        effective_maximum: maximum,
    })
}

fn validate_closed_count(
    descriptor: &AssetDescriptor,
    expected: Option<i32>,
    conflict: &'static str,
) -> Result<()> {
    let expected = expected
        .filter(|count| *count > 0)
        .ok_or_else(|| Error::conflict(conflict))? as u32;
    if descriptor.slide_index > expected
        || (descriptor.carousel_complete && descriptor.expected_assets != Some(expected))
    {
        return Err(Error::conflict(conflict));
    }
    Ok(())
}
