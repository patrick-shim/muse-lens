//! Immutable client-analysis reports and fenced receipt transitions.
#[path = "compact/analysis_receipts.rs"]
mod compact;
use super::{
    asset_declaration::declare_asset,
    asset_history::{HistoryContext, HistoryPublication, commit_asset_history},
    idempotency::{self, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
};
use chrono::{DateTime, SecondsFormat, Utc};
use scrapper_core::{
    Error, Result, canonical,
    configuration::ValidatedConfiguration,
    contracts::{
        Validate,
        media::{
            CaptionClaimRequest, CaptionClaimResponse, CaptionCompleteRequest,
            CaptionCompleteResponse,
        },
    },
    control::{AnalysisReceipts, MutationReply},
    media::{
        AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, CLIENT_EXECUTION, DetectionProvenance,
        ProcessingReport, ReceiptState, detection_document,
    },
    processing::{LeaseContext, ReceiptFacts, plan_analysis, plan_preflight},
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

#[derive(Clone)]
pub struct AnalysisReceiptRepository {
    pool: PgPool,
    maximum_bytes: i64,
}
impl AnalysisReceiptRepository {
    pub fn new(pool: PgPool, maximum_bytes: i64) -> Self {
        Self {
            pool,
            maximum_bytes,
        }
    }
}

async fn caption_file(
    tx: &mut Transaction<'_, Postgres>,
    agent: Uuid,
    receipt: Uuid,
    version: i64,
    identity: Option<&ByteIdentity>,
) -> Result<i64> {
    let standalone: bool = sqlx::query_scalar(compact::STANDALONE)
        .fetch_one(&mut **tx)
        .await
        .map_err(super::database_error)?;
    if !standalone {
        return Err(Error::conflict("Captions require the standalone database."));
    }
    let row = sqlx::query(include_str!(
        "../sql/compact/asset_history/caption_file.sql"
    ))
    .bind(receipt)
    .bind(agent)
    .bind(version)
    .fetch_optional(&mut **tx)
    .await
    .map_err(super::database_error)?
    .ok_or_else(|| Error::not_found("Verified receipt unavailable."))?;
    if let Some(bytes) = identity {
        bytes.validate()?;
        if row.get::<i64, _>("byte_size") != bytes.byte_size as i64
            || row.get::<String, _>("sha256") != bytes.sha256
            || row.get::<String, _>("sha512") != bytes.sha512
            || row.get::<String, _>("blake3") != bytes.blake3
        {
            return Err(Error::conflict(
                "Original bytes do not match the verified receipt.",
            ));
        }
    }
    Ok(row.get("id"))
}
#[async_trait::async_trait]
impl AnalysisReceipts for AnalysisReceiptRepository {
    async fn caption_sources(
        &self,
        agent: Uuid,
        archive: Uuid,
        after: i64,
    ) -> Result<Vec<scrapper_core::control::CaptionSource>> {
        if after < 0 || archive.is_nil() {
            return Err(Error::invalid("Invalid archive or version cursor."));
        }
        let standalone: bool = sqlx::query_scalar(compact::STANDALONE)
            .fetch_one(&self.pool)
            .await
            .map_err(super::database_error)?;
        if !standalone {
            return Err(Error::conflict("Captions require the standalone database."));
        }
        let rows = sqlx::query(include_str!(
            "../sql/compact/asset_history/caption_sources.sql"
        ))
        .bind(agent)
        .bind(after)
        .bind(archive)
        .fetch_all(&self.pool)
        .await
        .map_err(super::database_error)?;
        rows.iter()
            .map(|row| {
                let relative_path: String = row.get("relative_path");
                scrapper_core::archive_path::ArchivePath::stored(archive, &relative_path)?;
                Ok(scrapper_core::control::CaptionSource {
                    relative_path,
                    receipt: snapshot(row)?,
                })
            })
            .collect()
    }
    async fn claim_caption(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        payload: &CaptionClaimRequest,
    ) -> Result<MutationReply<CaptionClaimResponse>> {
        payload.validate()?;
        let operation = "caption.claim";
        let digest = canonical::request_digest(operation, payload)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation,
            request_sha256: &digest,
        };
        let mut tx = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut tx, &mutation, ReplayDecoration::Replayed).await?
        {
            tx.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let file = caption_file(
            &mut tx,
            agent_id,
            payload.receipt_id,
            payload.version_id,
            Some(&payload.identity),
        )
        .await?;
        let attempt: Option<Uuid> =
            sqlx::query_scalar("SELECT library.claim_caption($1,$2,$3,$4,$5)")
                .bind(file)
                .bind(agent_id)
                .bind(&payload.provider)
                .bind(&payload.model)
                .bind(&payload.prompt_revision)
                .fetch_one(&mut *tx)
                .await
                .map_err(super::database_error)?;
        let existing_caption_id = if attempt.is_none() {
            sqlx::query_scalar("SELECT current_caption_id FROM library.photos WHERE id=$1 AND current_caption_id IS NOT NULL")
                .bind(file).fetch_optional(&mut *tx).await.map_err(super::database_error)?
        } else {
            None
        };
        let out = CaptionClaimResponse {
            existing_caption_id,
            attempt,
            replayed: false,
        };
        out.validate()?;
        idempotency::store(&mut tx, &mutation, 200, &out).await?;
        tx.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(out))
    }
    async fn complete_caption(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        payload: &CaptionCompleteRequest,
    ) -> Result<MutationReply<CaptionCompleteResponse>> {
        payload.validate()?;
        let operation = "caption.complete";
        let digest = canonical::request_digest(operation, payload)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation,
            request_sha256: &digest,
        };
        let mut tx = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) = idempotency::load(&mut tx, &mutation, ReplayDecoration::Exact).await?
        {
            tx.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let file = caption_file(
            &mut tx,
            agent_id,
            payload.receipt_id,
            payload.version_id,
            None,
        )
        .await?;
        let caption_id =
            sqlx::query_scalar::<_, Option<i64>>("SELECT library.complete_caption($1,$2,$3,$4)")
                .bind(file)
                .bind(agent_id)
                .bind(payload.attempt)
                .bind(&payload.caption)
                .fetch_one(&mut *tx)
                .await
                .map_err(super::database_error)?
                .ok_or_else(|| Error::conflict("Caption attempt is unavailable."))?;
        let out = CaptionCompleteResponse { caption_id };
        out.validate()?;
        idempotency::store(&mut tx, &mutation, 200, &out).await?;
        tx.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(out))
    }

    async fn preflight(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        descriptor: &AssetDescriptor,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<AssetReceiptSnapshot>> {
        let descriptor = descriptor.clone().normalized()?;
        let state = plan_preflight(&descriptor, identity)?;
        let mut request = context.request_identity();
        request["contract_version"] = json!(1);
        request["descriptor"] = serde_json::to_value(&descriptor)
            .map_err(|_| Error::invalid("Descriptor cannot be encoded."))?;
        request["byte_identity"] = serde_json::to_value(identity)
            .map_err(|_| Error::invalid("Byte identity cannot be encoded."))?;
        let digest = canonical::request_digest("asset.preflight", &request)?;
        let mutation = MutationIdentity {
            agent_id: context.agent_id,
            request_id,
            operation: "asset.preflight",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Replayed).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        writable_scope(&mut transaction, context).await?;
        let asset = declare_asset(
            &mut transaction,
            context.job_id,
            context.run_id,
            &descriptor,
            self.maximum_bytes,
        )
        .await?;
        let previous = sqlx::query(compact::PREVIOUS)
            .bind(context.job_id)
            .bind(asset.asset_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let row = if let Some(previous) = previous {
            if row_identity(&previous)? != *identity {
                return Err(Error::conflict(
                    "Receipt byte identity conflicts with accepted work.",
                ));
            }
            // A previous browser's missing-file check cannot authorize this run.
            // Return to the same verification queue before exposing a new upload right.
            if previous.get::<bool, _>("dedicated")
                && previous.get::<String, _>("state") == "awaiting_upload"
                && previous.get::<Uuid, _>("last_run_id") != context.run_id
            {
                if let Some(upload) = previous.get::<Option<Uuid>, _>("upload_id")
                    && !super::uploads::never_reserved(
                        &mut transaction,
                        context.job_id,
                        context.agent_id,
                        context.run_id,
                        context.fence_generation,
                        upload,
                    )
                    .await?
                {
                    return Err(Error::lease(
                        "upload_recovery_pending",
                        "A prior upload reservation must settle before rechecking the archive.",
                    ));
                }
                let receipt = previous.get::<Uuid, _>("id");
                let changed = sqlx::query(include_str!(
                    "../sql/compact/worker/receipts/recheck_before_transfer.sql"
                ))
                .bind(receipt)
                .bind(context.run_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
                if changed.rows_affected() != 1 {
                    return Err(Error::conflict(
                        "Archive verification must settle before transfer.",
                    ));
                }
            }
            sqlx::query(compact::TOUCH)
                .bind(context.run_id)
                .bind(previous.get::<Uuid, _>("id"))
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
        } else {
            let row = sqlx::query(compact::CREATE)
                .bind(Uuid::new_v4())
                .bind(context.job_id)
                .bind(asset.asset_id)
                .bind(context.agent_id)
                .bind(context.run_id)
                .bind(
                    serde_json::to_value(&descriptor)
                        .map_err(|_| Error::invalid("Descriptor cannot be encoded."))?,
                )
                .bind(canonical::sha256(&descriptor)?)
                .bind(identity.byte_size as i64)
                .bind(&identity.sha256)
                .bind(&identity.sha512)
                .bind(&identity.blake3)
                .bind(state.as_str())
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            sqlx::query(compact::EVIDENCE)
                .bind(Uuid::new_v4())
                .bind(row.get::<Uuid, _>("id"))
                .bind(identity.byte_size as i64)
                .bind(&identity.sha256)
                .bind(&identity.sha512)
                .bind(&identity.blake3)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            row
        };
        let response = snapshot(&row)?;
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn submit_analysis(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        asset_id: i64,
        receipt_id: Uuid,
        report: &ProcessingReport,
    ) -> Result<MutationReply<AssetReceiptSnapshot>> {
        report.validate()?;
        let mut request = context.request_identity();
        request["contract_version"] = json!(1);
        request["asset_id"] = json!(asset_id);
        request["receipt_id"] = json!(receipt_id);
        request["report"] = serde_json::to_value(report)
            .map_err(|_| Error::invalid("The analysis report cannot be encoded."))?;
        let digest = canonical::request_digest("asset.analysis", &request)?;
        let mutation = MutationIdentity {
            agent_id: context.agent_id,
            request_id,
            operation: "asset.analysis",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Replayed).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let config = writable_scope(&mut transaction, context).await?;
        let policy = config.analysis_policy()?;
        let row = sqlx::query(compact::LOCK)
            .bind(receipt_id)
            .bind(context.job_id)
            .bind(asset_id)
            .bind(context.agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Asset receipt does not exist in this job."))?;
        let skipped: bool = sqlx::query_scalar(compact::SKIPPED)
            .bind(context.job_id)
            .bind(asset_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if skipped {
            return Err(Error::lease(
                "post_skipped",
                "This post is skipped; fresh analysis is not accepted.",
            ));
        }
        let descriptor: Value = row.get("descriptor");
        let facts = ReceiptFacts {
            byte_identity: row_identity(&row)?,
            declared_mime: descriptor["declared_content_type"]
                .as_str()
                .ok_or_else(|| Error::conflict("Stored receipt MIME is invalid."))?
                .into(),
            state: ReceiptState::try_from(row.get::<String, _>("state").as_str())?,
            report_id: row
                .get::<Option<Uuid>, _>("report_id")
                .map(|id| id.to_string()),
        };
        let accepted = plan_analysis(&policy, report, &facts)?;
        // Size the complete prospective history, including server provenance,
        // before accepting an immutable report or queueing verification work.
        let prospective = detection_document(
            report,
            if accepted.retained {
                DetectionProvenance::ArchiveFile
            } else {
                DetectionProvenance::ClientReported
            },
        )?;
        super::json_evidence::validate_size(transaction.as_mut(), &prospective).await?;
        let report_id = Uuid::parse_str(&report.report_id)
            .map_err(|_| Error::invalid("Report identifier is invalid."))?;
        let report_digest = report.sha256()?;
        let previous = sqlx::query(compact::REPORT)
            .bind(report_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if previous.as_ref().is_some_and(|old| {
            old.get::<Uuid, _>("receipt_id") != receipt_id
                || old.get::<String, _>("report_sha256") != report_digest
        }) {
            return Err(Error::conflict(
                "Report identity conflicts with immutable analysis history.",
            ));
        }
        if previous.is_none() {
            let inserted = sqlx::query(compact::SAVE_REPORT)
                .bind(report_id)
                .bind(receipt_id)
                .bind(context.agent_id)
                .bind(context.run_id)
                .bind(context.fence_generation)
                .bind(&policy.policy_sha256)
                .bind(&policy.model_manifest_sha256)
                .bind(
                    serde_json::to_value(report)
                        .map_err(|_| Error::invalid("Report cannot be encoded."))?,
                )
                .bind(&report_digest)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            if inserted.rows_affected() != 1 {
                return Err(Error::conflict(
                    "Analysis already belongs to another report.",
                ));
            }
            sqlx::query(compact::LINK)
                .bind(report_id)
                .bind(context.run_id)
                .bind(receipt_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            if accepted.retained {
                sqlx::query(compact::PENDING)
                    .bind(accepted.next_state.as_str())
                    .bind(accepted.verification_origin)
                    .bind(receipt_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                sqlx::query(compact::ENQUEUE)
                    .bind(Uuid::new_v4())
                    .bind(receipt_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            } else {
                let info = sqlx::query(compact::INFO)
                    .bind(asset_id)
                    .bind(context.job_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                let profile: Value = info.get("profile_snapshot");
                let history = HistoryContext {
                    asset_id,
                    task_id: report_id,
                    username: profile["username"]
                        .as_str()
                        .ok_or_else(|| Error::conflict("Pinned profile identity is invalid."))?
                        .into(),
                    folder: profile["folder"]
                        .as_str()
                        .ok_or_else(|| Error::conflict("Pinned profile folder is invalid."))?
                        .into(),
                    storage_location_key: info.get("storage_location_key"),
                    shortcode: info.get("shortcode"),
                    stable_key: info.get("stable_key"),
                    source_host: info.get("source_host"),
                    source_path: info.get("source_path"),
                    source_url_sha256: info.get("source_url_sha256"),
                    response_content_type: info.get("response_content_type"),
                    uncertain_policy: policy.historical_uncertain_policy().to_owned(),
                };
                let detection = prospective;
                let now = Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false);
                let publication = HistoryPublication {
                    retained: false,
                    action: accepted.action,
                    filename: None,
                    mtime_ns: None,
                    observed_at: &now,
                };
                commit_asset_history(
                    &mut transaction,
                    &history,
                    &reported_metadata(report),
                    &detection,
                    &publication,
                    None,
                )
                .await?;
                sqlx::query(compact::TERMINAL)
                    .bind(accepted.next_state.as_str())
                    .bind(accepted.verification_origin)
                    .bind(receipt_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            }
        }
        let row = sqlx::query(compact::GET)
            .bind(receipt_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = snapshot(&row)?;
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn status(
        &self,
        agent_id: Uuid,
        job_id: Uuid,
        receipt_id: Uuid,
    ) -> Result<AssetReceiptSnapshot> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let row = sqlx::query(compact::OWNED)
            .bind(receipt_id)
            .bind(job_id)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Asset receipt does not exist for this client."))?;
        let response = snapshot(&row)?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(response)
    }
}
async fn writable_scope(
    transaction: &mut Transaction<'_, Postgres>,
    context: &LeaseContext,
) -> Result<ValidatedConfiguration> {
    leases::lock_writable(
        transaction,
        LeaseIdentity {
            job_id: context.job_id,
            agent_id: context.agent_id,
            run_id: context.run_id,
            lease_token: &context.lease_token,
            fence_generation: context.fence_generation,
        },
        &[],
    )
    .await?;
    let row = sqlx::query(compact::PINNED)
        .bind(context.run_id)
        .bind(context.job_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?
        .ok_or_else(|| Error::not_found("Pinned client-processing job does not exist."))?;
    if row.get::<String, _>("execution_contract") != CLIENT_EXECUTION
        || !["leased", "running"].contains(&row.get::<String, _>("state").as_str())
        || row
            .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
            .is_some()
    {
        return Err(Error::conflict(
            "The client-processing browser phase is no longer writable.",
        ));
    }
    ValidatedConfiguration::new(row.get("resolved_config"))
}
fn row_identity(row: &PgRow) -> Result<ByteIdentity> {
    let size = row.get::<i64, _>("byte_size");
    let identity = ByteIdentity {
        byte_size: u64::try_from(size)
            .map_err(|_| Error::conflict("Stored receipt byte size is invalid."))?,
        sha256: row.get("sha256"),
        sha512: row.get("sha512"),
        blake3: row.get("blake3"),
    };
    identity.validate()?;
    Ok(identity)
}
fn snapshot(row: &PgRow) -> Result<AssetReceiptSnapshot> {
    let state = ReceiptState::try_from(row.get::<String, _>("state").as_str())?;
    let version = row
        .get::<Option<i64>, _>("verified_file_version_id")
        .map(u64::try_from)
        .transpose()
        .map_err(|_| Error::conflict("Stored receipt proof binding is invalid."))?;
    let response = AssetReceiptSnapshot {
        contract_version: 1,
        receipt_id: row.get::<Uuid, _>("id").to_string(),
        job_id: row.get::<Uuid, _>("job_id").to_string(),
        asset_id: u64::try_from(row.get::<i64, _>("asset_id"))
            .map_err(|_| Error::conflict("Stored asset identifier is invalid."))?,
        state,
        action: state.action(),
        byte_identity: row_identity(row)?,
        report_id: row
            .get::<Option<Uuid>, _>("report_id")
            .map(|id| id.to_string()),
        upload_id: row
            .get::<Option<Uuid>, _>("upload_id")
            .map(|id| id.to_string()),
        verified_file_version_id: version,
        verification_origin: row.get("verification_origin"),
        replayed: false,
    };
    response.validate()?;
    Ok(response)
}
fn reported_metadata(report: &ProcessingReport) -> Value {
    json!({"byte_size":report.byte_identity.byte_size,"sha256":report.byte_identity.sha256,"sha512":report.byte_identity.sha512,"blake3":report.byte_identity.blake3,"pixel_width":report.metadata.width,"pixel_height":report.metadata.height,"display_width":report.metadata.width,"display_height":report.metadata.height,"detected_mime_type":report.metadata.mime_type,"image_format":report.metadata.format,"file_suffix":report.metadata.file_suffix,"metadata_extractor":"instagram-client","metadata_extractor_version":report.analysis.analyzer_version,"metadata_error":"Optional metadata was not reported by the client.","color_mode":Value::Null,"bits_per_channel":Value::Null,"has_alpha":Value::Null,"frame_count":Value::Null,"is_animated":Value::Null,"exif_orientation":Value::Null,"exif_present":Value::Null,"exif_sha256":Value::Null,"icc_profile_sha256":Value::Null})
}
