//! Wire types of the screens under `/web/v1`. TypeScript and JSON schemas are generated
//! from them by `muselens-contract-gen`, which lists each type in its `web_v1` module.
//!
//! The output follows serde attributes, but not custom functions. So, in this file and in
//! every other file of this crate that derives `JsonSchema`:
//! - No `deserialize_with`, `serialize_with` or `with`, and no `schemars(required)`.
//! - An optional field of a type that is both sent and received gets
//!   `serde(default, skip_serializing_if = "Option::is_none")`.
//! - A list page is a type of its own, such as `ProfilePage`, not a generic one.
mod choices;
mod profiles;
mod progress;
pub use choices::*;
pub use profiles::*;
pub use progress::*;

pub use crate::base::reasons::{HealthPart, NextTry, PaceReason, ProblemKind, WaitReason};
use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use super::Timestamp;

impl JsonSchema for Timestamp {
    fn inline_schema() -> bool {
        true
    }
    fn schema_name() -> Cow<'static, str> {
        "Timestamp".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": "date-time"})
    }
}

/// The body of every refused or failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorBody {
    /// Stable name of the reason. A screen chooses its words by this.
    pub code: String,
    /// What happened, never shown as the only message when the code is known.
    pub message: String,
    /// Whether another attempt can help.
    pub retryable: bool,
}

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Profile,
    Progress,
}

/// One server-sent event of `GET /web/v1/events`. It carries no content: the page loads
/// what changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub kind: EventKind,
    pub id: String,
}

/// The signed-in administrator. A change sends `csrf_token` as the `X-CSRF-Token` header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Session {
    pub username: String,
    pub csrf_token: String,
    /// Whether this address opens the gallery, as only the one at home does.
    #[serde(default)]
    pub gallery: bool,
}
