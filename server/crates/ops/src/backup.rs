//! Full PostgreSQL backups tied to a held, read-only exported snapshot and native evidence.
mod bound;
mod checksum;
pub mod copies;
mod creation;
mod dump;
pub mod kept_settings;
pub mod key_command;
mod manifest;
mod names;
mod publication;
pub mod rehearsal;
pub mod restoring;
mod retention;
pub mod sealing;
mod verification;

use std::{
    ffi::OsString,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use muselens_core::{Error, ErrorKind, Result};
use muselens_postgres::base::{connection::DatabaseRole, schema};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    base::{
        config::DeploymentSettings,
        filesystem::{
            Directory, PendingFile, PublishedFile, open_private, read_private, unchanged,
        },
        process,
    },
    readiness::probes,
};

use checksum::*;
use dump::*;
use manifest::*;
use publication::*;
pub use sealing::Keys;
use verification::*;

pub use creation::{
    MadeBackup, create, create_before_change, create_before_update, create_scheduled,
};
pub use verification::verify;

const MAX_BACKUP_BYTES: u64 = 1024 * 1024 * 1024 * 1024;

#[cfg(test)]
mod tests;
