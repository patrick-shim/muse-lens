//! Immutable client-analysis reports and fenced receipt transitions.
mod again;
use again::{start_over, take_again};
mod statements;
use crate::{
    base::{
        idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
        leases::{self, LeaseIdentity},
    },
    photos::{
        asset_declaration::declare_asset,
        asset_history::{HistoryContext, HistoryPublication, commit_asset_history},
    },
};
use chrono::{DateTime, SecondsFormat, Utc};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    photos::{
        media::{
            AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, CLIENT_EXECUTION,
            DetectionProvenance, ProcessingReport, ReceiptState, detection_document,
        },
        processing::{
            AnalysisAcceptance, LeaseContext, ReceiptFacts, plan_analysis, plan_preflight,
        },
    },
    services::control::{AnalysisReceipts, MutationReply},
    setup::configuration::ValidatedConfiguration,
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

#[async_trait::async_trait]
impl AnalysisReceipts for AnalysisReceiptRepository {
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
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Replayed).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
        writable_scope(&mut transaction, context).await?;
        let asset = declare_asset(
            &mut transaction,
            context.job_id,
            context.run_id,
            &descriptor,
            self.maximum_bytes,
        )
        .await?;
        let previous = sqlx::query(statements::PREVIOUS)
            .bind(context.job_id)
            .bind(asset.asset_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let row = if let Some(previous) = previous {
            // What the archive did not take in an earlier run gets new tries in this one.
            let given_up = previous.get::<String, _>("state") == "deferred_error"
                && previous.get::<Uuid, _>("last_run_id") != context.run_id;
            if given_up || previous.get::<bool, _>("lost") {
                take_again(&mut transaction, context, &previous, &descriptor, identity).await?;
            } else if row_identity(&previous)? != *identity {
                start_over(
                    &mut transaction,
                    context,
                    &asset,
                    &previous,
                    &descriptor,
                    identity,
                )
                .await?;
            }
            // A previous browser's missing-file check cannot authorize this run.
            // Return to the same verification queue before exposing a new upload right.
            else if previous.get::<String, _>("state") == "awaiting_upload"
                && previous.get::<Uuid, _>("last_run_id") != context.run_id
            {
                if let Some(upload) = previous.get::<Option<Uuid>, _>("upload_id")
                    && !crate::photos::uploads::never_reserved(
                        &mut transaction,
                        context.job_id,
                        context.agent_id,
                        context.run_id,
                        context.fence_generation,
                        upload,
                    )
                    .await?
                {
                    return Err(Error::refused(
                        Refusal::PhotoSettling,
                        "A prior upload reservation must settle before rechecking the archive.",
                    ));
                }
                let receipt = previous.get::<Uuid, _>("id");
                let changed = sqlx::query(include_str!(
                    "../../sql/compact/worker/receipts/recheck_before_transfer.sql"
                ))
                .bind(receipt)
                .bind(context.run_id)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
                if changed.rows_affected() != 1 {
                    return Err(Error::refused(
                        Refusal::PhotoSettling,
                        "Archive verification must settle before transfer.",
                    ));
                }
            }
            sqlx::query(statements::TOUCH)
                .bind(context.run_id)
                .bind(previous.get::<Uuid, _>("id"))
                .fetch_one(&mut *transaction)
                .await
                .map_err(crate::database_error)?
        } else {
            let row = sqlx::query(statements::CREATE)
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
                .map_err(crate::database_error)?;
            report_bytes(&mut transaction, row.get("id"), identity).await?;
            row
        };
        let response = snapshot(&row)?;
        idempotency::accept_checked(
            transaction,
            &mutation,
            response,
            AssetReceiptSnapshot::validate,
        )
        .await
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
        let mut transaction =
            match idempotency::begin(&self.pool, &mutation, ReplayDecoration::Replayed).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
        let config = writable_scope(&mut transaction, context).await?;
        let policy = config.analysis_policy()?;
        let row = sqlx::query(statements::LOCK)
            .bind(receipt_id)
            .bind(context.job_id)
            .bind(asset_id)
            .bind(context.agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PhotoUnknown,
                    "Asset receipt does not exist in this job.",
                )
            })?;
        let skipped: bool = sqlx::query_scalar(statements::SKIPPED)
            .bind(context.job_id)
            .bind(asset_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if skipped {
            return Err(Error::refused(
                Refusal::PostSkipped,
                "This post is skipped; fresh analysis is not accepted.",
            ));
        }
        // Said by the owner to the server, never by an app. A saved report stays as it was.
        if report.analysis.wanted {
            return Err(Error::invalid("An app does not choose a photo."));
        }
        let mut report = report.clone();
        report.analysis.wanted = match row.get::<Option<Value>, _>("analysis") {
            Some(saved) => saved["report"]["analysis"]["wanted"] == true,
            None => sqlx::query_scalar(statements::WANTED)
                .bind(asset_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(crate::database_error)?,
        };
        let report = &report;
        let descriptor: Value = row.get("descriptor");
        let facts = ReceiptFacts {
            byte_identity: row_identity(&row)?,
            declared_mime: descriptor["declared_content_type"]
                .as_str()
                .ok_or_else(|| Error::broken("Stored receipt MIME is invalid."))?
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
        crate::base::json_evidence::validate_size(transaction.as_mut(), &prospective).await?;
        let report_id = Uuid::parse_str(&report.report_id)
            .map_err(|_| Error::invalid("Report identifier is invalid."))?;
        let report_digest = report.sha256()?;
        let previous = sqlx::query(statements::REPORT)
            .bind(report_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if previous.as_ref().is_some_and(|old| {
            old.get::<Uuid, _>("receipt_id") != receipt_id
                || old.get::<String, _>("report_sha256") != report_digest
        }) {
            return Err(Error::refused(
                Refusal::ReportDiffers,
                "Report identity conflicts with immutable analysis history.",
            ));
        }
        if previous.is_none() {
            let inserted = sqlx::query(statements::SAVE_REPORT)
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
                .map_err(crate::database_error)?;
            if inserted.rows_affected() != 1 {
                return Err(Error::refused(
                    Refusal::ReportDiffers,
                    "Analysis already belongs to another report.",
                ));
            }
            sqlx::query(statements::LINK)
                .bind(report_id)
                .bind(context.run_id)
                .bind(receipt_id)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
            if accepted.retained {
                look_on_the_archive(&mut transaction, receipt_id, &accepted).await?;
            } else {
                let info = sqlx::query(statements::INFO)
                    .bind(asset_id)
                    .bind(context.job_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(crate::database_error)?;
                let profile: Value = info.get("profile_snapshot");
                let history = HistoryContext {
                    asset_id,
                    task_id: report_id,
                    username: profile["username"]
                        .as_str()
                        .ok_or_else(|| Error::broken("Pinned profile identity is invalid."))?
                        .into(),
                    folder: profile["folder"]
                        .as_str()
                        .ok_or_else(|| Error::broken("Pinned profile folder is invalid."))?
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
                sqlx::query(statements::TERMINAL)
                    .bind(accepted.next_state.as_str())
                    .bind(accepted.verification_origin)
                    .bind(receipt_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(crate::database_error)?;
            }
        }
        let row = sqlx::query(statements::GET)
            .bind(receipt_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let response = snapshot(&row)?;
        idempotency::accept_checked(
            transaction,
            &mutation,
            response,
            AssetReceiptSnapshot::validate,
        )
        .await
    }
    async fn status(
        &self,
        agent_id: Uuid,
        job_id: Uuid,
        receipt_id: Uuid,
    ) -> Result<AssetReceiptSnapshot> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let row = sqlx::query(statements::OWNED)
            .bind(receipt_id)
            .bind(job_id)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::PhotoUnknown,
                    "Asset receipt does not exist for this client.",
                )
            })?;
        let response = snapshot(&row)?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(response)
    }
}
/// A photo to keep. The worker looks whether the archive has it before any byte is sent.
async fn look_on_the_archive(
    transaction: &mut Transaction<'_, Postgres>,
    receipt_id: Uuid,
    accepted: &AnalysisAcceptance,
) -> Result<()> {
    sqlx::query(statements::PENDING)
        .bind(accepted.next_state.as_str())
        .bind(accepted.verification_origin)
        .bind(receipt_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(statements::ENQUEUE)
        .bind(Uuid::new_v4())
        .bind(receipt_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    crate::base::bell::ring(transaction).await
}
/// What the client says of its bytes, before the server has seen any.
async fn report_bytes(
    transaction: &mut Transaction<'_, Postgres>,
    receipt: Uuid,
    identity: &ByteIdentity,
) -> Result<()> {
    sqlx::query(statements::EVIDENCE)
        .bind(Uuid::new_v4())
        .bind(receipt)
        .bind(identity.byte_size as i64)
        .bind(&identity.sha256)
        .bind(&identity.sha512)
        .bind(&identity.blake3)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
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
    let row = sqlx::query(statements::PINNED)
        .bind(context.run_id)
        .bind(context.job_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::JobOver,
                "Pinned client-processing job does not exist.",
            )
        })?;
    if row.get::<String, _>("execution_contract") != CLIENT_EXECUTION
        || !["leased", "running"].contains(&row.get::<String, _>("state").as_str())
        || row
            .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
            .is_some()
    {
        return Err(Error::refused(
            Refusal::ListClosed,
            "The client-processing browser phase is no longer writable.",
        ));
    }
    ValidatedConfiguration::new(row.get("resolved_config"))
}
fn row_identity(row: &PgRow) -> Result<ByteIdentity> {
    let size = row.get::<i64, _>("byte_size");
    let identity = ByteIdentity {
        byte_size: u64::try_from(size)
            .map_err(|_| Error::broken("Stored receipt byte size is invalid."))?,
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
        .map_err(|_| Error::broken("Stored receipt proof binding is invalid."))?;
    let response = AssetReceiptSnapshot {
        contract_version: 1,
        receipt_id: row.get::<Uuid, _>("id").to_string(),
        job_id: row.get::<Uuid, _>("job_id").to_string(),
        asset_id: u64::try_from(row.get::<i64, _>("asset_id"))
            .map_err(|_| Error::broken("Stored asset identifier is invalid."))?,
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
    idempotency::fits(response.validate(), Refusal::RecordBroken)?;
    Ok(response)
}
fn reported_metadata(report: &ProcessingReport) -> Value {
    json!({"byte_size":report.byte_identity.byte_size,"sha256":report.byte_identity.sha256,"sha512":report.byte_identity.sha512,"blake3":report.byte_identity.blake3,"pixel_width":report.metadata.width,"pixel_height":report.metadata.height,"display_width":report.metadata.width,"display_height":report.metadata.height,"detected_mime_type":report.metadata.mime_type,"image_format":report.metadata.format,"file_suffix":report.metadata.file_suffix,"metadata_extractor":"instagram-client","metadata_extractor_version":report.analysis.analyzer_version,"metadata_error":"Optional metadata was not reported by the client.","color_mode":Value::Null,"bits_per_channel":Value::Null,"has_alpha":Value::Null,"frame_count":Value::Null,"is_animated":Value::Null,"exif_orientation":Value::Null,"exif_present":Value::Null,"exif_sha256":Value::Null,"icc_profile_sha256":Value::Null})
}
