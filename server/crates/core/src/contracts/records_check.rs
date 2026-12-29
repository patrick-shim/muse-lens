//! Wire types of `/web/v1/records-check`: whether the records keep what they promise. Open at
//! home only, and it changes nothing.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Something that is always true of the records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordPromise {
    /// Stable name.
    pub name: String,
    /// What is promised, for the owner.
    pub means: String,
    /// How many records break it.
    pub broken: u64,
    /// The first of them, such as `post 12`.
    pub examples: Vec<String>,
}

/// `GET /web/v1/records-check`. All promises are looked at in the same moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordsCheck {
    pub checked_at: Timestamp,
    /// Of all promises together.
    pub broken: u64,
    pub checks: Vec<RecordPromise>,
}
