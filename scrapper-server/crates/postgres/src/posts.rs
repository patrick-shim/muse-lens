//! Fenced date inspection, accepted-slide resume and honest per-post deferral.
use super::{
    audit::{AuditEvent, record},
    carousel_kind_correction::effective_first_video,
    carousel_reopen_bound::approved_count,
    idempotency::{self, MutationIdentity, ReplayDecoration},
    jobs::{ownership_skip_enabled, post_skip_contract, post_skip_enabled},
    leases::{self, LeaseIdentity},
    uploads::{UnsubmittedDisposition, recover_unsubmitted_post},
};
use chrono::{DateTime, NaiveDate, Utc};
use scrapper_core::{
    Error, Result, canonical,
    configuration::{PostSelection, ValidatedConfiguration},
    contracts::{Validate, discovery::*},
    control::{MutationReply, Posts},
    media::MAX_CAROUSEL_ASSETS,
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

#[derive(Clone)]
pub struct PostRepository {
    pool: PgPool,
}
impl PostRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl Posts for PostRepository {
    async fn skip_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSkipRequest,
    ) -> Result<MutationReply<PostSkipResponse>> {
        request.validate()?;
        let digest = post_digest("post.skip", job_id, shortcode, request)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "post.skip",
            request_sha256: &digest,
        };
        let mut tx = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut tx, &mutation, ReplayDecoration::Duplicate).await?
        {
            tx.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        leases::lock_writable(
            &mut tx,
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
        let contract = post_skip_contract(&mut tx, job_id, request.run_id).await?;
        if contract.is_none() {
            return Err(Error::conflict(
                "This run did not negotiate acquisition skips.",
            ));
        }
        let membership_ignore = request.stage == PostDeferRequestStage::Membership;
        if membership_ignore && contract != Some(2) {
            return Err(Error::conflict(
                "This run did not negotiate membership ignores.",
            ));
        }
        let post_id: i64 = sqlx::query_scalar(include_str!("../sql/compact/posts/posts_1.sql"))
            .bind(job_id)
            .bind(request.run_id)
            .bind(shortcode)
            .bind(membership_ignore)
            .fetch_optional(&mut *tx)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::conflict("Post is not eligible for an acquisition skip."))?;
        recover_unsubmitted_post(
            &mut tx,
            job_id,
            agent_id,
            request.run_id,
            request.fence_generation,
            post_id,
            UnsubmittedDisposition::Skip,
        )
        .await?;
        let active: bool = sqlx::query_scalar(include_str!(
            "../sql/compact/posts/acquisition_skip_active.sql"
        ))
        .bind(job_id)
        .bind(post_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
        if active {
            return Err(Error::lease(
                "acquisition_skip_pending",
                "Accepted photo work must settle before this post can be skipped.",
            ));
        }
        sqlx::query(include_str!("../sql/compact/posts/posts_2.sql"))
            .bind(request.stage.as_str())
            .bind(request.reason.as_str())
            .bind(job_id)
            .bind(post_id)
            .execute(&mut *tx)
            .await
            .map_err(super::database_error)?;
        record(&mut tx, AuditEvent { actor_type: "agent", actor_id: &agent_id.to_string(),
            action: "post.acquisition_skip", target_type: "job", target_id: Some(&job_id.to_string()),
            detail: json!({"run_id": request.run_id, "fence_generation": request.fence_generation,
                "post_id": post_id, "shortcode": shortcode, "stage": request.stage,
                "reason": request.reason, "attempts": request.attempts,
                "post_skip_contract": contract}) }).await?;
        let response = PostSkipResponse {
            post_id,
            shortcode: shortcode.to_owned(),
            state: PostSkipResponseState::AcquisitionSkipped,
            duplicate: false,
        };
        idempotency::store(&mut tx, &mutation, 200, &response).await?;
        tx.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }

    async fn seal_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSealRequest,
    ) -> Result<MutationReply<PostSealResponse>> {
        super::post_seal::seal(&self.pool, job_id, agent_id, request_id, shortcode, request).await
    }
    async fn inspect_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostInspectionRequest,
    ) -> Result<MutationReply<PostInspectionResponse>> {
        request.validate()?;
        let digest = post_digest("post.inspect", job_id, shortcode, request)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "post.inspect",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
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
        let row = sqlx::query(include_str!(
            "../sql/compact/posts/lock_inspectable_post.sql"
        ))
        .bind(request.run_id)
        .bind(job_id)
        .bind(shortcode)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(super::database_error)?
        .ok_or_else(|| Error::not_found("Post was not accepted by this scan generation."))?;
        let current: String = row.get("job_state");
        if !["discovered", "actionable"].contains(&current.as_str()) {
            return Err(Error::conflict("Post is already terminal for this job."));
        }
        let config = ValidatedConfiguration::new(row.get("resolved_config"))?;
        let instant = request.published_at_utc.utc();
        let date = config.publication_date(&instant)?;
        if let Some(prior) = row.get::<Option<String>, _>("prior_utc") {
            let prior = DateTime::parse_from_rfc3339(&prior)
                .map_err(|_| Error::conflict("Stored publication timestamp is invalid."))?
                .with_timezone(&Utc);
            if prior != instant {
                return Err(Error::conflict(
                    "Canonical post publication timestamp conflicts with history.",
                ));
            }
        }
        if let Some(prior) = row.get::<Option<String>, _>("prior_date")
            && NaiveDate::parse_from_str(&prior, "%Y-%m-%d")
                .map_err(|_| Error::conflict("Stored publication calendar date is invalid."))?
                != date
        {
            return Err(Error::conflict(
                "Post publication calendar date conflicts with history.",
            ));
        }
        let post_id: i64 = row.get("post_id");
        let (action, state) = if instant > row.get::<DateTime<Utc>, _>("scope_cutoff") {
            sqlx::query(include_str!("../sql/compact/posts/posts_3.sql"))
                .bind(instant)
                .bind(date)
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            ("outside_window".to_owned(), "outside_window".to_owned())
        } else if let Some(action) = row.get::<Option<String>, _>("date_action") {
            if row.get::<Option<DateTime<Utc>>, _>("published_at_utc") != Some(instant)
                || row.get::<Option<NaiveDate>, _>("publication_calendar_date") != Some(date)
            {
                return Err(Error::conflict(
                    "Post inspection conflicts with accepted history.",
                ));
            }
            (action, current)
        } else {
            let selected: i64 =
                sqlx::query_scalar(include_str!("../sql/compact/posts/posts_4.sql"))
                    .bind(job_id)
                    .bind(row.get::<i64, _>("scan_id"))
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            let action = if instant > row.get::<DateTime<Utc>, _>("scope_cutoff") {
                PostSelection::OutsideWindow
            } else if row.get::<&str, _>("discovery_disposition") == "missing_photo" {
                // The limit is for new posts.
                config.select_post(date, 0)
            } else {
                config.select_post(date, selected)
            };
            let state = match action {
                PostSelection::Process => "actionable",
                PostSelection::OutsideWindow => "outside_window",
                PostSelection::DeferredLimit => "deferred_limit",
            };
            sqlx::query(include_str!("../sql/compact/posts/posts_5.sql"))
                .bind(state)
                .bind(action.as_str())
                .bind(instant)
                .bind(date)
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            (action.as_str().to_owned(), state.to_owned())
        };
        sqlx::query(include_str!("../sql/compact/posts/posts_6.sql"))
            .bind(instant.to_rfc3339())
            .bind(date.format("%Y-%m-%d").to_string())
            .bind(config.as_value()["publication"]["calendar_timezone"].as_str())
            .bind(request.observed_at.utc().to_rfc3339())
            .bind(Utc::now().to_rfc3339())
            .bind(post_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = PostInspectionResponse {
            post_id,
            shortcode: shortcode.into(),
            date_action: action.parse()?,
            terminal_for_job: ["history_terminal", "outside_window", "deferred_limit"]
                .contains(&state.as_str()),
            duplicate: false,
        };
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn resume_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostResumeRequest,
    ) -> Result<MutationReply<PostResumeResponse>> {
        request.validate()?;
        let digest = post_digest("post.resume", job_id, shortcode, request)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "post.resume",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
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
        let state = sqlx::query(include_str!("../sql/compact/posts/posts_7.sql"))
            .bind(job_id)
            .bind(shortcode)
            .bind(request.run_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Post was not accepted by this scan generation."))?;
        let post_id: i64 = state.get("post_id");
        let mut job_state: String = state.get("job_state");
        let date_action: Option<String> = state.get("date_action");
        let post_skips = request.post_skips == Some(true);
        if post_skips && !post_skip_enabled(&mut transaction, job_id, request.run_id).await? {
            return Err(Error::conflict(
                "This run did not negotiate acquisition skips.",
            ));
        }
        if job_state == "acquisition_skipped" {
            if !post_skips {
                return Err(Error::conflict(
                    "This post requires acquisition skip support.",
                ));
            }
            if (state.get::<String, _>("membership_state") == "unresolved"
                || state.get::<String, _>("defer_stage") == "membership")
                && post_skip_contract(&mut transaction, job_id, request.run_id).await? != Some(2)
            {
                return Err(Error::conflict(
                    "This post requires membership ignore support.",
                ));
            }
            let response = PostResumeResponse {
                post_id,
                shortcode: shortcode.to_owned(),
                date_action: date_action.as_deref().unwrap_or("process").parse()?,
                terminal_for_job: true,
                carousel_complete: state.get("carousel_complete"),
                expected_assets: state
                    .get::<Option<i32>, _>("expected_assets")
                    .map(i64::from),
                slides: Vec::new(),
                ownership_skip_eligible: None,
                acquisition_skipped: Some(true),
                skip_stage: Some(state.get::<String, _>("defer_stage").parse()?),
                skip_reason: Some(state.get::<String, _>("defer_reason").parse()?),
                duplicate: false,
            };
            idempotency::store(&mut transaction, &mutation, 200, &response).await?;
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Fresh(response));
        }
        let source_complete: i32 = state.get("source_carousel_complete");
        let source_expected: Option<i32> = state.get("source_expected_assets");
        let job_complete: bool = state.get("carousel_complete");
        let job_expected: Option<i32> = state.get("expected_assets");
        if !matches!(source_complete, 0 | 1)
            || (source_complete == 1) != source_expected.is_some()
            || job_complete != job_expected.is_some()
            || [source_expected, job_expected]
                .into_iter()
                .flatten()
                .any(|count| !(1..=MAX_CAROUSEL_ASSETS as i32).contains(&count))
        {
            return Err(Error::conflict("Stored carousel closure is invalid."));
        }
        if source_expected.is_some() && job_expected.is_some() && source_expected != job_expected {
            return Err(Error::conflict("Stored carousel closure counts disagree."));
        }
        let reopened_expected =
            approved_count(&mut transaction, post_id, source_expected, job_expected).await?;
        let mut corrected = effective_first_video(&mut transaction, post_id).await?;
        let repaired = if date_action.as_deref() == Some("process")
            && ["actionable", "accepted"].contains(&job_state.as_str())
        {
            recover_unsubmitted_post(
                &mut transaction,
                job_id,
                agent_id,
                request.run_id,
                request.fence_generation,
                post_id,
                UnsubmittedDisposition::Resume,
            )
            .await?
        } else {
            false
        };
        if repaired && job_state == "accepted" {
            sqlx::query(include_str!("../sql/compact/posts/posts_8.sql"))
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            job_state = "actionable".into();
        }
        let resume_sql = concat!(
            "SELECT assets.id::bigint AS asset_id,assets.slide_index::bigint AS slide_index,assets.stable_key,assets.kind,assets.status AS asset_status,assets.catalog_file_instance_id,receipts.state AS receipt_state,",
            include_str!("../sql/compact/posts/committed_upload.sql"),
            include_str!("../sql/compact/posts/posts_9.sql")
        );
        let rows = sqlx::query(resume_sql)
            .bind(job_id)
            .bind(post_id)
            .fetch_all(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let mut slides = Vec::with_capacity(rows.len());
        for row in rows {
            let receipt: Option<String> = row.get("receipt_state");
            if let Some(proof) = corrected
                .as_ref()
                .filter(|proof| proof.asset_id == row.get::<i64, _>("asset_id"))
            {
                if receipt.is_some()
                    || row.get::<i64, _>("slide_index") != 1
                    || row.get::<&str, _>("kind") != "photo"
                    || row.get::<&str, _>("asset_status") != "saved"
                    || proof.stable_key != row.get::<&str, _>("stable_key")
                    || row.get::<Option<i64>, _>("catalog_file_instance_id")
                        != Some(proof.retained_file_instance_id)
                {
                    return Err(Error::conflict(
                        "Corrected video conflicts with current-job history.",
                    ));
                }
                slides.push(ResumeSlide {
                    slide_index: row.get("slide_index"),
                    stable_key: row.get("stable_key"),
                    kind: "video".parse()?,
                    state: ResumeSlideState::SkippedVideo,
                });
                corrected = None;
                continue;
            }
            let kind: String = row.get("kind");
            let asset: String = row.get("asset_status");
            if !["photo", "video"].contains(&kind.as_str()) {
                return Err(Error::conflict(
                    "Accepted carousel contains an unresolved media kind.",
                ));
            }
            let resumed = if kind == "video" && asset == "skipped_video" {
                "skipped_video"
            } else if let Some(receipt) = receipt.as_deref() {
                match receipt {
                    "retained" => "retained",
                    "filtered" => "filtered",
                    "publishing" if row.get::<bool, _>("upload_committed") => "publishing",
                    "publishing" => {
                        return Err(Error::lease(
                            "upload_recovery_pending",
                            "Uncommitted content must settle before this post can be reused.",
                        ));
                    }
                    "verifying_existing" => "processing",
                    _ => "redeclare",
                }
            } else {
                match asset.as_str() {
                    // The archive is right, whatever was recorded.
                    "saved" if row.get("photo_missing") => "redeclare",
                    "saved" => "retained",
                    "filtered" => "filtered",
                    _ => "redeclare",
                }
            };
            slides.push(ResumeSlide {
                slide_index: row.get("slide_index"),
                stable_key: row.get("stable_key"),
                kind: kind.parse()?,
                state: resumed.parse()?,
            });
        }
        if corrected.is_some() {
            return Err(Error::conflict(
                "Corrected video is absent from the canonical slide set.",
            ));
        }
        let accepted = job_complete
            && job_expected.map(i64::from) == Some(slides.len() as i64)
            && slides.iter().enumerate().all(|(index, slide)| {
                slide.slide_index == index as i64 + 1 && slide.state != ResumeSlideState::Redeclare
            });
        if date_action.as_deref() == Some("process")
            && ["actionable", "accepted"].contains(&job_state.as_str())
            && accepted
        {
            sqlx::query(include_str!("../sql/compact/posts/posts_10.sql"))
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        }
        let action = if job_state == "deferred_error" {
            "deferred_error"
        } else {
            date_action.as_deref().unwrap_or("process")
        };
        let expected = job_expected
            .or(source_expected)
            .or(reopened_expected)
            .map(i64::from);
        let ownership_skip_eligible = job_state == "discovered"
            && date_action.is_none()
            && slides.is_empty()
            && ownership_skip_enabled(&mut transaction, job_id, request.run_id).await?
            && lock_ownership_skip_candidate(&mut transaction, job_id, request.run_id, shortcode)
                .await?
                .is_some();
        let response = PostResumeResponse {
            post_id,
            shortcode: shortcode.into(),
            date_action: action.parse()?,
            terminal_for_job: accepted
                || [
                    "history_terminal",
                    "outside_window",
                    "deferred_limit",
                    "deferred_error",
                ]
                .contains(&job_state.as_str()),
            carousel_complete: expected.is_some(),
            expected_assets: expected,
            slides,
            ownership_skip_eligible: ownership_skip_eligible.then_some(true),
            acquisition_skipped: None,
            skip_stage: None,
            skip_reason: None,
            duplicate: false,
        };
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn defer_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostDeferRequest,
    ) -> Result<MutationReply<PostDeferResponse>> {
        request.validate()?;
        if (request.stage == PostDeferRequestStage::Ownership)
            != (request.reason == PostDeferRequestReason::OwnershipUnverified)
        {
            return Err(Error::invalid(
                "Ownership skip stage and reason must be paired.",
            ));
        }
        let digest = post_digest("post.defer", job_id, shortcode, request)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "post.defer",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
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
        if request.stage == PostDeferRequestStage::Ownership {
            let response =
                skip_unverified_post(&mut transaction, job_id, agent_id, shortcode, request)
                    .await?;
            idempotency::store(&mut transaction, &mutation, 200, &response).await?;
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Fresh(response));
        }
        let state = sqlx::query(include_str!("../sql/compact/posts/posts_11.sql"))
            .bind(job_id)
            .bind(shortcode)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Post was not accepted by this scan generation."))?;
        if !["discovered", "actionable"].contains(&state.get::<String, _>("job_state").as_str()) {
            return Err(Error::conflict(
                "Post cannot be deferred from its current job state.",
            ));
        }
        let post_id: i64 = state.get("post_id");
        sqlx::query(include_str!("../sql/compact/posts/posts_12.sql"))
            .bind(request.stage.as_str())
            .bind(request.reason.as_str())
            .bind(job_id)
            .bind(post_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = PostDeferResponse {
            post_id,
            shortcode: shortcode.into(),
            state: PostDeferResponseState::DeferredError,
            duplicate: false,
        };
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
}
async fn lock_ownership_skip_candidate(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
    shortcode: &str,
) -> Result<Option<i64>> {
    sqlx::query_scalar(concat!(
        include_str!("../sql/compact/posts/lock_ownership_skip_candidate.sql"),
        include_str!("../sql/compact/posts/ownership_skip_pristine.sql"),
        "FOR UPDATE OF states, posts"
    ))
    .bind(job_id)
    .bind(run_id)
    .bind(shortcode)
    .fetch_optional(connection)
    .await
    .map_err(super::database_error)
}

async fn skip_unverified_post(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    agent_id: Uuid,
    shortcode: &str,
    request: &PostDeferRequest,
) -> Result<PostDeferResponse> {
    if !ownership_skip_enabled(transaction, job_id, request.run_id).await? {
        return Err(Error::conflict(
            "This run did not negotiate ownership skips.",
        ));
    }
    let post_id = lock_ownership_skip_candidate(transaction, job_id, request.run_id, shortcode)
        .await?
        .ok_or_else(|| Error::conflict("The post is not eligible for an ownership skip."))?;
    sqlx::query(include_str!("../sql/compact/posts/posts_13.sql"))
        .bind(job_id)
        .bind(post_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &agent_id.to_string(),
            action: "post.ownership_skip",
            target_type: "job",
            target_id: Some(&job_id.to_string()),
            detail: json!({
                "run_id": request.run_id,
                "fence_generation": request.fence_generation,
                "post_id": post_id,
                "shortcode": shortcode,
                "reason": request.reason.as_str(),
            }),
        },
    )
    .await?;
    Ok(PostDeferResponse {
        post_id,
        shortcode: shortcode.into(),
        state: PostDeferResponseState::OwnershipSkipped,
        duplicate: false,
    })
}

pub(crate) fn post_digest<T: Serialize>(
    operation: &str,
    job_id: Uuid,
    shortcode: &str,
    request: &T,
) -> Result<Vec<u8>> {
    if shortcode.is_empty()
        || shortcode.len() > 64
        || !shortcode
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err(Error::invalid("Post shortcode is invalid."));
    }
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("Post request cannot be encoded."))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Post request must be an object."))?;
    object.insert("job_id".into(), json!(job_id));
    object.insert("shortcode".into(), json!(shortcode));
    canonical::request_digest(operation, &value)
}
