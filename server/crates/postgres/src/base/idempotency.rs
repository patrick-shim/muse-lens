//! Exact immutable mutation receipts, borrowed from the caller's transaction.
use muselens_core::contracts::Validate;
use muselens_core::services::control::{MutationReply, ReplayResponse};
use muselens_core::{
    Error, Result,
    base::{refusals::Refusal, security::verify_constant_time},
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

const LOAD: &str = "SELECT request_sha256,response_status,response_body FROM library.receipts WHERE kind='replay' AND agent_id=$1 AND request_id=$2";
const STORE: &str = "INSERT INTO library.receipts(kind,agent_id,request_id,request_sha256,response_status,response_body,created_at,expires_at)
 VALUES('replay',$1,$2,$3,$4,$5,clock_timestamp(),clock_timestamp()+interval '30 days')";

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

/// A change that an app asked for: still to make, or made before and answered the same way.
pub(crate) enum Mutation {
    Fresh(Transaction<'static, Postgres>),
    Replayed(ReplayResponse),
}
/// Every change starts here: the request is locked and its earlier answer looked up before
/// anything else is.
pub(crate) async fn begin(
    pool: &PgPool,
    identity: &MutationIdentity<'_>,
    decoration: ReplayDecoration,
) -> Result<Mutation> {
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    let Some(replay) = load(&mut transaction, identity, decoration).await? else {
        return Ok(Mutation::Fresh(transaction));
    };
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(Mutation::Replayed(replay))
}
/// And ends here: the answer is kept in the transaction of the change, never without it.
pub(crate) async fn accept<T: Validate>(
    transaction: Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    response: T,
) -> Result<MutationReply<T>> {
    accept_checked(transaction, identity, response, T::validate).await
}
/// For an answer that has its check elsewhere.
pub(crate) async fn accept_checked<T: Serialize>(
    mut transaction: Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    response: T,
    check: fn(&T) -> Result<()>,
) -> Result<MutationReply<T>> {
    // A post can be left out alone. The rest of the profile goes on without it.
    let why = match identity.operation {
        "post.inspect" | "post.resume" => Refusal::PostClosed,
        _ => Refusal::RecordBroken,
    };
    fits(check(&response), why)?;
    store(&mut transaction, identity, 200, &response).await?;
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(MutationReply::Fresh(response))
}

/// An app refuses an answer that breaks the contract, and would get the same one for as long as it
/// is kept. So nothing of the change stays. The same question would soon end the same way, so it is
/// no failure of the server that the app waits for, but a refusal with which it goes on elsewhere.
pub(crate) fn fits<T>(checked: Result<T>, why: Refusal) -> Result<T> {
    checked.map_err(|error| {
        let misfit = error.misfit().map(|misfit| misfit.place.as_str());
        tracing::error!(
            event = "answer_breaks_contract",
            misfit,
            "An answer breaks the contract and is not given"
        );
        Error::refused(why, "The answer breaks its contract.")
    })
}

pub(crate) async fn load(
    transaction: &mut Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    decoration: ReplayDecoration,
) -> Result<Option<ReplayResponse>> {
    lock_request(transaction, identity.agent_id, identity.request_id).await?;
    let row = sqlx::query(LOAD)
        .bind(identity.agent_id)
        .bind(identity.request_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let Some(row) = row else { return Ok(None) };
    if !verify_constant_time(
        &row.get::<Vec<u8>, _>("request_sha256"),
        identity.request_sha256,
    ) {
        return Err(Error::refused(
            Refusal::AnswerDiffers,
            "Idempotency key was reused with another request.",
        ));
    }
    let mut response: Value = row.get("response_body");
    let object = response
        .as_object_mut()
        .ok_or_else(|| Error::broken("Stored idempotency response is invalid."))?;
    if object
        .remove("operation")
        .and_then(|v| v.as_str().map(str::to_owned))
        .as_deref()
        != Some(identity.operation)
    {
        return Err(Error::refused(
            Refusal::AnswerDiffers,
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
        .map_err(|_| Error::broken("Stored response status is invalid."))?;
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
    sqlx::query(STORE)
        .bind(identity.agent_id)
        .bind(identity.request_id)
        .bind(identity.request_sha256)
        .bind(status)
        .bind(value)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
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
        .map_err(crate::database_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1,$2)")
        .bind(1_144_711_905i32)
        .bind(key)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
