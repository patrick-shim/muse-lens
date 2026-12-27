//! Typed upload declarations, reserved content and independently verified staging commits.
use super::{
    asset_declaration::declare_asset,
    audit::{AuditEvent, record},
    idempotency::{self, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
};
use chrono::Utc;
use scrapper_core::{
    Error, Result, canonical,
    contracts::{Validate, media::*},
    control::{MutationReply, UploadContentRequest, UploadReservation, Uploads},
    media::{AssetDescriptor, AssetKind, ByteIdentity},
    security::verify_constant_time,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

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
    let row = sqlx::query(include_str!("../sql/compact/uploads/uploads_01.sql"))
        .bind(job_id)
        .bind(agent_id)
        .bind(run_id)
        .bind(fence)
        .bind(upload_id)
        .fetch_optional(connection)
        .await
        .map_err(super::database_error)?;
    Ok(row.is_some_and(|row| row.get::<Option<bool>, _>("eligible") == Some(true)))
}

pub(crate) async fn recover_unsubmitted_post(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    agent_id: Uuid,
    run_id: Uuid,
    fence: i64,
    post_id: i64,
    disposition: UnsubmittedDisposition,
) -> Result<bool> {
    let rows = sqlx::query(include_str!("../sql/compact/uploads/uploads_02.sql"))
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    let mut repaired = false;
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
        let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_03.sql"))
            .bind(run_id)
            .bind(receipt_id)
            .execute(&mut **transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::conflict("Upload state changed before its update."));
        }
        if matches!(disposition, UnsubmittedDisposition::Skip) {
            sqlx::query(include_str!("../sql/compact/uploads/uploads_04.sql"))
                .bind(upload_id)
                .execute(&mut **transaction)
                .await
                .map_err(super::database_error)?;
        }
        record(transaction,AuditEvent { actor_type:"agent",actor_id:&agent_id.to_string(),
            action:"asset.unsubmitted_upload_recovered",target_type:"job",target_id:Some(&job_id.to_string()),
            detail:json!({"run_id":run_id,"fence_generation":fence,"previous_run_id":row.get::<Uuid,_>("run_id"),
                "receipt_id":receipt_id,"upload_id":upload_id,"post_id":post_id,
                "disposition":if matches!(disposition,UnsubmittedDisposition::Skip){"skip"}else{"resume"}}) }).await?;
        repaired = true;
    }
    Ok(repaired)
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
        request.validate()?;
        let mut request_document = serde_json::to_value(request)
            .map_err(|_| Error::invalid("The upload declaration cannot be encoded."))?;
        let object = request_document
            .as_object_mut()
            .ok_or_else(|| Error::invalid("The upload declaration must be an object."))?;
        object.remove("receipt_id");
        object.remove("report_id");
        object.insert("job_id".into(), json!(job_id));
        if let (Some(receipt), Some(report)) = (request.receipt_id, request.report_id) {
            object.insert("receipt_id".into(), json!(receipt));
            object.insert("report_id".into(), json!(report));
        }
        let digest = canonical::request_digest("upload.initialize", &request_document)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "upload.initialize",
            request_sha256: &digest,
        };
        let descriptor = descriptor(request)?;
        let descriptor_digest = canonical::sha256(&descriptor)?;
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Exact).await?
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
        let asset = declare_asset(
            &mut transaction,
            job_id,
            request.run_id,
            &descriptor,
            maximum_bytes,
        )
        .await?;
        let receipt = if descriptor.kind == AssetKind::Photo {
            let receipt = sqlx::query(include_str!("../sql/compact/uploads/uploads_05.sql"))
                .bind(request.receipt_id)
                .bind(request.report_id)
                .bind(job_id)
                .bind(asset.asset_id)
                .bind(agent_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?
                .ok_or_else(|| {
                    Error::conflict("Photo upload requires an accepted receipt and report.")
                })?;
            if !["awaiting_upload", "publishing", "retained", "filtered"]
                .contains(&receipt.get::<String, _>("state").as_str())
                || (receipt.get::<bool, _>("dedicated")
                    && receipt.get::<String, _>("state") == "awaiting_upload"
                    && receipt.get::<Uuid, _>("last_run_id") != request.run_id)
                || Some(receipt.get::<i64, _>("byte_size")) != request.declared_byte_size
                || receipt.get::<Value, _>("descriptor")["declared_content_type"].as_str()
                    != request.declared_content_type.as_deref()
            {
                return Err(Error::conflict(
                    "Receipt state or immutable byte declaration does not authorize this upload.",
                ));
            }
            Some(receipt)
        } else {
            None
        };
        let mut awaiting_content = false;
        let response = if descriptor.kind == AssetKind::Video {
            let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_06.sql"))
                .bind(request.observed_at.utc().to_rfc3339())
                .bind(asset.asset_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?
                .rows_affected();
            if changed != 1 {
                return Err(Error::conflict("Upload state changed before its update."));
            }
            UploadInitResponse {
                asset_id: asset.asset_id,
                upload_id: None,
                disposition: UploadInitResponseDisposition::VideoSkipped,
                upload_url: None,
                descriptor_sha256: descriptor_digest,
                max_bytes: asset.effective_maximum,
            }
        } else if receipt.as_ref().is_some_and(|row| {
            ["retained", "filtered"].contains(&row.get::<String, _>("state").as_str())
        }) {
            UploadInitResponse {
                asset_id: asset.asset_id,
                upload_id: None,
                disposition: UploadInitResponseDisposition::AlreadyTerminal,
                upload_url: None,
                descriptor_sha256: descriptor_digest,
                max_bytes: asset.effective_maximum,
            }
        } else {
            let old = sqlx::query(include_str!("../sql/compact/uploads/uploads_07.sql"))
                .bind(job_id)
                .bind(asset.asset_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            let mut initialized_upload = false;
            let mut upload = if let Some(row) = old {
                row
            } else {
                initialized_upload = true;
                let id = Uuid::new_v4();
                let key = format!("{}/{}.ready", &id.simple().to_string()[..2], id);
                sqlx::query(include_str!("../sql/compact/uploads/uploads_08.sql"))
                    .bind(id)
                    .bind(job_id)
                    .bind(request.run_id)
                    .bind(agent_id)
                    .bind(asset.profile_id)
                    .bind(asset.post_id)
                    .bind(asset.asset_id)
                    .bind(request.declared_byte_size)
                    .bind(&request.declared_content_type)
                    .bind(&descriptor_digest)
                    .bind(key)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?
            };
            let upload_id: Uuid = upload.get("id");
            sqlx::query(include_str!("../sql/compact/uploads/uploads_09.sql"))
                .bind(job_id)
                .bind(asset.asset_id)
                .bind(upload_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            let bound: Uuid =
                sqlx::query_scalar(include_str!("../sql/compact/uploads/uploads_10.sql"))
                    .bind(job_id)
                    .bind(asset.asset_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            if bound != upload_id {
                return Err(Error::conflict(
                    "Asset is already bound to different durable work.",
                ));
            }
            if initialized_upload {
                record(&mut transaction, AuditEvent { actor_type:"agent",actor_id:&agent_id.to_string(),
                    action:"asset.unsubmitted_upload_initialized",target_type:"job",target_id:Some(&job_id.to_string()),
                    detail:json!({"run_id":request.run_id,"fence_generation":request.fence_generation,
                        "receipt_id":request.receipt_id,"upload_id":upload_id,"post_id":asset.post_id,
                        "disposition":"resume"}) }).await?;
            }
            let same_descriptor = verify_constant_time(
                upload.get::<String, _>("descriptor_sha256").as_bytes(),
                descriptor_digest.as_bytes(),
            );
            let old_run: Uuid = upload.get("run_id");
            let state: String = upload.get("state");
            let unfinished =
                ["declared", "uploading", "error", "abandoned"].contains(&state.as_str());
            if !same_descriptor && old_run == request.run_id {
                return Err(Error::conflict(
                    "Upload descriptor conflicts within this fenced run.",
                ));
            }
            if !same_descriptor
                && !["staged", "processing", "publishing", "retained"].contains(&state.as_str())
                && !unfinished
            {
                return Err(Error::conflict(
                    "Upload is quarantined and requires explicit recovery.",
                ));
            }
            if unfinished
                && (!same_descriptor
                    || old_run != request.run_id
                    || ["error", "abandoned"].contains(&state.as_str()))
            {
                if !never_reserved(
                    &mut transaction,
                    job_id,
                    agent_id,
                    request.run_id,
                    request.fence_generation,
                    upload_id,
                )
                .await?
                {
                    return Err(Error::lease(
                        "upload_recovery_pending",
                        "An existing content reservation must settle before upload adoption.",
                    ));
                }
                record(&mut transaction, AuditEvent { actor_type:"agent",actor_id:&agent_id.to_string(),
                    action:"asset.unsubmitted_upload_adopted",target_type:"job",target_id:Some(&job_id.to_string()),
                    detail:json!({"run_id":request.run_id,"fence_generation":request.fence_generation,
                        "previous_run_id":old_run,"receipt_id":request.receipt_id,"upload_id":upload_id,
                        "post_id":asset.post_id,"disposition":"resume"}) }).await?;
                upload = sqlx::query(include_str!("../sql/compact/uploads/uploads_11.sql"))
                    .bind(request.run_id)
                    .bind(agent_id)
                    .bind(request.declared_byte_size)
                    .bind(&request.declared_content_type)
                    .bind(&descriptor_digest)
                    .bind(upload_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            }
            let state: String = upload.get("state");
            if state == "quarantined" {
                return Err(Error::conflict(
                    "A quarantined upload requires explicit recovery.",
                ));
            }
            let durable =
                ["staged", "processing", "publishing", "retained"].contains(&state.as_str());
            awaiting_content = state == "declared"
                && upload
                    .get::<Option<Uuid>, _>("content_request_id")
                    .is_none();
            UploadInitResponse {
                asset_id: asset.asset_id,
                upload_id: Some(upload_id),
                disposition: if durable {
                    UploadInitResponseDisposition::AlreadyStaged
                } else {
                    UploadInitResponseDisposition::UploadRequired
                },
                upload_url: if durable {
                    None
                } else {
                    Some(format!("/api/v1/uploads/{upload_id}/content"))
                },
                descriptor_sha256: descriptor_digest,
                max_bytes: asset.effective_maximum,
            }
        };
        if let (Some(receipt), Some(upload)) = (receipt, response.upload_id) {
            if receipt
                .get::<Option<Uuid>, _>("upload_id")
                .is_some_and(|old| old != upload)
            {
                return Err(Error::conflict(
                    "Receipt is already bound to another upload.",
                ));
            }
            let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_12.sql"))
                .bind(upload)
                .bind(if awaiting_content {
                    "awaiting_upload"
                } else {
                    "publishing"
                })
                .bind(request.run_id)
                .bind(receipt.get::<Uuid, _>("id"))
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?
                .rows_affected();
            if changed != 1 {
                return Err(Error::conflict("Upload state changed before its update."));
            }
        }
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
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
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Duplicate).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(UploadReservation::Replayed(replay));
        }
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
        let upload = sqlx::query(include_str!("../sql/compact/uploads/uploads_13.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Upload declaration does not exist."))?;
        if upload.get::<Uuid, _>("job_id") != request.job_id {
            return Err(Error::not_found(
                "Upload declaration does not exist in this job.",
            ));
        }
        if upload.get::<Uuid, _>("agent_id") != request.agent_id
            || upload.get::<Uuid, _>("run_id") != request.run_id
        {
            return Err(Error::conflict(
                "Upload declaration belongs to another client or fenced run.",
            ));
        }
        if !["declared", "uploading", "error", "abandoned"]
            .contains(&upload.get::<String, _>("state").as_str())
        {
            return Err(Error::conflict(
                "Upload content is not writable in its current state.",
            ));
        }
        let receipt = sqlx::query(include_str!("../sql/compact/uploads/uploads_14.sql"))
            .bind(request.upload_id)
            .bind(request.job_id)
            .bind(upload.get::<i64, _>("asset_id"))
            .bind(request.agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::conflict("Content requires an active accepted receipt."))?;
        if !["leased", "running"].contains(&upload.get::<String, _>("job_state").as_str())
            || !["awaiting_upload", "publishing"]
                .contains(&receipt.get::<String, _>("state").as_str())
            || receipt.get::<Option<Uuid>, _>("report_id").is_none()
            || receipt.get::<i64, _>("byte_size") != request.content_length
            || receipt.get::<String, _>("sha256") != request.client_sha256
        {
            return Err(Error::conflict(
                "Content reservation conflicts with the active accepted receipt.",
            ));
        }
        if upload.get::<i64, _>("declared_byte_size") != request.content_length {
            return Err(Error::conflict(
                "Content length conflicts with its declaration.",
            ));
        }
        let declared: String = upload.get("declared_content_type");
        if mime(&declared) != mime(&request.content_type) {
            return Err(Error::conflict(
                "Content type conflicts with its declaration.",
            ));
        }
        if let Some(id) = upload.get::<Option<Uuid>, _>("content_request_id")
            && (id != request.request_id
                || upload
                    .get::<Option<Vec<u8>>, _>("content_request_sha256")
                    .is_none_or(|old| !verify_constant_time(&old, &digest)))
        {
            return Err(Error::conflict(
                "Upload already has another content request.",
            ));
        }
        let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_15.sql"))
            .bind(request.run_id)
            .bind(receipt.get::<Uuid, _>("id"))
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::conflict("Upload state changed before its update."));
        }
        let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_16.sql"))
            .bind(request.request_id)
            .bind(digest)
            .bind(&request.client_sha256)
            .bind(request.upload_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::conflict("Upload state changed before its update."));
        }
        let result = UploadReservation::Pending {
            upload_id: request.upload_id,
            staging_object_key: upload.get("staging_object_key"),
            declared_byte_size: request.content_length,
        };
        transaction.commit().await.map_err(super::database_error)?;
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
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Duplicate).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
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
        let upload = sqlx::query(include_str!("../sql/compact/uploads/uploads_17.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Upload declaration does not exist."))?;
        if upload.get::<Uuid, _>("job_id") != request.job_id
            || upload.get::<Uuid, _>("agent_id") != request.agent_id
            || upload.get::<Uuid, _>("run_id") != request.run_id
            || upload.get::<Option<Uuid>, _>("content_request_id") != Some(request.request_id)
            || upload
                .get::<Option<Vec<u8>>, _>("content_request_sha256")
                .is_none_or(|old| !verify_constant_time(&old, &digest))
        {
            return Err(Error::conflict(
                "Upload content reservation is no longer current.",
            ));
        }
        if identity.byte_size != upload.get::<i64, _>("declared_byte_size") as u64
            || upload
                .get::<Option<String>, _>("client_sha256")
                .is_none_or(|old| !verify_constant_time(old.as_bytes(), identity.sha256.as_bytes()))
        {
            return Err(Error::conflict(
                "Durable staged bytes conflict with their declaration.",
            ));
        }
        let receipt = sqlx::query(include_str!("../sql/compact/uploads/uploads_18.sql"))
            .bind(request.upload_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| {
                Error::conflict("Staged content requires its accepted analysis receipt.")
            })?;
        if receipt.get::<i64, _>("byte_size") as u64 != identity.byte_size
            || receipt.get::<String, _>("sha256") != identity.sha256
            || receipt.get::<String, _>("sha512") != identity.sha512
            || receipt.get::<String, _>("blake3") != identity.blake3
            || receipt.get::<String, _>("state") != "publishing"
            || receipt.get::<Option<Uuid>, _>("report_id").is_none()
        {
            return Err(Error::conflict(
                "Server-verified bytes or receipt state conflict with accepted analysis.",
            ));
        }
        sqlx::query(include_str!("../sql/compact/uploads/uploads_19.sql"))
            .bind(Uuid::new_v4())
            .bind(receipt.get::<Uuid, _>("id"))
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(json!({"upload_id":request.upload_id,"verified_by":"server_stream"}))
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_20.sql"))
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(request.upload_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::conflict("Upload state changed before its update."));
        }
        let changed = sqlx::query(include_str!("../sql/compact/uploads/uploads_21.sql"))
            .bind(&request.content_type)
            .bind(identity.byte_size as i64)
            .bind(&identity.sha256)
            .bind(&identity.sha512)
            .bind(&identity.blake3)
            .bind(Utc::now().to_rfc3339())
            .bind(upload.get::<i64, _>("asset_id"))
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::conflict("Upload state changed before its update."));
        }
        sqlx::query(include_str!("../sql/compact/uploads/uploads_22.sql"))
            .bind(Uuid::new_v4())
            .bind(request.upload_id)
            .bind(request.job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = UploadContentResponse {
            upload_id: request.upload_id,
            state: UploadContentResponseState::Staged,
            byte_size: identity.byte_size as i64,
            sha256: identity.sha256.clone(),
            sha512: identity.sha512.clone(),
            blake3: identity.blake3.clone(),
            duplicate: false,
        };
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
}
fn descriptor(request: &UploadInitRequest) -> Result<AssetDescriptor> {
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("Upload declaration cannot be encoded."))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Upload declaration must be an object."))?;
    for field in [
        "run_id",
        "lease_token",
        "fence_generation",
        "receipt_id",
        "report_id",
    ] {
        object.remove(field);
    }
    serde_json::from_value::<AssetDescriptor>(value)
        .map_err(|_| Error::invalid("Upload descriptor violates its canonical contract."))?
        .normalized()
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
