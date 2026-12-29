//! What a published release is and when a program may trust it. The publishing tool, the
//! server's updater, the server and the apps all use these rules.
//!
//! A release is a manifest, its signature and the packages the manifest names. Nothing is
//! trusted because of where it came from: only the signature of the manifest, and then the
//! size and SHA-256 of a package that the manifest gives.
pub mod manifest;
pub mod shelf;
pub mod signature;

pub use manifest::{Manifest, Package, ServerPart, Target};
pub use shelf::Shelf;
pub use signature::{Signer, TRUSTED_KEYS, TrustedKeys};

/// Names of the two files that describe a release, beside its packages.
pub const MANIFEST_FILE: &str = "manifest.json";
pub const SIGNATURE_FILE: &str = "manifest.sig";

#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("This program knows no key to check updates with.")]
    NoKey,
    #[error("The signature does not belong to a known key.")]
    Signature,
    #[error("The release description is not valid: {0}")]
    Manifest(&'static str),
    #[error("The file does not have the size that was published.")]
    Size,
    #[error("The file does not have the content that was published.")]
    Content,
    #[error("The file could not be read: {0}")]
    Read(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Refused>;
