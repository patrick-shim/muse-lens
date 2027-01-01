//! Durable, descriptor-bound movement of complete Journal3 checkpoints.
mod checkpoint;
use checkpoint::{Checkpoint, MoveStage, relocate};

use crate::{
    base::error::{Error, Kind, Result},
    platform::{Directory, FileStamp, PrivateDirectory, Stamp},
    records::journal::{State, StateLock, parse_state},
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// Far more than anyone leaves unfinished, also when the long rest cuts a visit to each of many
/// profiles short. A claim names them all and has room for no more than about 800. Ended work is
/// not kept, see [`OwnedRuns::discard`].
pub const MAX_SAVED_RUNS: usize = 768;
const CURRENT: &str = "protocol-outbox.json";
const SAVED: &str = "saved-runs";
const ASIDE: &str = "retry-recovery";
const MAX_BYTES: u64 = 1_048_576;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub campaign_id: Uuid,
    pub job_id: Option<Uuid>,
}
impl Identity {
    pub fn matches(self, state: &State) -> bool {
        state.campaign.as_ref().is_some_and(|campaign| {
            campaign.campaign_id == self.campaign_id
                && campaign.job.as_ref().map(|job| job.job_id) == self.job_id
        })
    }
}

pub struct Snapshot {
    pub current: State,
    pub saved: Vec<State>,
}

