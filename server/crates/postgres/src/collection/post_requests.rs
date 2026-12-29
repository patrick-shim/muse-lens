//! What makes two requests of an app about a post the same one.
use muselens_core::{Error, Result, base::canonical};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

pub(crate) fn post_digest<T: Serialize>(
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
