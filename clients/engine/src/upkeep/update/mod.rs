//! The update of this app: fetch the release that the server offers, check it, and replace
//! the installed app while it is closed. The app asks for the first part while it runs.
//! For the second one it starts a copy of this program and ends.
//!
//! Nothing is trusted because the server sent it. See [`muselens_release`].
#[cfg(unix)]
mod bundle;
mod fetch;
mod install;
#[cfg(windows)]
pub(crate) mod setup;

#[cfg(unix)]
pub use bundle::Bundle as Installed;
pub use fetch::{Offer, look};
#[cfg(windows)]
pub(crate) use install::rename;
pub use install::{Install, Last, Machine, Patience, Problem, install, recover};
#[cfg(windows)]
pub use setup::Setup as Installed;

use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// What this app and its updater keep beside the data folder.
#[derive(Clone, Debug)]
pub struct Folder(pub PathBuf);
impl Folder {
    /// The release that is fetched or ready.
    pub fn offer(&self) -> PathBuf {
        self.0.join("offer")
    }
    /// The new version is in place and has to show that it works.
    pub fn trial(&self) -> PathBuf {
        self.0.join("trial.json")
    }
    /// Written by the new version when it starts: its process.
    pub fn running(&self) -> PathBuf {
        self.0.join("running")
    }
    /// Written by the new version when the server answered it: its build.
    pub fn works(&self) -> PathBuf {
        self.0.join("works")
    }
    /// Written by the new version when the owner closed it before that.
    pub fn closed(&self) -> PathBuf {
        self.0.join("closed")
    }
    /// How the last update ended.
    pub fn last(&self) -> PathBuf {
        self.0.join("last.json")
    }
    pub fn lock(&self) -> PathBuf {
        self.0.join("lock")
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok().filter(|bytes| bytes.len() <= 65_536)?;
    serde_json::from_slice(&bytes).ok()
}
/// Readers see the old file or the new one, never a part.
fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, serde_json::to_vec(value)?)?;
    fs::rename(partial, path)
}
/// Also when it is not there.
fn remove(path: &Path) -> io::Result<()> {
    let result = install::patiently(|| match fs::symlink_metadata(path) {
        Ok(kind) if kind.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    });
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(all(test, unix))]
mod tests;