/// Holding this object prevents another campaign owner from executing or moving
/// checkpoints. Read-only discovery never creates the lock, directory or journal.
pub struct OwnedRuns {
    _owner: Option<StateLock>,
    root: Directory,
    path: PathBuf,
}
impl OwnedRuns {
    pub fn acquire(path: &Path) -> Result<Self> {
        let root = Directory::open(path, false)?;
        root.private()?;
        let owner = StateLock::acquire(&path.join("campaign-run.lock"), true, Duration::ZERO)?;
        Ok(Self {
            _owner: Some(owner),
            root,
            path: path.to_owned(),
        })
    }
    pub fn read(path: &Path) -> Result<Self> {
        let root = Directory::open(path, false)?;
        root.private()?;
        let owner = if exists(&root, "campaign-run.lock")? {
            Some(StateLock::acquire(
                &path.join("campaign-run.lock"),
                false,
                Duration::ZERO,
            )?)
        } else {
            // Every executable campaign creates its global lock before any
            // checkpoint. Missing lock beside persisted work is unsafe.
            if exists(&root, CURRENT)? || exists(&root, SAVED)? {
                return Err(Error::new(Kind::SavedRunRefused));
            }
            None
        };
        Ok(Self {
            _owner: owner,
            root,
            path: path.to_owned(),
        })
    }
    /// See [`set_damaged_aside`]. Without an owner there is nothing yet.
    pub fn set_damaged_aside(&self) -> Result<usize> {
        match self._owner {
            Some(_) => set_damaged_aside(&self.path),
            None => Ok(0),
        }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let current = match self.current_file()? {
            Some(checkpoint) => checkpoint.state,
            None => State::default(),
        };
        let mut saved = Vec::new();
        if let Some(directory) = self.saved_directory(false)? {
            let mut names = directory.entries(MAX_SAVED_RUNS + 1)?;
            if names.len() > MAX_SAVED_RUNS {
                return Err(Error::new(Kind::SavedRunLimit));
            }
            names.sort();
            // The file manager of a computer leaves hidden files of its own.
            names.retain(|name| !hidden(name));
            for name in names {
                let id = filename_identity(&name)?;
                let checkpoint = Checkpoint::read(&directory, &name)?;
                if checkpoint
                    .state
                    .campaign
                    .as_ref()
                    .map(|campaign| campaign.campaign_id)
                    != Some(id)
                    || current
                        .campaign
                        .as_ref()
                        .is_some_and(|campaign| campaign.campaign_id == id)
                {
                    return Err(Error::new(Kind::SavedRunRefused));
                }
                saved.push(checkpoint.state);
            }
        }
        self.root.private()?;
        Ok(Snapshot { current, saved })
    }
    /// Puts the work of one profile aside, so that another one can be chosen at any moment. A
    /// request that a stop cut off goes with it: its record stays in the file, and is settled with
    /// the server when the work goes on, exactly as if it had never been moved. Nothing is asked
    /// or told here. A server that still counts the browser of this work as running lets the next
    /// work wait until that lease ends.
    ///
    /// `authorized` was read while the global owner remained held. Re-read and bind its
    /// bytes/inode before the no-clobber move.
    pub fn save(&self, expected: Identity, authorized: &State) -> Result<()> {
        self.save_with(expected, authorized, |_| Ok(()))
    }
    fn save_with(
        &self,
        expected: Identity,
        authorized: &State,
        fault: impl FnMut(MoveStage) -> Result<()>,
    ) -> Result<()> {
        let checkpoint = self.current_file()?.ok_or_else(refused)?;
        if !expected.matches(&checkpoint.state) || &checkpoint.state != authorized {
            return Err(refused());
        }
        let snapshot = self.snapshot()?;
        if snapshot.saved.len() >= MAX_SAVED_RUNS {
            return Err(Error::new(Kind::SavedRunLimit));
        }
        let destination = self.saved_directory(true)?.ok_or_else(refused)?;
        relocate(
            &self.root,
            OsStr::new(CURRENT),
            &destination,
            OsStr::new(&format!("{}.json", expected.campaign_id)),
            checkpoint,
            fault,
        )
    }
    pub fn restore(&self, expected: Identity, authorized: &State) -> Result<()> {
        self.restore_with(expected, authorized, |_| Ok(()))
    }
    fn restore_with(
        &self,
        expected: Identity,
        authorized: &State,
        fault: impl FnMut(MoveStage) -> Result<()>,
    ) -> Result<()> {
        let directory = self.saved_directory(false)?.ok_or_else(refused)?;
        let name = format!("{}.json", expected.campaign_id);
        let checkpoint = Checkpoint::read(&directory, OsStr::new(&name))?;
        if !expected.matches(&checkpoint.state) || &checkpoint.state != authorized {
            return Err(refused());
        }
        self.snapshot()?;
        // Only an empty or a finished checkpoint makes room. No unfinished campaign can be
        // overwritten.
        if let Some(current) = self.current_file()? {
            if !reclaimable(&current.state) {
                return Err(refused());
            }
            current.verify(&self.root, OsStr::new(CURRENT))?;
            self.root.remove_file(OsStr::new(CURRENT), &current.file)?;
            self.root.private()?;
        }
        relocate(
            &directory,
            OsStr::new(&name),
            &self.root,
            OsStr::new(CURRENT),
            checkpoint,
            fault,
        )
    }
    /// Forgets work that never goes on. The caller read that from the server for exactly this
    /// state.
    pub fn discard(&self, ended: &State) -> Result<()> {
        let id = ended
            .campaign
            .as_ref()
            .map(|campaign| campaign.campaign_id)
            .ok_or_else(refused)?;
        let remove = |directory: &Directory, name: &OsStr| -> Result<bool> {
            if !directory.exists(name)? {
                return Ok(false);
            }
            let checkpoint = Checkpoint::read(directory, name)?;
            if &checkpoint.state != ended {
                return Ok(false);
            }
            checkpoint.verify(directory, name)?;
            directory.remove_file(name, &checkpoint.file)?;
            Ok(true)
        };
        if remove(&self.root, OsStr::new(CURRENT))? {
            return Ok(());
        }
        match self.saved_directory(false)? {
            Some(saved) if remove(&saved, OsStr::new(&format!("{id}.json")))? => Ok(()),
            _ => Err(refused()),
        }
    }
    fn current_file(&self) -> Result<Option<Checkpoint>> {
        if exists(&self.root, CURRENT)? {
            Ok(Some(Checkpoint::read(&self.root, OsStr::new(CURRENT))?))
        } else {
            Ok(None)
        }
    }
    fn saved_directory(&self, create: bool) -> Result<Option<Directory>> {
        if !exists(&self.root, SAVED)? && !create {
            return Ok(None);
        }
        let directory = Directory::open(&self.path.join(SAVED), create)?;
        directory.private()?;
        if create {
            self.root.sync()?;
        }
        self.root.private()?;
        Ok(Some(directory))
    }
}
/// A power cut can leave a file that is empty or cut off. Nobody can go on with it, and it would
/// stop every other run too, so it is kept in a folder beside them. The server still knows the
/// work and gives it out again. Whatever can be read, also of a newer version, stays where it is.
/// The caller holds the lock of the runs. Says how many files were set aside.
pub fn set_damaged_aside(path: &Path) -> Result<usize> {
    let root = Directory::open(path, false)?;
    root.private()?;
    let mut damaged = Vec::new();
    if exists(&root, CURRENT)?
        && let Some(file) = cut_off(&root, OsStr::new(CURRENT))?
    {
        damaged.push((Directory::open(path, false)?, CURRENT.into(), file));
    }
    if exists(&root, SAVED)? {
        let saved = path.join(SAVED);
        for name in Directory::open(&saved, false)?.entries(MAX_SAVED_RUNS + 1)? {
            let directory = Directory::open(&saved, false)?;
            if filename_identity(&name).is_ok()
                && let Some(file) = cut_off(&directory, &name)?
            {
                damaged.push((directory, name, file));
            }
        }
    }
    if damaged.is_empty() {
        return Ok(0);
    }
    let aside = Directory::open(&path.join(ASIDE), true)?;
    aside.private()?;
    root.sync()?;
    for (directory, name, file) in &damaged {
        let kept = format!("damaged-{}.json", Uuid::new_v4());
        directory.rename_file(name, file, &aside, OsStr::new(&kept), false)?;
        aside.sync()?;
        directory.sync()?;
    }
    Ok(damaged.len())
}
/// The file, if what it holds is not even JSON.
fn cut_off(directory: &Directory, name: &OsStr) -> Result<Option<File>> {
    let mut file = directory.open_file(name, false, true)?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(crate::base::error::filesystem)?;
    let whole = bytes.len() as u64 > MAX_BYTES
        || serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_ok();
    Ok((!whole).then_some(file))
}
/// The runs that are kept for later in the folder of the work, by the names of their files.
pub fn kept_campaigns(path: &Path) -> Result<Vec<Uuid>> {
    let root = Directory::open(path, false)?;
    if !exists(&root, SAVED)? {
        return Ok(Vec::new());
    }
    Directory::open(&path.join(SAVED), false)?
        .entries(MAX_SAVED_RUNS + 1)?
        .iter()
        .filter(|name| !hidden(name))
        .map(|name| filename_identity(name))
        .collect()
}
fn hidden(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}
fn refused() -> Error {
    Error::new(Kind::SavedRunRefused)
}
fn exists(directory: &Directory, name: &str) -> Result<bool> {
    directory.exists(OsStr::new(name))
}
fn filename_identity(name: &OsStr) -> Result<Uuid> {
    let name = name.to_str().ok_or_else(refused)?;
    let raw = name.strip_suffix(".json").ok_or_else(refused)?;
    let id = Uuid::parse_str(raw).map_err(|_| refused())?;
    if id.is_nil() || id.to_string() != raw {
        return Err(refused());
    }
    Ok(id)
}
pub fn reclaimable(state: &State) -> bool {
    state
        .campaign
        .as_ref()
        .is_none_or(|campaign| campaign.exhausted && campaign.job.is_none())
}
#[cfg(all(test, unix))]
mod tests;
