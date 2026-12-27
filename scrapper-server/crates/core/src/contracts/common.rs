//! Strict common contract records. JSON schema is authoritative for field bounds.
use super::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseIdentity {
    pub fence_generation: i64,
    pub lease_token: String,
    pub run_id: Uuid,
}
impl Validate for LeaseIdentity {
    const NAME: &'static str = "LeaseIdentity";
}
