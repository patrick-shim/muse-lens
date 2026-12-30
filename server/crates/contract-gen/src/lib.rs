//! JSON schemas and TypeScript types from the Rust wire types.
//!
//! The types live in `muselens_core::contracts`, [`web_v1`] lists them, and the output is
//! committed under `server/generated/`. The schemas of `/api/v1` under
//! `contracts/` are written by hand. Only the manifest that pins them is kept up to date here.
mod app_settings;
mod files;
mod pins;
mod registry;
mod situations;
pub mod spoken;
mod typescript;
pub mod web_v1;

use muselens_language::{Language, speak};
use std::collections::BTreeMap;

pub use files::{check, outdated_message, write};
pub use pins::{check_pins, write_pins};
pub use registry::Registry;

/// Every committed file with its content. The words in them are the English ones: the screens
/// find the Korean by them in `crates/language/ko/core.json`.
pub fn committed() -> Result<BTreeMap<String, String>, String> {
    speak(Language::English);
    let mut files = web_v1::registry().files("web-v1")?;
    files.insert("app-settings.ts".into(), app_settings::file());
    files.insert("situations.ts".into(), situations::file()?);
    Ok(files)
}
