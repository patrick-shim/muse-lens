//! Fenced date inspection, accepted-slide resume and honest per-post deferral.
use super::{
    audit::{AuditEvent, record},
    carousel_kind_correction::effective_first_video,
    carousel_reopen_bound::approved_count,
    idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
    jobs::{ownership_skip_enabled, post_skip_contract, post_skip_enabled},
    leases::{self, LeaseIdentity},
    uploads::{UnsubmittedDisposition, recover_unsubmitted_post},
};
use chrono::{DateTime, NaiveDate, Utc};
use muselens_core::{
    Error, Result, canonical,
    configuration::{PostSelection, ValidatedConfiguration},
    contracts::{Validate, discovery::*},
    control::{MutationReply, Posts},
    media::MAX_CAROUSEL_ASSETS,
    refusals::Refusal,
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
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
        let mut tx =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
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
            return Err(Error::refused(
                Refusal::SkipsNotAgreed,
                "This run did not negotiate acquisition skips.",
            ));
        }
        let membership_ignore = request.stage == PostDeferRequestStage::Membership;
        if membership_ignore && contract != Some(2) {
            return Err(Error::refused(
                Refusal::SkipsNotAgreed,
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
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PostClosed,
                    "Post is not eligible for an acquisition skip.",
                )
            })?;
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
            return Err(Error::refused(
                Refusal::PostSettling,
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
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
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
        let row = sqlx::query(include_str!(
            "../sql/compact/posts/lock_inspectable_post.sql"
        ))
        .bind(request.run_id)
        .bind(job_id)
        .bind(shortcode)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(super::database_error)?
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
                return Err(Error::refused(
                    Refusal::PostDateDiffers,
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
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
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
        if request.stage == PostDeferRequestStage::Ownership {
            let response =
                skip_unverified_post(&mut transaction, job_id, agent_id, shortcode, request)
                    .await?;
            return idempotency::accept(transaction, &mutation, response).await;
        }
        let state = sqlx::query(include_str!("../sql/compact/posts/posts_11.sql"))
            .bind(job_id)
            .bind(shortcode)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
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
        sqlx::query(include_str!("../sql/compact/posts/posts_12.sql"))
            .bind(stage.as_str())
            .bind(reason.as_str())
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
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This run did not negotiate ownership skips.",
        ));
    }
    let post_id = lock_ownership_skip_candidate(transaction, job_id, request.run_id, shortcode)
        .await?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PostClosed,
                "The post is not eligible for an ownership skip.",
            )
        })?;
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
