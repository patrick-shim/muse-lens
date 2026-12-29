//! Which source this program was built from, so that nobody has to guess what runs.
use crate::base::timestamp::Timestamp;
use crate::{CLIENT_BUILD, CLIENT_VERSION, SERVER_BUILD, SERVER_VERSION};
use std::sync::LazyLock;

/// The commit, when the build was told one with `MUSELENS_COMMIT`. A release always is.
pub const PRODUCT_COMMIT: Option<&str> = match option_env!("MUSELENS_COMMIT") {
    Some(commit) if !commit.is_empty() => Some(commit),
    _ => None,
};

/// When this server was made, which its image tells: the trials of one version differ in it only.
/// Not compiled in, or every trial would compile all of it again.
pub static SERVER_MADE: LazyLock<Option<Timestamp>> =
    LazyLock::new(|| Timestamp::parse(&std::env::var("MUSELENS_MADE").ok()?).ok());

fn commit() -> &'static str {
    PRODUCT_COMMIT.map_or("unknown commit", |commit| {
        commit.get(..12).unwrap_or(commit)
    })
}

/// For `--version` of a program of the server: `0.00.13 (build 163, 0123456789ab)`.
pub static SERVER_LINE: LazyLock<String> =
    LazyLock::new(|| format!("{SERVER_VERSION} (build {SERVER_BUILD}, {})", commit()));

/// The command line comes with the client and with the server, so it tells both of its source.
pub static BOTH_LINE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "client {CLIENT_VERSION} (build {CLIENT_BUILD}), server {SERVER_VERSION} (build {SERVER_BUILD}), {}",
        commit()
    )
});
