//! How each request that an app makes under the lease of a job begins and ends.
use super::{
    idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
};
use muselens_core::{
    Error, Result,
    base::canonical,
    contracts::{Validate, discovery::*, jobs::*, media::UploadInitRequest},
    services::control::{MutationReply, UploadContentRequest},
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

/// A request that names the lease of its job.
pub(crate) trait UnderLease {
    fn lease(&self, job_id: Uuid, agent_id: Uuid) -> LeaseIdentity<'_>;
}
macro_rules! under_lease {
    ($($request:ty),+ $(,)?) => {$(
        impl UnderLease for $request {
            fn lease(&self, job_id: Uuid, agent_id: Uuid) -> LeaseIdentity<'_> {
                LeaseIdentity {
                    job_id,
                    agent_id,
                    run_id: self.run_id,
                    lease_token: &self.lease_token,
                    fence_generation: self.fence_generation,
                }
            }
        }
    )+};
}
under_lease!(
    JobHeartbeatRequest,
    JobCompleteRequest,
    JobFailRequest,
    JobReleaseRequest,
    JobWorklistRequest,
    EventBatchRequest,
    DiscoveryRequest,
    PostSkipRequest,
    PostSealRequest,
    PostInspectionRequest,
    PostResumeRequest,
    PostDeferRequest,
    UploadInitRequest,
    UploadContentRequest,
);

/// Such a request, once it is known to be well formed. The digest is over all of it that makes
/// two requests the same.
pub(crate) struct Call<'a> {
    pub(crate) operation: &'static str,
    pub(crate) request_id: Uuid,
    pub(crate) digest: Vec<u8>,
    pub(crate) lease: LeaseIdentity<'a>,
}
impl Call<'_> {
    fn identity(&self) -> MutationIdentity<'_> {
        MutationIdentity {
            agent_id: self.lease.agent_id,
            request_id: self.request_id,
            operation: self.operation,
            request_sha256: &self.digest,
        }
    }
    /// An answer given before comes back. A new request has yet to take its lease, for the ones
    /// that may still come after the job ended or was cancelled.
    pub(crate) async fn open(
        &self,
        pool: &PgPool,
        decoration: ReplayDecoration,
    ) -> Result<Mutation> {
        idempotency::begin(pool, &self.identity(), decoration).await
    }
    /// The same for fresh work of a job: the lease is held from here on.
    pub(crate) async fn begin(
        &self,
        pool: &PgPool,
        decoration: ReplayDecoration,
    ) -> Result<Mutation> {
        let mut begun = self.open(pool, decoration).await?;
        if let Mutation::Fresh(transaction) = &mut begun {
            leases::lock_writable(transaction, self.lease, &[]).await?;
        }
        Ok(begun)
    }
    /// The answer is kept together with the change.
    pub(crate) async fn accept<T: Validate>(
        &self,
        transaction: Transaction<'_, Postgres>,
        response: T,
    ) -> Result<MutationReply<T>> {
        idempotency::accept(transaction, &self.identity(), response).await
    }
}

/// A request about a whole job, once it is known to be well formed.
pub(crate) fn job_call<'a, T: UnderLease + Serialize>(
    operation: &'static str,
    (job_id, agent_id, request_id): (Uuid, Uuid, Uuid),
    request: &'a T,
) -> Result<Call<'a>> {
    Ok(Call {
        operation,
        request_id,
        digest: job_digest(operation, job_id, request)?,
        lease: request.lease(job_id, agent_id),
    })
}
fn job_digest<T: Serialize>(operation: &str, job_id: Uuid, request: &T) -> Result<Vec<u8>> {
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("The mutation request is invalid."))?;
    value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("The mutation request must be an object."))?
        .insert("job_id".into(), json!(job_id));
    canonical::request_digest(operation, &value)
}
