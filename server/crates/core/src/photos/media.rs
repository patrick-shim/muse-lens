//! Client media contracts and pure archive verification plans.
//!
//! Reported analysis is an observation. Only a separately verified file binding
//! establishes retained storage; no type here opens a file or a database.
mod analysis;
mod image;
mod policy;
mod publication;
mod receipt;
mod retention;
use chrono::{DateTime, SecondsFormat, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{Error, Result, base::canonical};

pub use analysis::*;
pub use image::*;
pub use policy::*;
pub use publication::*;
pub use receipt::*;
pub use retention::*;

pub const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_PERSON_DECODE_PIXELS: u64 = 80_000_000;
pub const MAX_EVIDENCE_BYTES: usize = 64 * 1024;
pub const MAX_CAROUSEL_ASSETS: u32 = 10_000;
pub const APPROVED_MODEL_MANIFEST: &str =
    "404d0f22e8c3369653e9f4b51cfc70a0516197f6f9b5608e14bc0740a904b5ec";
pub const ANALYZER_VERSION: &str = "native-yolo11-person-v2";
pub const DECISION_POLICY_VERSION: &str = "person-only-confidence-v2";
pub const UNCERTAIN_DECISION_POLICY_VERSION: &str = "person-or-uncertain-confidence-v3";
pub const HISTORICAL_MODEL_MANIFEST: &str =
    "9ca302fb3a47e0fcb771758fb0cfa24c188278686a1bdccb39463a7e91d26e85";
pub const CLIENT_EXECUTION: &str = "client_analysis_v1";

fn text(value: &str, maximum: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.len() <= maximum
        && !value.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}')
}
fn digest(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod policy_tests;
