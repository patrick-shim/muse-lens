//! How each request of an app about a post begins and ends, and what makes two of them the same.
use crate::base::{
    idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
};
use muselens_core::{
    Error, Result,
    base::canonical,
    contracts::{Validate, discovery::*},
    services::control::MutationReply,
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

/// A request with the lease of the job that it is made under.
pub(crate) trait UnderLease: Serialize {
    fn lease(&self, job_id: Uuid, agent_id: Uuid) -> LeaseIdentity<'_>;
}
macro_rules! under_lease {
    ($($request:ty),+) => {$(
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
    PostSkipRequest,
    PostSealRequest,
    PostInspectionRequest,
    PostResumeRequest,
    PostDeferRequest
);

/// A request about a post, once it is known to be well formed.
pub(crate) struct PostCall<'a> {
    operation: &'static str,
    request_id: Uuid,
    digest: Vec<u8>,
    lease: LeaseIdentity<'a>,
}
impl<'a> PostCall<'a> {
    pub(crate) fn new<T: UnderLease>(
        operation: &'static str,
        (job_id, agent_id, request_id): (Uuid, Uuid, Uuid),
        shortcode: &str,
        request: &'a T,
    ) -> Result<Self> {
        Ok(Self {
            operation,
            request_id,
            digest: post_digest(operation, job_id, shortcode, request)?,
            lease: request.lease(job_id, agent_id),
        })
    }
    fn identity(&self) -> MutationIdentity<'_> {
        MutationIdentity {
            agent_id: self.lease.agent_id,
            request_id: self.request_id,
            operation: self.operation,
            request_sha256: &self.digest,
        }
    }
    /// An answer given before comes back, marked as one. Otherwise the lease is held from here on.
    pub(crate) async fn begin(&self, pool: &PgPool) -> Result<Mutation> {
        let decoration = ReplayDecoration::Duplicate;
        leases::begin_writable(pool, &self.identity(), decoration, self.lease).await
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

fn post_digest<T: Serialize>(
    operation: &str,
    job_id: Uuid,
    shortcode: &str,
    request: &T,
) -> Result<Vec<u8>> {
    if shortcode.is_empty()
        || shortcode.len() > 64
        || !shortcode
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err(Error::invalid("Post shortcode is invalid."));
    }
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("Post request cannot be encoded."))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Post request must be an object."))?;
    object.insert("job_id".into(), json!(job_id));
    object.insert("shortcode".into(), json!(shortcode));
    canonical::request_digest(operation, &value)
}
