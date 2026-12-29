//! Verified TLS acquisition and client report orchestration over private originals.
mod analysis;
mod download;
mod original;
mod person;
mod processing;
use crate::{
    app::{bootstrap, pipe::NativePipe},
    base::{
        address::{self, ORIGIN},
        error::{ApiStage, Error, Kind, LocalOperation, RateLimitSource, Result},
        hash::hash_bytes,
        shown::{Photo, Step},
        strict_json,
    },
    pace::settings::{Settings, mutation},
    platform::{self, Directory, FileStamp, PrivateDirectory, Stamp},
    records::journal::{Journal, envelope},
    server::{
        api::ApiClient,
        lease::{Lease, lease_body},
    },
    waiting::wake::{self, Instant, timeout_at},
};
pub use analysis::*;
use chrono::{DateTime, NaiveDateTime, Utc};
pub use download::*;
use futures_util::StreamExt;
use muselens_core::base::situations::News;
use muselens_core::{
    contracts::{jobs::ClaimResponse, read_answer},
    photos::media::{
        AnalysisPolicy, AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, ProcessingReport,
        ReceiptAction, ReceiptState,
    },
};
pub use original::*;
use person::PersonCheck;
pub use processing::*;
use reqwest::{Client, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

fn receipt(
    value: Option<Value>,
    job: &ClaimResponse,
    identity: &ByteIdentity,
    prior: Option<&AssetReceiptSnapshot>,
) -> Result<AssetReceiptSnapshot> {
    let receipt: AssetReceiptSnapshot = read_answer(crate::server::api::required(value)?)
        .map_err(|_| Error::new(Kind::Protocol))?;
    receipt.validate()?;
    if receipt.job_id != job.job_id.to_string()
        || &receipt.byte_identity != identity
        || matches!(
            receipt.state,
            ReceiptState::DeferredError | ReceiptState::Quarantined
        )
        || prior
            .is_some_and(|p| p.asset_id != receipt.asset_id || p.receipt_id != receipt.receipt_id)
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(receipt)
}
pub fn compatible_mime(left: &str, right: &str) -> bool {
    left == right
        || [left, right]
            .iter()
            .all(|mime| matches!(*mime, "image/heic" | "image/heif"))
}
#[cfg(all(test, unix))]
mod filesystem_tests;
#[cfg(all(test, unix))]
mod tests;
