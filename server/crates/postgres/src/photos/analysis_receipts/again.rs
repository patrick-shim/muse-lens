//! A receipt that begins once more: its photo is gone from the NAS or never got there, or another
//! judgement counts now.
use super::{report_bytes, statements};
use crate::{
    base::audit::{AuditEvent, record},
    photos::asset_declaration::DeclaredAsset,
};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    photos::{
        media::{AssetDescriptor, ByteIdentity, ReceiptState},
        processing::LeaseContext,
    },
};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

/// Instagram may send another file of the same photo after a pause, as a larger one. As long as
/// not one byte of the first was sent here, the photo is taken as if it came for the first time.
pub(super) async fn start_over(
    transaction: &mut Transaction<'_, Postgres>,
    context: &LeaseContext,
    asset: &DeclaredAsset,
    previous: &PgRow,
    descriptor: &AssetDescriptor,
    identity: &ByteIdentity,
) -> Result<()> {
    let refused = || {
        Error::refused(
            Refusal::PhotoBytesDiffer,
            "Receipt byte identity conflicts with accepted work.",
        )
    };
    let receipt: Uuid = previous.get("id");
    let state: String = previous.get("state");
    if state == "quarantined" {
        return Err(Error::refused(
            Refusal::PhotoSetAside,
            "This photo was set aside, and this job does not take it again.",
        ));
    }
    if !["awaiting_analysis", "awaiting_upload"].contains(&state.as_str()) {
        return Err(refused());
    }
    let digest = canonical::sha256(descriptor)?;
    let upload: Option<Uuid> = previous.get("upload_id");
    if let Some(upload) = upload {
        // Before its analysis a receipt cannot get a byte, so there nothing has to settle.
        if state == "awaiting_upload"
            && !crate::photos::uploads::never_reserved(
                &mut *transaction,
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
                "A prior upload reservation must settle before other bytes are taken.",
            ));
        }
        crate::photos::uploads::Adoption {
            job_id: context.job_id,
            agent_id: context.agent_id,
            run_id: context.run_id,
            fence_generation: context.fence_generation,
            previous_run_id: previous.get("last_run_id"),
            receipt_id: Some(receipt),
            post_id: asset.post_id,
            byte_size: Some(identity.byte_size as i64),
            content_type: descriptor.declared_content_type.as_deref(),
            descriptor_sha256: &digest,
        }
        .of(&mut *transaction, upload)
        .await?;
    }
    if !begin_again(
        transaction,
        statements::REPLACE,
        receipt,
        descriptor,
        identity,
    )
    .await?
    {
        return Err(refused());
    }
    let bytes_before: i64 = previous.get("byte_size");
    tracing::info!(event="photo_replaced_before_sending",trace_id=%context.job_id,slide=descriptor.slide_index,bytes_before,bytes=identity.byte_size,"Another file of this photo came before the first one was sent; it takes its place");
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &context.agent_id.to_string(),
            action: "asset.unsent_bytes_replaced",
            target_type: "job",
            target_id: Some(&context.job_id.to_string()),
            detail: json!({"run_id":context.run_id,"fence_generation":context.fence_generation,"receipt_id":receipt,
                "upload_id":upload,"state":state,"previous_run_id":previous.get::<Uuid, _>("last_run_id"),
                "previous_report_id":previous.get::<Option<Uuid>, _>("report_id"),
                "previous_byte_size":previous.get::<i64, _>("byte_size"),"previous_sha256":previous.get::<String, _>("sha256"),
                "byte_size":identity.byte_size,"sha256":identity.sha256}),
        },
    )
    .await
}

/// Whether the receipt waits for the look at these bytes now, by one of the two rules for it.
pub(super) async fn begin_again(
    transaction: &mut Transaction<'_, Postgres>,
    rule: &'static str,
    receipt: Uuid,
    descriptor: &AssetDescriptor,
    identity: &ByteIdentity,
) -> Result<bool> {
    let changed = sqlx::query(rule)
        .bind(receipt)
        .bind(
            serde_json::to_value(descriptor)
                .map_err(|_| Error::invalid("Descriptor cannot be encoded."))?,
        )
        .bind(canonical::sha256(descriptor)?)
        .bind(identity.byte_size as i64)
        .bind(&identity.sha256)
        .bind(&identity.sha512)
        .bind(&identity.blake3)
        .bind(ReceiptState::AwaitingAnalysis.as_str())
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if changed.rows_affected() != 1 {
        return Ok(false);
    }
    report_bytes(transaction, receipt, identity).await?;
    Ok(true)
}

/// This job stored the photo once, and the NAS does not have it any more, whatever the reason. Or
/// the tries to store it came to an end in an earlier run. It is taken as if it came for the first
/// time, with these bytes or with other ones.
pub(super) async fn take_again(
    transaction: &mut Transaction<'_, Postgres>,
    context: &LeaseContext,
    previous: &PgRow,
    descriptor: &AssetDescriptor,
    identity: &ByteIdentity,
) -> Result<()> {
    let receipt: Uuid = previous.get("id");
    if !begin_again(
        transaction,
        statements::TAKE_AGAIN,
        receipt,
        descriptor,
        identity,
    )
    .await?
    {
        return Err(Error::refused(
            Refusal::PhotoSettling,
            "The work that stored this photo must settle before it is taken again.",
        ));
    }
    let lost = previous.get::<bool, _>("lost");
    if lost {
        tracing::info!(event="photo_taken_again",trace_id=%context.job_id,slide=descriptor.slide_index,
            "The NAS does not have this photo any more; the job that stored it takes it again");
    } else {
        tracing::info!(event="photo_tried_again",trace_id=%context.job_id,slide=descriptor.slide_index,
            "This photo could not be stored in an earlier run; its job takes it again");
    }
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &context.agent_id.to_string(),
            action: if lost {
                "asset.lost_photo_taken_again"
            } else {
                "asset.given_up_photo_taken_again"
            },
            target_type: "job",
            target_id: Some(&context.job_id.to_string()),
            detail: json!({"run_id":context.run_id,"fence_generation":context.fence_generation,"receipt_id":receipt,
                "previous_upload_id":previous.get::<Option<Uuid>, _>("upload_id"),
                "previous_report_id":previous.get::<Option<Uuid>, _>("report_id"),
                "previous_file_version_id":previous.get::<Option<i64>, _>("verified_file_version_id"),
                "previous_sha256":previous.get::<String, _>("sha256"),"sha256":identity.sha256}),
        },
    )
    .await
}
