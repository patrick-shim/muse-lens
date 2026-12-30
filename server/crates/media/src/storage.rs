//! Descriptor-relative durable staging and no-overwrite archive publication.
mod archive;
mod descriptors;
mod folders;
mod mount;
mod owner;
mod probe;
mod publication;
mod room;
mod root;
mod staging;
mod temporary;
#[cfg(feature = "pictures")]
pub mod thumbnails;

use crate::base::bytes::{hash_bytes, hash_reader};
use muselens_core::{
    Error, Result,
    names::{
        archive_path::ArchivePath,
        profiles::{folder_identity, validate_folder_component},
    },
    photos::media::{
        ArchiveCandidate, ArchiveStorage, ArchiveVerificationRequest, ByteIdentity,
        MAX_IMAGE_BYTES, PublicationEvidence, PublicationRequest, PublishedFile, StagedPayload,
    },
};
use rustix::fs::{self as posix, Access, AtFlags, Mode, OFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

pub use archive::FilesystemArchive;
pub(crate) use descriptors::FileState;
use descriptors::*;
pub(crate) use folders::*;
pub use folders::{Entry, Folder, WORK_FOLDER};
use mount::*;
pub use owner::ARCHIVE_OWNER;
use publication::*;
pub use room::room;
use room::*;
pub use root::ARCHIVE_SENTINEL;
pub(crate) use root::VerifiedArchiveRoot;
use root::*;
use staging::*;
pub use staging::{
    StagingStore, UploadPreparation, UploadWriter, staged_ready_keys, verify_staging_root,
};
use temporary::*;

pub(crate) fn io_failure() -> Error {
    Error::unavailable("Filesystem operation could not be completed safely.")
}
fn integrity_failure() -> Error {
    Error::new(
        muselens_core::ErrorKind::Conflict,
        "publication_integrity",
        "Archive publication bytes or live pathname changed.",
    )
}
pub(crate) const ARCHIVE_TEMP_DIRECTORY: &str = ".instagram-tmp";

#[cfg(test)]
mod tests;
