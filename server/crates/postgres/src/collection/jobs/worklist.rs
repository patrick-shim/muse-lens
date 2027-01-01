//! How far a job is, and which of its posts are left to open.
use super::JobRepository;
use crate::base::{calls::UnderLease, leases};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::refusals::Refusal,
    collection::visit::{Waiting, order},
    contracts::{Validate, jobs::*},
};
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};
use std::collections::HashMap;
use uuid::Uuid;

pub(super) async fn job_status(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
) -> Result<JobFinalStatusResponse> {
    let mut transaction = repository
        .pool
        .begin()
        .await
        .map_err(crate::database_error)?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let job = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_24.sql"))
        .bind(agent_id)
        .bind(job_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::JobUnknown,
                "Job does not exist for this client campaign.",
            )
        })?;
    let counts = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_25.sql"))
        .bind(job_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let state: String = job.get("state");
    let response = JobFinalStatusResponse {
        job_id,
        campaign_id: job.get("campaign_id"),
        state: state.parse()?,
        browser_sealed: job
            .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
            .is_some(),
        terminal: ["succeeded", "failed", "cancelled"].contains(&state.as_str()),
        processing: ProcessingCounts {
            pending: counts.get("pending"),
            succeeded: counts.get("succeeded"),
            filtered: counts.get("filtered"),
            failed: counts.get("failed"),
            total: counts.get("total"),
        },
    };
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(response)
}

/// The place of every post of the job in the order in which an app opens them. An app goes
/// through the places downwards once it reached the end of the list, and upwards before that,
/// and it refuses the whole answer for a place outside of 0 to 1000000.
async fn places(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    reached_end: bool,
) -> Result<HashMap<i64, i64>> {
    const LAST: i64 = 1_000_000;
    let began: DateTime<Utc> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_18.sql"))
            .bind(job_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    let rows = sqlx::query(include_str!("../../../sql/compact/jobs/waiting.sql"))
        .bind(job_id)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let posts: Vec<_> = rows
        .iter()
        .map(|row| Waiting {
            post_id: row.get("post_id"),
            post_code: row.get("shortcode"),
            position: row.get("discovery_position"),
            begun: row.get("begun"),
            reopened: row.get("reopened"),
            appeared_later: row.get("appeared_later"),
            failed: row.get("failed"),
        })
        .collect();
    let order = order(job_id, began, Utc::now(), &posts);
    Ok((0..)
        .zip(order)
        .map(|(rank, post)| {
            let rank = rank.min(LAST);
            (post, if reached_end { LAST - rank } else { rank })
        })
        .collect())
}

pub(super) async fn job_worklist(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &JobWorklistRequest,
) -> Result<JobWorklistResponse> {
    request.validate()?;
    let mut transaction = repository
        .pool
        .begin()
        .await
        .map_err(crate::database_error)?;
    leases::lock(&mut transaction, request.lease(job_id, agent_id), &[]).await?;
    let session = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_26.sql"))
        .bind(job_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::ListMissing,
                "A worklist requires accepted discovery.",
            )
        })?;
    if session.get::<Uuid, _>("run_id") != request.run_id
        || session
            .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
            .is_some()
    {
        return Err(Error::refused(
            Refusal::ListUnfinished,
            "A worklist requires this run's unsealed discovery.",
        ));
    }
    let post_skips = request.post_skips == Some(true);
    let acquisition_skipped: i64 =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_27.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    if !post_skips && acquisition_skipped != 0 {
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This worklist requires acquisition skip support.",
        ));
    }
    let ownership_skips = request.ownership_skips == Some(true);
    let counts = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_28.sql"))
        .bind(job_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let ownership_skipped: i64 = counts.get("ownership_skipped");
    if !ownership_skips && ownership_skipped != 0 {
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This worklist requires ownership skip support.",
        ));
    }
    if request.after_post_id > 0 {
        let valid: bool = sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_29.sql"))
            .bind(job_id)
            .bind(request.after_post_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if !valid {
            return Err(Error::refused(
                Refusal::ListChanged,
                "Worklist cursor does not belong to this job scope.",
            ));
        }
    }
    let rows: Vec<Value> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_30.sql"))
            .bind(job_id)
            .bind(request.after_post_id)
            .bind(request.limit + 1)
            .bind(ownership_skips)
            .bind(post_skips)
            .fetch_all(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    let more = rows.len() > request.limit as usize;
    let places = places(&mut transaction, job_id, session.get("reached_end")).await?;
    let posts: Vec<JobWorklistPost> = rows
        .into_iter()
        .take(request.limit as usize)
        .map(|v| {
            let mut post: JobWorklistPost = serde_json::from_value(v)
                .map_err(|_| Error::broken("Stored worklist membership is invalid."))?;
            post.discovery_position = *places
                .get(&post.post_id)
                .ok_or_else(|| Error::broken("A post of the worklist has no place in it."))?;
            Ok(post)
        })
        .collect::<Result<_>>()?;
    let cursor = if more {
        posts.last().map(|post| post.post_id)
    } else {
        None
    };
    let response = JobWorklistResponse {
        job_id,
        run_id: request.run_id,
        fence_generation: request.fence_generation,
        scope_total: counts.get("total"),
        coverage_closed: session.get("discovery_closed"),
        unresolved_count: counts.get("unresolved"),
        ownership_skipped_count: ownership_skips.then_some(ownership_skipped),
        acquisition_skipped_count: post_skips.then_some(acquisition_skipped),
        history_terminal_count: counts.get("history"),
        posts,
        next_after_post_id: cursor,
    };
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(response)
}
