//! Typed upload declarations, reserved content and independently verified staging commits.
use crate::{
    base::{
        audit::{AuditEvent, record},
        idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
        leases::{self, LeaseIdentity},
    },
    photos::asset_declaration::declare_asset,
};
use chrono::Utc;
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal, security::verify_constant_time},
    contracts::{Validate, media::*},
    photos::media::{AssetDescriptor, AssetKind, ByteIdentity},
    services::control::{MutationReply, UploadContentRequest, UploadReservation, Uploads},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

mod initialize;

#[derive(Clone, Copy)]
pub(crate) enum UnsubmittedDisposition {
    Resume,
    Skip,
}

// The caller holds the writable current job/run lock. A reservation must commit
// before HTTP receive creates a filesystem writer, so declared + no reservation
// is a proof only when its original/safely adopted provenance is also intact.
pub(crate) async fn never_reserved(
    connection: &mut PgConnection,
    job_id: Uuid,
    agent_id: Uuid,
    run_id: Uuid,
    fence: i64,
    upload_id: Uuid,
) -> Result<bool> {
    let row = sqlx::query(include_str!("../../sql/compact/uploads/uploads_01.sql"))
        .bind(job_id)
        .bind(agent_id)
        .bind(run_id)
        .bind(fence)
        .bind(upload_id)
        .fetch_optional(connection)
        .await
        .map_err(crate::database_error)?;
    Ok(row.is_some_and(|row| row.get::<Option<bool>, _>("eligible") == Some(true)))
}

/// Ends an upload that was declared and never got a byte. Whether it was still such a one.
pub(crate) async fn close_unused(
    connection: &mut PgConnection,
    upload: Uuid,
    job_id: Uuid,
    asset_id: i64,
) -> Result<bool> {
    let closed = sqlx::query("UPDATE library.processing_tasks SET state='abandoned' WHERE kind='upload' AND id=$1 AND job_id=$2 AND asset_id=$3 AND state='declared' AND details->>'content_request_id' IS NULL AND started_at IS NULL AND details->>'staged_at' IS NULL AND details->>'byte_size' IS NULL")
        .bind(upload)
        .bind(job_id)
        .bind(asset_id)
        .execute(connection)
        .await
        .map_err(crate::database_error)?;
    Ok(closed.rows_affected() == 1)
}

