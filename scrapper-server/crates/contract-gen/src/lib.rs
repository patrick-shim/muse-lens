//! JSON schemas and TypeScript types from the Rust wire types.
//!
//! The types live in `scrapper_core::contracts`, [`web_v1`] lists them, and the output is
//! committed under `scrapper-server/generated/`. The schemas of `/api/v1` under
//! `contracts/` are written by hand, pinned by their manifest and not touched here.
mod files;
mod registry;
mod situations;
mod typescript;
pub mod web_v1;

use std::collections::BTreeMap;

pub use files::{check, outdated_message, write};
pub use registry::Registry;

/// Every committed file with its content.
pub fn committed() -> Result<BTreeMap<String, String>, String> {
    let mut files = web_v1::registry().files("web-v1")?;
    files.insert("situations.ts".into(), situations::file()?);
    Ok(files)
}
