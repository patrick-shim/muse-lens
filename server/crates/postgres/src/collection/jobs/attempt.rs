//! What an app tells about the attempt it holds: alive, events, done, failed or let go. Each
//! looks for an earlier answer first, and changes nothing once the lease went to another one.
use super::JobRepository;
use crate::{
    base::{
        audit::record_job,
        calls::job_call,
        expiry::interrupt_scan,
        idempotency::{Mutation, ReplayDecoration},
        leases,
    },
    collection::discovery,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    contracts::{Validate, jobs::*},
    services::control::MutationReply,
};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

pub(super) async fn heartbeat_job(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &JobHeartbeatRequest,
    request_id: Uuid,
) -> Result<MutationReply<JobHeartbeatResponse>> {
    request.validate()?;
    let call = job_call("job.heartbeat", (job_id, agent_id, request_id), request)?;
    let mut transaction = match call.open(&repository.pool, ReplayDecoration::Exact).await? {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    let lease = leases::lock(&mut transaction, call.lease, &[]).await?;
    let expiry: DateTime<Utc> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_31.sql"))
            .bind(&request.progress)
            .bind(repository.lease_seconds as f64)
            .bind(request.run_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_32.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_33.sql"))
        .bind(agent_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let response = JobHeartbeatResponse {
        lease_expires_at: expiry.into(),
        cancel_requested: lease.cancel_requested,
    };
    call.accept(transaction, response).await
}

pub(super) async fn complete_job(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &JobCompleteRequest,
    request_id: Uuid,
) -> Result<MutationReply<JobStatusResponse>> {
    request.validate()?;
    let call = job_call("job.browser_seal", (job_id, agent_id, request_id), request)?;
    let mut transaction = match call.open(&repository.pool, ReplayDecoration::Exact).await? {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    let lease = leases::lock_writable(&mut transaction, call.lease, &["succeeded"]).await?;
    if lease.state == "succeeded" {
        transaction.commit().await.map_err(crate::database_error)?;
        return Ok(MutationReply::Fresh(JobStatusResponse {
            status: "processing".into(),
        }));
    }
    let session = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_34.sql"))
        .bind(job_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PostsUnfinished,
                "Final discovery has not been accepted.",
            )
        })?;
    let list_left = request.list_left == Some(true) && !session.get::<bool, _>("discovery_closed");
    // A full rescan is for the whole list. What a list for new posts did not come to is only
    // found while the same job looks for it.
    if session.get::<Uuid, _>("run_id") != request.run_id
        || !(session.get::<bool, _>("discovery_closed")
            || list_left
                && session.get::<Option<String>, _>("mode").as_deref() == Some("bootstrap"))
    {
        return Err(Error::refused(
            Refusal::PostsUnfinished,
            "Final discovery has not been accepted.",
        ));
    }
    let scan: i64 = session.get("scan_id");
    let unclassified: i64 =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_35.sql"))
            .bind(job_id)
            .bind(scan)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    if unclassified != 0 {
        return Err(Error::refused(
            Refusal::PostsUnfinished,
            "Discovery classification is incomplete.",
        ));
    }
    crate::collection::posts::leave_the_rest(&mut transaction, job_id, request.run_id, scan)
        .await?;
    sqlx::query(include_str!("../../../sql/compact/jobs/leave_failed.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/give_up_again.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let open: i64 = sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_36.sql"))
        .bind(job_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    if open != 0 {
        return Err(Error::refused(
            Refusal::PostsUnfinished,
            &format!("{open} discovered posts are not sealed."),
        ));
    }
    let unacknowledged: i64 =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_37.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    let unresolved: i64 = sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_38.sql"))
        .bind(job_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    if unacknowledged != 0 || unresolved != 0 {
        return Err(Error::refused(
            Refusal::PostsUnfinished,
            &format!("{unacknowledged} photo uploads and {unresolved} receipts remain unresolved."),
        ));
    }
    discovery::restore_retained_scan(&mut transaction, scan).await?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_39.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_40.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_41.sql"))
        .bind(&request.summary)
        .bind(request.run_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_42.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    crate::base::bell::ring(&mut transaction).await?;
    record_job(
        &mut transaction,
        agent_id,
        "job.complete",
        job_id,
        if list_left {
            json!({"run_id":request.run_id,"list_left":true})
        } else {
            json!({"run_id":request.run_id})
        },
    )
    .await?;
    let response = JobStatusResponse {
        status: "processing".into(),
    };
    call.accept(transaction, response).await
}

pub(super) async fn fail_job(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &JobFailRequest,
    request_id: Uuid,
) -> Result<MutationReply<JobStatusResponse>> {
    request.validate()?;
    let error_type =
        muselens_core::base::security::redact_storage_diagnostic(&request.error_type, 128);
    let error_message =
        muselens_core::base::security::redact_storage_diagnostic(&request.error_message, 4000);
    let call = job_call("job.fail", (job_id, agent_id, request_id), request)?;
    let mut transaction = match call.open(&repository.pool, ReplayDecoration::Exact).await? {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    let lease = leases::lock(&mut transaction, call.lease, &["failed"]).await?;
    if lease.state == "failed" {
        transaction.commit().await.map_err(crate::database_error)?;
        return Ok(MutationReply::Fresh(JobStatusResponse {
            status: "failed".into(),
        }));
    }
    interrupt_scan(
        &mut transaction,
        job_id,
        request.run_id,
        request.fence_generation,
        &error_type,
        &error_message,
    )
    .await?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_43.sql"))
        .bind(&error_type)
        .bind(&error_message)
        .bind(request.run_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let next = if lease.cancel_requested {
        "cancelled"
    } else if request.retryable {
        "queued"
    } else {
        "failed"
    };
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_44.sql"))
        .bind(next)
        .bind(&error_type)
        .bind(&error_message)
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    record_job(
        &mut transaction,
        agent_id,
        "job.fail",
        job_id,
        json!({"retryable":request.retryable,"error_type":error_type}),
    )
    .await?;
    let response = JobStatusResponse {
        status: next.into(),
    };
    call.accept(transaction, response).await
}

pub(super) async fn release_job(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &JobReleaseRequest,
    request_id: Uuid,
) -> Result<MutationReply<JobStatusResponse>> {
    request.validate()?;
    let reason = muselens_core::base::security::redact_storage_diagnostic(&request.reason, 4000);
    let call = job_call("job.release", (job_id, agent_id, request_id), request)?;
    let mut transaction = match call.open(&repository.pool, ReplayDecoration::Exact).await? {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    let lease = leases::lock(&mut transaction, call.lease, &["released"]).await?;
    if lease.state == "released" {
        transaction.commit().await.map_err(crate::database_error)?;
        return Ok(MutationReply::Fresh(JobStatusResponse {
            status: "released".into(),
        }));
    }
    interrupt_scan(
        &mut transaction,
        job_id,
        request.run_id,
        request.fence_generation,
        "Released",
        &reason,
    )
    .await?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_45.sql"))
        .bind(&reason)
        .bind(request.run_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let next = if lease.cancel_requested {
        "cancelled"
    } else {
        "queued"
    };
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_46.sql"))
        .bind(next)
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    record_job(&mut transaction, agent_id, "job.release", job_id, json!({})).await?;
    let response = JobStatusResponse {
        status: next.into(),
    };
    call.accept(transaction, response).await
}

pub(super) async fn ingest_events(
    repository: &JobRepository,
    job_id: Uuid,
    agent_id: Uuid,
    request: &EventBatchRequest,
) -> Result<MutationReply<EventBatchResponse>> {
    request.validate()?;
    let call = job_call(
        "job.events",
        (job_id, agent_id, request.request_id),
        request,
    )?;
    let mut transaction = match call
        .begin(&repository.pool, ReplayDecoration::Duplicate)
        .await?
    {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    for event in &request.events {
        crate::base::json_evidence::validate_size(transaction.as_mut(), &event.payload).await?;
    }
    let mut current: i64 =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_47.sql"))
            .bind(request.run_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    for event in &request.events {
        let payload_hash = canonical::sha256(&event.payload)?;
        if let Some(old) = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_48.sql"))
            .bind(event.event_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            && (old.get::<Uuid, _>("run_id") != request.run_id
                || old.get::<i64, _>("sequence") != event.sequence
                || old.get::<String, _>("event_type") != event.event_type
                || old.get::<String, _>("payload_sha256") != payload_hash)
        {
            return Err(Error::refused(
                Refusal::NoteOutOfOrder,
                "Event identity conflicts with accepted history.",
            ));
        }
        if let Some(old) = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_49.sql"))
            .bind(request.run_id)
            .bind(event.sequence)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
        {
            if old.get::<Uuid, _>("event_id") != event.event_id
                || old.get::<String, _>("event_type") != event.event_type
                || old.get::<String, _>("payload_sha256") != payload_hash
            {
                return Err(Error::refused(
                    Refusal::NoteOutOfOrder,
                    "Event sequence conflicts with accepted history.",
                ));
            }
            current = current.max(event.sequence);
            continue;
        }
        if event.sequence != current + 1 {
            return Err(Error::refused(
                Refusal::NoteOutOfOrder,
                "Events must extend accepted sequence contiguously.",
            ));
        }
        sqlx::query(include_str!("../../../sql/compact/jobs/jobs_50.sql"))
            .bind(request.run_id)
            .bind(event.sequence)
            .bind(event.event_id)
            .bind(&event.event_type)
            .bind(&event.payload)
            .bind(payload_hash)
            .bind(event.occurred_at.utc())
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        current = event.sequence;
    }
    let response = EventBatchResponse {
        accepted_through: request
            .events
            .last()
            .ok_or_else(|| Error::invalid("An event batch must not be empty."))?
            .sequence,
        duplicate: false,
    };
    call.accept(transaction, response).await
}
