//! Exact immutable mutation receipts, borrowed from the caller's transaction.
#[path = "compact/idempotency.rs"]
mod compact;
use muselens_core::control::ReplayResponse;
use muselens_core::{Error, Result, security::verify_constant_time};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

pub(crate) struct MutationIdentity<'a> {
    pub(crate) agent_id: Uuid,
    pub(crate) request_id: Uuid,
    pub(crate) operation: &'a str,
    pub(crate) request_sha256: &'a [u8],
}
#[derive(Clone, Copy)]
pub(crate) enum ReplayDecoration {
    Exact,
    Duplicate,
    Replayed,
}
pub(crate) async fn load(
    transaction: &mut Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    decoration: ReplayDecoration,
) -> Result<Option<ReplayResponse>> {
    lock_request(transaction, identity.agent_id, identity.request_id).await?;
    let row = sqlx::query(compact::LOAD)
        .bind(identity.agent_id)
        .bind(identity.request_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    let Some(row) = row else { return Ok(None) };
    if !verify_constant_time(
        &row.get::<Vec<u8>, _>("request_sha256"),
        identity.request_sha256,
    ) {
        return Err(Error::conflict(
            "Idempotency key was reused with another request.",
        ));
    }
    let mut response: Value = row.get("response_body");
    let object = response
        .as_object_mut()
        .ok_or_else(|| Error::conflict("Stored idempotency response is invalid."))?;
    if object
        .remove("operation")
        .and_then(|v| v.as_str().map(str::to_owned))
        .as_deref()
        != Some(identity.operation)
    {
        return Err(Error::conflict(
            "Idempotency receipt belongs to another operation.",
        ));
    }
    match decoration {
        ReplayDecoration::Exact => (),
        ReplayDecoration::Duplicate => {
            object.insert("duplicate".into(), Value::Bool(true));
        }
        ReplayDecoration::Replayed => {
            object.insert("replayed".into(), Value::Bool(true));
        }
    }
    let status = u16::try_from(row.get::<i32, _>("response_status"))
        .map_err(|_| Error::conflict("Stored response status is invalid."))?;
    Ok(Some(ReplayResponse {
        body: response,
        status,
    }))
}
pub(crate) async fn store<T: Serialize>(
    transaction: &mut Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    status: i32,
    response: &T,
) -> Result<()> {
    let mut value = serde_json::to_value(response)
        .map_err(|_| Error::internal("The accepted response could not be encoded."))?;
    value
        .as_object_mut()
        .ok_or_else(|| Error::internal("The accepted response must be an object."))?
        .insert("operation".into(), Value::String(identity.operation.into()));
    sqlx::query(compact::STORE)
        .bind(identity.agent_id)
        .bind(identity.request_id)
        .bind(identity.request_sha256)
        .bind(status)
        .bind(value)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

/// Always acquire this before broader campaign/job locks to serialize one request key.
pub(crate) async fn lock_request(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request_id: Uuid,
) -> Result<()> {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(agent_id.as_bytes());
    bytes.extend_from_slice(request_id.as_bytes());
    let digest = Sha256::digest(bytes);
    let key = i32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    sqlx::query("SET LOCAL lock_timeout='5s'")
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1,$2)")
        .bind(1_144_711_905i32)
        .bind(key)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}
