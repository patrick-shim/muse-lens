//! Fenced date inspection, accepted-slide resume and honest per-post deferral.
use crate::{
    base::{
        audit::{AuditEvent, record},
        idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
        leases::{self, LeaseIdentity},
    },
    collection::post_requests::post_digest,
    photos::{
        carousel_kind_correction::effective_first_video,
        carousel_reopen_bound::approved_count,
        uploads::{UnsubmittedDisposition, recover_unsubmitted_post},
    },
};
use chrono::{DateTime, NaiveDate, Utc};
use muselens_core::{
    Error, Result,
    base::{
        limits::{LEFT_IN_VAIN, LEFT_IN_VAIN_HOURS},
        refusals::Refusal,
    },
    contracts::{Validate, discovery::*},
    photos::media::MAX_CAROUSEL_ASSETS,
    services::control::{MutationReply, Posts},
    setup::configuration::{PostSelection, ValidatedConfiguration},
};
use serde_json::json;
use sqlx::{Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

mod resume;

#[derive(Clone)]
pub struct PostRepository {
    pool: PgPool,
}
impl PostRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
/// How many new posts the job took so far.
async fn selected(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    scan_id: i64,
) -> Result<i64> {
    sqlx::query_scalar(include_str!("../../sql/compact/posts/posts_4.sql"))
        .bind(job_id)
        .bind(scan_id)
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)
}
/// Whether this run left a new post for later once too often.
async fn left_in_vain(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
    post_id: i64,
) -> Result<bool> {
    let enough: Option<bool> =
        sqlx::query_scalar(include_str!("../../sql/compact/posts/left_in_vain.sql"))
            .bind(run_id)
            .bind(post_id)
            .bind(job_id)
            .bind(LEFT_IN_VAIN)
            .bind(LEFT_IN_VAIN_HOURS)
            .fetch_one(connection)
            .await
            .map_err(crate::database_error)?;
    Ok(enough == Some(true))
}
/// A post that a job goes on without. The next checks decide when it is opened again.
struct AcquisitionSkip<'a> {
    job_id: Uuid,
    agent_id: Uuid,
    run_id: Uuid,
    fence_generation: i64,
    post_id: i64,
    shortcode: &'a str,
    stage: PostDeferRequestStage,
    reason: PostDeferRequestReason,
    attempts: i64,
}
impl AcquisitionSkip<'_> {
    /// False when photos of the post are still on their way. Then nothing of this may be kept.
    async fn save(&self, tx: &mut Transaction<'_, Postgres>) -> Result<bool> {
        recover_unsubmitted_post(
            tx,
            self.job_id,
            self.agent_id,
            self.run_id,
            self.fence_generation,
            self.post_id,
            UnsubmittedDisposition::Skip,
        )
        .await?;
        let active: bool = sqlx::query_scalar(include_str!(
            "../../sql/compact/posts/acquisition_skip_active.sql"
        ))
        .bind(self.job_id)
        .bind(self.post_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(crate::database_error)?;
        if active {
            return Ok(false);
        }
        sqlx::query(include_str!("../../sql/compact/posts/posts_2.sql"))
            .bind(self.stage.as_str())
            .bind(self.reason.as_str())
            .bind(self.job_id)
            .bind(self.post_id)
            .execute(&mut **tx)
            .await
            .map_err(crate::database_error)?;
        record(
            tx,
            AuditEvent {
                actor_type: "agent",
                actor_id: &self.agent_id.to_string(),
                action: "post.acquisition_skip",
                target_type: "job",
                target_id: Some(&self.job_id.to_string()),
                detail: json!({"run_id": self.run_id, "fence_generation": self.fence_generation,
                "post_id": self.post_id, "shortcode": self.shortcode, "stage": self.stage,
                "reason": self.reason, "attempts": self.attempts,
                "post_skip_contract": 2}),
            },
        )
        .await?;
        Ok(true)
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
        let mut tx = match leases::begin_writable(
            &self.pool,
            &mutation,
            ReplayDecoration::Duplicate,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
        )
        .await?
        {
            Mutation::Fresh(transaction) => transaction,
            Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
        };
        let membership_ignore = request.stage == PostDeferRequestStage::Membership;
        let post_id: i64 = sqlx::query_scalar(include_str!("../../sql/compact/posts/posts_1.sql"))
            .bind(job_id)
            .bind(request.run_id)
            .bind(shortcode)
            .bind(membership_ignore)
            .fetch_optional(&mut *tx)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PostClosed,
                    "Post is not eligible for an acquisition skip.",
                )
            })?;
        let skip = AcquisitionSkip {
            job_id,
            agent_id,
            run_id: request.run_id,
            fence_generation: request.fence_generation,
            post_id,
            shortcode,
            stage: request.stage,
            reason: request.reason,
            attempts: request.attempts,
        };
        if !skip.save(&mut tx).await? {
            return Err(Error::refused(
                Refusal::PostSettling,
                "Accepted photo work must settle before this post can be skipped.",
            ));
        }
        let response = PostSkipResponse {
            post_id,
            shortcode: shortcode.to_owned(),
            state: PostSkipResponseState::AcquisitionSkipped,
            duplicate: false,
        };
        idempotency::accept(tx, &mutation, response).await
    }

    async fn seal_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSealRequest,
    ) -> Result<MutationReply<PostSealResponse>> {
        crate::collection::post_seal::seal(
            &self.pool, job_id, agent_id, request_id, shortcode, request,
        )
        .await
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
        let mut transaction = match leases::begin_writable(
            &self.pool,
            &mutation,
            ReplayDecoration::Duplicate,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
        )
        .await?
        {
            Mutation::Fresh(transaction) => transaction,
            Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
        };
        let row = sqlx::query(include_str!(
            "../../sql/compact/posts/lock_inspectable_post.sql"
        ))
        .bind(request.run_id)
        .bind(job_id)
        .bind(shortcode)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PostUnlisted,
                "Post was not accepted by this scan generation.",
            )
        })?;
        let current: String = row.get("job_state");
        if !["discovered", "actionable"].contains(&current.as_str()) {
            return Err(Error::refused(
                Refusal::PostClosed,
                "Post is already terminal for this job.",
            ));
        }
        let config = ValidatedConfiguration::new(row.get("resolved_config"))?;
        let instant = request.published_at_utc.utc();
        let date = config.publication_date(&instant)?;
        if let Some(prior) = row.get::<Option<String>, _>("prior_utc") {
            let prior = DateTime::parse_from_rfc3339(&prior)
                .map_err(|_| Error::broken("Stored publication timestamp is invalid."))?
                .with_timezone(&Utc);
            if prior != instant {
                return Err(Error::refused(
                    Refusal::PostDateDiffers,
                    "Canonical post publication timestamp conflicts with history.",
                ));
            }
        }
        if let Some(prior) = row.get::<Option<String>, _>("prior_date")
            && NaiveDate::parse_from_str(&prior, "%Y-%m-%d")
                .map_err(|_| Error::broken("Stored publication calendar date is invalid."))?
                != date
        {
            return Err(Error::refused(
                Refusal::PostDateDiffers,
                "Post publication calendar date conflicts with history.",
            ));
        }
        let post_id: i64 = row.get("post_id");
        let (action, state) = if instant > row.get::<DateTime<Utc>, _>("scope_cutoff") {
            sqlx::query(include_str!("../../sql/compact/posts/posts_3.sql"))
                .bind(instant)
                .bind(date)
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
            ("outside_window".to_owned(), "outside_window".to_owned())
        } else if let Some(action) = row.get::<Option<String>, _>("date_action") {
            if row.get::<Option<DateTime<Utc>>, _>("published_at_utc") != Some(instant)
                || row.get::<Option<NaiveDate>, _>("publication_calendar_date") != Some(date)
            {
                return Err(Error::refused(
                    Refusal::PostDateDiffers,
                    "Post inspection conflicts with accepted history.",
                ));
            }
            (action, current)
        } else {
            let selected = selected(&mut transaction, job_id, row.get("scan_id")).await?;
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
            sqlx::query(include_str!("../../sql/compact/posts/posts_5.sql"))
                .bind(state)
                .bind(action.as_str())
                .bind(instant)
                .bind(date)
                .bind(job_id)
                .bind(post_id)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
            (action.as_str().to_owned(), state.to_owned())
        };
        sqlx::query(include_str!("../../sql/compact/posts/posts_6.sql"))
            .bind(instant.to_rfc3339())
            .bind(date.format("%Y-%m-%d").to_string())
            .bind(config.as_value()["publication"]["calendar_timezone"].as_str())
            .bind(request.observed_at.utc().to_rfc3339())
            .bind(Utc::now().to_rfc3339())
            .bind(post_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let response = PostInspectionResponse {
            post_id,
            shortcode: shortcode.into(),
            date_action: action.parse()?,
            terminal_for_job: ["history_terminal", "outside_window", "deferred_limit"]
                .contains(&state.as_str()),
            duplicate: false,
        };
        idempotency::accept(transaction, &mutation, response).await
    }
    async fn resume_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostResumeRequest,
    ) -> Result<MutationReply<PostResumeResponse>> {
        resume::resume(&self.pool, job_id, agent_id, request_id, shortcode, request).await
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
        let mut transaction = match leases::begin_writable(
            &self.pool,
            &mutation,
            ReplayDecoration::Duplicate,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
        )
        .await?
        {
            Mutation::Fresh(transaction) => transaction,
            Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
        };
        if request.stage == PostDeferRequestStage::Ownership {
            let response =
                skip_unverified_post(&mut transaction, job_id, agent_id, shortcode, request)
                    .await?;
            return idempotency::accept(transaction, &mutation, response).await;
        }
        let state = sqlx::query(include_str!("../../sql/compact/posts/posts_11.sql"))
            .bind(job_id)
            .bind(shortcode)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PostUnlisted,
                    "Post was not accepted by this scan generation.",
                )
            })?;
        if !["discovered", "actionable"].contains(&state.get::<String, _>("job_state").as_str()) {
            return Err(Error::refused(
                Refusal::PostClosed,
                "Post cannot be deferred from its current job state.",
            ));
        }
        let post_id: i64 = state.get("post_id");
        // The page showed a post of somebody else. It only waits, and what waits has no such reason.
        let (stage, reason) = match request.stage {
            PostDeferRequestStage::Membership => (
                PostDeferRequestStage::Navigation,
                PostDeferRequestReason::NavigationFailed,
            ),
            stage => (stage, request.reason),
        };
        sqlx::query(include_str!("../../sql/compact/posts/posts_12.sql"))
            .bind(stage.as_str())
            .bind(reason.as_str())
            .bind(job_id)
            .bind(post_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if left_in_vain(&mut transaction, job_id, request.run_id, post_id).await? {
            let skip = AcquisitionSkip {
                job_id,
                agent_id,
                run_id: request.run_id,
                fence_generation: request.fence_generation,
                post_id,
                shortcode,
                stage,
                reason,
                attempts: LEFT_IN_VAIN,
            };
            let mut attempt = transaction.begin().await.map_err(crate::database_error)?;
            // With photos of it still on their way it waits for one more run.
            if skip.save(&mut attempt).await? {
                attempt.commit().await.map_err(crate::database_error)?;
            } else {
                attempt.rollback().await.map_err(crate::database_error)?;
            }
        }
        // The app learns of the skip from the list when the job goes on.
        let response = PostDeferResponse {
            post_id,
            shortcode: shortcode.into(),
            state: PostDeferResponseState::DeferredError,
            duplicate: false,
        };
        idempotency::accept(transaction, &mutation, response).await
    }
}
async fn lock_ownership_skip_candidate(
    connection: &mut PgConnection,
    job_id: Uuid,
    run_id: Uuid,
    shortcode: &str,
) -> Result<Option<i64>> {
    sqlx::query_scalar(concat!(
        include_str!("../../sql/compact/posts/lock_ownership_skip_candidate.sql"),
        include_str!("../../sql/compact/posts/ownership_skip_pristine.sql"),
        "FOR UPDATE OF states, posts"
    ))
    .bind(job_id)
    .bind(run_id)
    .bind(shortcode)
    .fetch_optional(connection)
    .await
    .map_err(crate::database_error)
}

async fn skip_unverified_post(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    agent_id: Uuid,
    shortcode: &str,
    request: &PostDeferRequest,
) -> Result<PostDeferResponse> {
    let post_id = lock_ownership_skip_candidate(transaction, job_id, request.run_id, shortcode)
        .await?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PostClosed,
                "The post is not eligible for an ownership skip.",
            )
        })?;
    sqlx::query(include_str!("../../sql/compact/posts/posts_13.sql"))
        .bind(job_id)
        .bind(post_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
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
