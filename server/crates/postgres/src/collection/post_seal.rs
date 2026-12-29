//! Exact observed carousel closure, independent of photo transfer and processing. The slides
//! that the owner removed since then keep their records and photos.
use crate::{
    base::{
        idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
        leases::{self, LeaseIdentity},
    },
    collection::post_requests::post_digest,
    photos::{
        carousel_kind_correction::effective_first_video, carousel_reopen_bound::approved_count,
    },
};
use muselens_core::{
    Error, Result,
    base::refusals::Refusal,
    contracts::{Validate, discovery::*},
    services::control::MutationReply,
};
use sqlx::{PgConnection, PgPool, Row};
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
    let mut transaction =
        match idempotency::begin(pool, &mutation, ReplayDecoration::Duplicate).await? {
            Mutation::Fresh(transaction) => transaction,
            Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
        };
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
    let context = sqlx::query(include_str!(
        "../../sql/compact/posts/lock_sealable_post.sql"
    ))
    .bind(shortcode)
    .bind(request.run_id)
    .bind(job_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(crate::database_error)?
    .ok_or_else(|| {
        Error::refused(
            Refusal::PostUnlisted,
            "Post is not a verified member of this run's discovery.",
        )
    })?;
    if context.get::<Option<String>, _>("date_action").as_deref() != Some("process")
        || !["actionable", "accepted"].contains(&context.get::<String, _>("job_state").as_str())
    {
        return Err(Error::refused(
            Refusal::PostClosed,
            "Post is not process-eligible for this job.",
        ));
    }
    let config: serde_json::Value = context.get("resolved_config");
    let absent = request.absent.as_deref().unwrap_or_default();
    let count = i32::try_from(request.records())
        .map_err(|_| Error::invalid("Observed carousel count is invalid."))?;
    let maximum = config["limits"]["max_carousel_slides"]
        .as_u64()
        .ok_or_else(|| Error::broken("Pinned carousel policy is invalid."))?;
    if request.slides.len() as u64 > maximum {
        return Err(Error::refused(
            Refusal::SlidesTooMany,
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
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Observed carousel count conflicts with accepted history.",
        ));
    }
    let assets = sqlx::query(include_str!("../../sql/compact/posts/post_seal_1.sql"))
        .bind(post_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    if assets.len() != request.records() {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Observed carousel must match the complete accepted slide set.",
        ));
    }
    let receipt_sql = concat!(
        "SELECT receipts.asset_id,receipts.state,",
        include_str!("../../sql/compact/posts/committed_upload.sql"),
        include_str!("../../sql/compact/posts/post_seal_2.sql")
    );
    let receipts = sqlx::query(receipt_sql)
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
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
    let (gone, there): (Vec<_>, Vec<_>) = assets
        .iter()
        .partition(|asset| absent.contains(&asset.get::<i64, _>("slide_index")));
    for (observed, asset) in request.slides.iter().zip(there) {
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
            return Err(Error::refused(
                Refusal::SlidesDiffer,
                "Observed slide identity conflicts with accepted history.",
            ));
        }
        let eligible = match kind {
            "video" if corrected_video => !states.contains_key(&asset_id),
            "video" => status == "skipped_video",
            "photo" => states.get(&asset_id).map_or_else(
                || ["saved", "filtered"].contains(&status),
                |(state, committed)| {
                    ["retained", "filtered"].contains(&state.as_str())
                        || (state == "publishing" && *committed)
                },
            ),
            _ => false,
        };
        if !eligible {
            return Err(Error::refused(
                Refusal::SlidesUnfinished,
                "Observed slide does not have accepted processing or history.",
            ));
        }
    }
    let gone: Vec<i64> = gone.iter().map(|asset| asset.get("id")).collect();
    for id in &gone {
        let state = states.get(id).map(|(state, _)| state.as_str());
        left(&mut transaction, job_id, *id, state).await?;
    }
    sqlx::query(include_str!("../../sql/compact/posts/slides_left.sql"))
        .bind(post_id)
        .bind(&gone)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    if !gone.is_empty() {
        tracing::info!(event="slides_gone",post_id,detail=?absent,"The post does not have these slides any more; their photos stay");
    }
    sqlx::query(include_str!("../../sql/compact/posts/post_seal_3.sql"))
        .bind(count)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(post_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../sql/compact/posts/post_seal_4.sql"))
        .bind(count)
        .bind(job_id)
        .bind(post_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let response = PostSealResponse {
        post_id,
        shortcode: shortcode.into(),
        expected_assets: i64::from(count),
        duplicate: false,
    };
    idempotency::accept(transaction, &mutation, response).await
}

/// The job has something of a slide that its owner removed. A photo that did not come yet never
/// comes now, so nobody waits for it. What the server works on ends first.
async fn left(
    connection: &mut PgConnection,
    job_id: Uuid,
    asset_id: i64,
    state: Option<&str>,
) -> Result<()> {
    let unfinished = || {
        Error::refused(
            Refusal::SlidesUnfinished,
            "A removed slide still has work of this job.",
        )
    };
    match state {
        None | Some("publishing" | "retained" | "filtered") => return Ok(()),
        Some("awaiting_analysis" | "awaiting_upload") => {}
        Some(_) => return Err(unfinished()),
    }
    let upload: Option<Uuid> =
        sqlx::query_scalar(include_str!("../../sql/compact/posts/photo_left.sql"))
            .bind(job_id)
            .bind(asset_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(crate::database_error)?;
    if let Some(upload) = upload
        && !crate::photos::uploads::close_unused(connection, upload, job_id, asset_id).await?
    {
        return Err(unfinished());
    }
    Ok(())
}