/// This run goes on with an upload that was declared and never got a byte.
pub(crate) struct Adoption<'a> {
    pub job_id: Uuid,
    pub agent_id: Uuid,
    pub run_id: Uuid,
    pub fence_generation: i64,
    pub previous_run_id: Uuid,
    pub receipt_id: Option<Uuid>,
    pub post_id: i64,
    pub byte_size: Option<i64>,
    pub content_type: Option<&'a str>,
    pub descriptor_sha256: &'a str,
}
impl Adoption<'_> {
    pub(crate) async fn of(
        self,
        transaction: &mut Transaction<'_, Postgres>,
        upload_id: Uuid,
    ) -> Result<PgRow> {
        record(transaction, AuditEvent { actor_type:"agent",actor_id:&self.agent_id.to_string(),
            action:"asset.unsubmitted_upload_adopted",target_type:"job",target_id:Some(&self.job_id.to_string()),
            detail:json!({"run_id":self.run_id,"fence_generation":self.fence_generation,
                "previous_run_id":self.previous_run_id,"receipt_id":self.receipt_id,"upload_id":upload_id,
                "post_id":self.post_id,"disposition":"resume"}) }).await?;
        sqlx::query(include_str!("../../sql/compact/uploads/uploads_11.sql"))
            .bind(self.run_id)
            .bind(self.agent_id)
            .bind(self.byte_size)
            .bind(self.content_type)
            .bind(self.descriptor_sha256)
            .bind(upload_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(crate::database_error)
    }
}
/// The app or the server ended while a photo came in, and nobody can finish that request any
/// more: only the run that began it may, and a new one begins now. The photo is asked for again.
/// Bytes that arrived whole are already in the staging folder and are found there.
pub(crate) async fn forget_cut_off(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    let forgotten = sqlx::query(include_str!("../../sql/compact/uploads/forget_cut_off.sql"))
        .bind(job_id)
        .bind(run_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .rows_affected();
    if forgotten > 0 {
        tracing::info!(event="uploads_forgotten",trace_id=%job_id,photos=forgotten,stage="claim","Uploads that were cut off are asked for again");
    }
    Ok(())
}

pub(crate) async fn recover_unsubmitted_post(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    agent_id: Uuid,
    run_id: Uuid,
    fence: i64,
    post_id: i64,
    disposition: UnsubmittedDisposition,
) -> Result<()> {
    let rows = sqlx::query(include_str!("../../sql/compact/uploads/uploads_02.sql"))
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    for row in rows {
        let upload_id: Uuid = row.get("id");
        if matches!(disposition, UnsubmittedDisposition::Resume)
            && row.get::<String, _>("receipt_state") != "publishing"
        {
            continue;
        }
        if !never_reserved(transaction, job_id, agent_id, run_id, fence, upload_id).await? {
            continue;
        }
        let receipt_id: Uuid = row.get("receipt_id");
        let changed = sqlx::query(include_str!("../../sql/compact/uploads/uploads_03.sql"))
            .bind(run_id)
            .bind(receipt_id)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        if matches!(disposition, UnsubmittedDisposition::Skip) {
            sqlx::query(include_str!("../../sql/compact/uploads/uploads_04.sql"))
                .bind(upload_id)
                .execute(&mut **transaction)
                .await
                .map_err(crate::database_error)?;
        }
        record(transaction,AuditEvent { actor_type:"agent",actor_id:&agent_id.to_string(),
            action:"asset.unsubmitted_upload_recovered",target_type:"job",target_id:Some(&job_id.to_string()),
            detail:json!({"run_id":run_id,"fence_generation":fence,"previous_run_id":row.get::<Uuid,_>("run_id"),
                "receipt_id":receipt_id,"upload_id":upload_id,"post_id":post_id,
                "disposition":if matches!(disposition,UnsubmittedDisposition::Skip){"skip"}else{"resume"}}) }).await?;
    }
    Ok(())
}

#[derive(Clone)]
pub struct UploadRepository {
    pool: PgPool,
}
impl UploadRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl Uploads for UploadRepository {
    async fn initialize_upload(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &UploadInitRequest,
        maximum_bytes: i64,
    ) -> Result<MutationReply<UploadInitResponse>> {
        initialize::initialize(
            &self.pool,
            job_id,
            agent_id,
            request_id,
            request,
            maximum_bytes,
        )
        .await
    }
    async fn reserve_content(&self, request: &UploadContentRequest) -> Result<UploadReservation> {
        validate_content(request)?;
        let digest = content_digest(request)?;
        let mutation = MutationIdentity {
            agent_id: request.agent_id,
            request_id: request.request_id,
            operation: "upload.content",
            request_sha256: &digest,
        };
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(UploadReservation::Replayed(replay)),
            };
        leases::lock_writable(
            &mut transaction,
            LeaseIdentity {
                job_id: request.job_id,
                agent_id: request.agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        let upload = sqlx::query(include_str!("../../sql/compact/uploads/uploads_13.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(Refusal::PhotoUnknown, "Upload declaration does not exist.")
            })?;
        if upload.get::<Uuid, _>("job_id") != request.job_id {
            return Err(Error::refused(
                Refusal::PhotoUnknown,
                "Upload declaration does not exist in this job.",
            ));
        }
        if upload.get::<Uuid, _>("agent_id") != request.agent_id
            || upload.get::<Uuid, _>("run_id") != request.run_id
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Upload declaration belongs to another client or fenced run.",
            ));
        }
        if !["declared", "uploading", "error", "abandoned"]
            .contains(&upload.get::<String, _>("state").as_str())
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Upload content is not writable in its current state.",
            ));
        }
        let receipt = sqlx::query(include_str!("../../sql/compact/uploads/uploads_14.sql"))
            .bind(request.upload_id)
            .bind(request.job_id)
            .bind(upload.get::<i64, _>("asset_id"))
            .bind(request.agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PhotoBytesDiffer,
                    "Content requires an active accepted receipt.",
                )
            })?;
        if !["leased", "running"].contains(&upload.get::<String, _>("job_state").as_str())
            || !["awaiting_upload", "publishing"]
                .contains(&receipt.get::<String, _>("state").as_str())
            || receipt.get::<Option<Uuid>, _>("report_id").is_none()
            || receipt.get::<i64, _>("byte_size") != request.content_length
            || receipt.get::<String, _>("sha256") != request.client_sha256
        {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Content reservation conflicts with the active accepted receipt.",
            ));
        }
        if upload.get::<i64, _>("declared_byte_size") != request.content_length {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Content length conflicts with its declaration.",
            ));
        }
        let declared: String = upload.get("declared_content_type");
        if mime(&declared) != mime(&request.content_type) {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Content type conflicts with its declaration.",
            ));
        }
        if let Some(id) = upload.get::<Option<Uuid>, _>("content_request_id")
            && (id != request.request_id
                || upload
                    .get::<Option<Vec<u8>>, _>("content_request_sha256")
                    .is_none_or(|old| !verify_constant_time(&old, &digest)))
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Upload already has another content request.",
            ));
        }
        let changed = sqlx::query(include_str!("../../sql/compact/uploads/uploads_15.sql"))
            .bind(request.run_id)
            .bind(receipt.get::<Uuid, _>("id"))
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        let changed = sqlx::query(include_str!("../../sql/compact/uploads/uploads_16.sql"))
            .bind(request.request_id)
            .bind(digest)
            .bind(&request.client_sha256)
            .bind(request.upload_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        let result = UploadReservation::Pending {
            upload_id: request.upload_id,
            staging_object_key: upload.get("staging_object_key"),
            declared_byte_size: request.content_length,
        };
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(result)
    }
    async fn commit_staged(
        &self,
        request: &UploadContentRequest,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<UploadContentResponse>> {
        validate_content(request)?;
        identity.validate()?;
        let digest = content_digest(request)?;
        let mutation = MutationIdentity {
            agent_id: request.agent_id,
            request_id: request.request_id,
            operation: "upload.content",
            request_sha256: &digest,
        };
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Duplicate).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
        // A stream can outlive its reservation. Recheck the job/run before locking
        // upload/receipt rows so cancellation, release and expiry fence its commit.
        leases::lock_writable(
            &mut transaction,
            LeaseIdentity {
                job_id: request.job_id,
                agent_id: request.agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        let upload = sqlx::query(include_str!("../../sql/compact/uploads/uploads_17.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(Refusal::PhotoUnknown, "Upload declaration does not exist.")
            })?;
        if upload.get::<Uuid, _>("job_id") != request.job_id
            || upload.get::<Uuid, _>("agent_id") != request.agent_id
            || upload.get::<Uuid, _>("run_id") != request.run_id
            || upload.get::<Option<Uuid>, _>("content_request_id") != Some(request.request_id)
            || upload
                .get::<Option<Vec<u8>>, _>("content_request_sha256")
                .is_none_or(|old| !verify_constant_time(&old, &digest))
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Upload content reservation is no longer current.",
            ));
        }
        if identity.byte_size != upload.get::<i64, _>("declared_byte_size") as u64
            || upload
                .get::<Option<String>, _>("client_sha256")
                .is_none_or(|old| !verify_constant_time(old.as_bytes(), identity.sha256.as_bytes()))
        {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Durable staged bytes conflict with their declaration.",
            ));
        }
        let receipt = sqlx::query(include_str!("../../sql/compact/uploads/uploads_18.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PhotoBytesDiffer,
                    "Staged content requires its accepted analysis receipt.",
                )
            })?;
        if receipt.get::<i64, _>("byte_size") as u64 != identity.byte_size
            || receipt.get::<String, _>("sha256") != identity.sha256
            || receipt.get::<String, _>("sha512") != identity.sha512
            || receipt.get::<String, _>("blake3") != identity.blake3
            || receipt.get::<String, _>("state") != "publishing"
            || receipt.get::<Option<Uuid>, _>("report_id").is_none()
        {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Server-verified bytes or receipt state conflict with accepted analysis.",
            ));
        }
        sqlx::query(include_str!("../../sql/compact/uploads/uploads_19.sql"))
            .bind(Uuid::new_v4())
            .bind(receipt.get::<Uuid, _>("id"))
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(json!({"upload_id":request.upload_id,"verified_by":"server_stream"}))
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let changed = sqlx::query(include_str!("../../sql/compact/uploads/uploads_20.sql"))
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(request.upload_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        let changed = sqlx::query(include_str!("../../sql/compact/uploads/uploads_21.sql"))
            .bind(&request.content_type)
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(Utc::now().to_rfc3339())
            .bind(upload.get::<i64, _>("asset_id"))
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        sqlx::query(include_str!("../../sql/compact/uploads/uploads_22.sql"))
            .bind(Uuid::new_v4())
            .bind(request.upload_id)
            .bind(request.job_id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        crate::base::bell::ring(&mut transaction).await?;
        let response = UploadContentResponse {
            upload_id: request.upload_id,
            state: UploadContentResponseState::Staged,
            byte_size: identity.byte_size as i64,
            sha256: identity.sha256.clone(),
            sha512: identity.sha512.clone(),
            blake3: identity.blake3.clone(),
            duplicate: false,
        };
        idempotency::accept(transaction, &mutation, response).await
    }
}
fn mime(value: &str) -> String {
    value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}
fn content_digest(request: &UploadContentRequest) -> Result<Vec<u8>> {
    canonical::request_digest(
        "upload.content",
        &json!({"upload_id":request.upload_id,"job_id":request.job_id,"run_id":request.run_id,"content_length":request.content_length,"content_type":request.content_type,"client_sha256":request.client_sha256}),
    )
}
fn validate_content(request: &UploadContentRequest) -> Result<()> {
    if request.fence_generation <= 0
        || !(1..=52_428_800).contains(&request.content_length)
        || request.client_sha256.len() != 64
        || !request
            .client_sha256
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        || request.content_type.is_empty()
        || request.content_type.len() > 256
    {
        return Err(Error::invalid(
            "Upload content identity or bounds are invalid.",
        ));
    }
    Ok(())
}
