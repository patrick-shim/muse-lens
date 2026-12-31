//! What makes two requests of an app about a post the same.
use crate::base::calls::{Call, UnderLease};
use muselens_core::{Error, Result, base::canonical};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

/// A request about a post, once it is known to be well formed.
pub(crate) fn post_call<'a, T: UnderLease + Serialize>(
    operation: &'static str,
    (job_id, agent_id, request_id): (Uuid, Uuid, Uuid),
    shortcode: &str,
    request: &'a T,
) -> Result<Call<'a>> {
    Ok(Call {
        operation,
        request_id,
        digest: post_digest(operation, job_id, shortcode, request)?,
        lease: request.lease(job_id, agent_id),
    })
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
