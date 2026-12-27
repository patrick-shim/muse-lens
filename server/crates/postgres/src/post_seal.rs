//! Exact observed carousel closure, independent of photo transfer and processing.
use super::{
    carousel_kind_correction::effective_first_video,
    carousel_reopen_bound::approved_count,
    idempotency::{self, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
    posts::post_digest,
};
use muselens_core::{
    Error, Result,
    contracts::{Validate, discovery::*},
    control::MutationReply,
};
use sqlx::{PgPool, Row};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(crate) async fn seal(
    pool: &PgPool,
    job_id: Uuid,
    agent_id: Uuid,
    request_id: Uuid,
    shortcode: &str,
    request: &PostSealRequest,
) -> Result<MutationReply<PostSealResponse>> {
    request.validate()?;
    let digest = post_digest("post.seal", job_id, shortcode, request)?;
    let mutation = MutationIdentity {
        agent_id,
        request_id,
        operation: "post.seal",
        request_sha256: &digest,
    };
    let mut transaction = pool.begin().await.map_err(super::database_error)?;
    if let Some(replay) =
        idempotency::load(&mut transaction, &mutation, ReplayDecoration::Duplicate).await?
    {
        transaction.commit().await.map_err(super::database_error)?;
        return Ok(MutationReply::Replayed(replay));
    }
    leases::lock_writable(
        &mut transaction,
        LeaseIdentity {
            job_id,
            agent_id,
            run_id: request.run_id,
            lease_token: &request.lease_token,
            fence_generation: request.fence_generation,
        },
        &[],
    )
    .await?;
    let context = sqlx::query(include_str!("../sql/compact/posts/lock_sealable_post.sql"))
        .bind(shortcode)
        .bind(request.run_id)
        .bind(job_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(super::database_error)?
        .ok_or_else(|| {
            Error::not_found(
                "Post is not a verified member of this run's stable-bottom or closed discovery.",
            )
        })?;
    if context.get::<Option<String>, _>("date_action").as_deref() != Some("process")
        || !["actionable", "accepted"].contains(&context.get::<String, _>("job_state").as_str())
    {
        return Err(Error::conflict(
            "Post is not process-eligible for this job.",
        ));
    }
    let config: serde_json::Value = context.get("resolved_config");
    let count = i32::try_from(request.slides.len())
        .map_err(|_| Error::invalid("Observed carousel count is invalid."))?;
    let maximum = config["limits"]["max_carousel_slides"]
        .as_u64()
        .ok_or_else(|| Error::conflict("Pinned carousel policy is invalid."))?;
    if request.slides.len() as u64 > maximum {
        return Err(Error::conflict(
            "Observed carousel exceeds the pinned policy.",
        ));
    }
    let source_complete = context.get::<i32, _>("source_carousel_complete") != 0;
    let source_expected: Option<i32> = context.get("source_expected_assets");
    let job_complete: bool = context.get("carousel_complete");
    let job_expected: Option<i32> = context.get("expected_assets");
    let post_id: i64 = context.get("post_id");
    let reopened_expected =
        approved_count(&mut transaction, post_id, source_expected, job_expected).await?;
    if source_complete != source_expected.is_some()
        || job_complete != job_expected.is_some()
        || source_expected.is_some_and(|expected| expected != count)
        || job_expected.is_some_and(|expected| expected != count)
        || reopened_expected.is_some_and(|expected| expected != count)
    {
        return Err(Error::conflict(
            "Observed carousel count conflicts with accepted history.",
        ));
    }
    let assets = sqlx::query(include_str!("../sql/compact/posts/post_seal_1.sql"))
        .bind(post_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(super::database_error)?;
    if assets.len() != request.slides.len() {
        return Err(Error::conflict(
            "Observed carousel must match the complete accepted slide set.",
        ));
    }
    let receipt_sql = concat!(
        "SELECT receipts.asset_id,receipts.state,",
        include_str!("../sql/compact/posts/committed_upload.sql"),
        include_str!("../sql/compact/posts/post_seal_2.sql")
    );
    let receipts = sqlx::query(receipt_sql)
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(super::database_error)?;
    let states: BTreeMap<i64, (String, bool)> = receipts
        .iter()
        .map(|row| {
            (
                row.get("asset_id"),
                (row.get("state"), row.get("upload_committed")),
            )
        })
        .collect();
    let corrected = effective_first_video(&mut transaction, post_id).await?;
    for (observed, asset) in request.slides.iter().zip(&assets) {
        let asset_id: i64 = asset.get("id");
        let kind: &str = asset.get("kind");
        let status: &str = asset.get("status");
        let corrected_video = corrected
            .as_ref()
            .is_some_and(|proof| proof.asset_id == asset_id);
        let kind = if corrected_video { "video" } else { kind };
        if observed.slide_index != asset.get::<i64, _>("slide_index")
            || observed.stable_key != asset.get::<String, _>("stable_key")
            || observed.kind.as_str() != kind
        {
            return Err(Error::conflict(
                "Observed slide identity conflicts with accepted history.",
            ));
        }
        let eligible = match kind {
            "video" if corrected_video => !states.contains_key(&asset_id),
            "video" => status == "skipped_video",
            "photo" => states.get(&asset_id).map_or_else(
                || ["saved", "filtered"].contains(&status),
                |(state, committed)| {
                    ["verifying_existing", "retained", "filtered"].contains(&state.as_str())
                        || (state == "publishing" && *committed)
                },
            ),
            _ => false,
        };
        if !eligible {
            return Err(Error::conflict(
                "Observed slide does not have accepted processing or history.",
            ));
        }
    }
    sqlx::query(include_str!("../sql/compact/posts/post_seal_3.sql"))
        .bind(count)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(post_id)
        .execute(&mut *transaction)
        .await
        .map_err(super::database_error)?;
    sqlx::query(include_str!("../sql/compact/posts/post_seal_4.sql"))
        .bind(count)
        .bind(job_id)
        .bind(post_id)
        .execute(&mut *transaction)
        .await
        .map_err(super::database_error)?;
    let response = PostSealResponse {
        post_id,
        shortcode: shortcode.into(),
        expected_assets: i64::from(count),
        duplicate: false,
    };
    idempotency::store(&mut transaction, &mutation, 200, &response).await?;
    transaction.commit().await.map_err(super::database_error)?;
    Ok(MutationReply::Fresh(response))
}
