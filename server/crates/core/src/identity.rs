//! Which source this program was built from, so that nobody has to guess what runs.
use crate::{PRODUCT_BUILD, PRODUCT_VERSION};
use std::sync::LazyLock;

/// The commit, when the build was told one with `MUSELENS_COMMIT`. A release always is.
pub const PRODUCT_COMMIT: Option<&str> = match option_env!("MUSELENS_COMMIT") {
    Some(commit) if !commit.is_empty() => Some(commit),
    _ => None,
};

/// For `--version`: `0.00.13 (build 163, 0123456789ab)`.
pub static PRODUCT_LINE: LazyLock<String> = LazyLock::new(|| {
    let commit = PRODUCT_COMMIT.map_or("unknown commit", |commit| {
        commit.get(..12).unwrap_or(commit)
    });
    format!("{PRODUCT_VERSION} (build {PRODUCT_BUILD}, {commit})")
});
