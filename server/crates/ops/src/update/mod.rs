//! Keeps the server on the latest published release, without anyone at the keyboard.
//!
//! A timer on the host runs one pass every few minutes. A pass looks for a newer release,
//! fetches and checks it, waits until no computer collects, makes a backup, replaces the
//! server and checks it. A server that does not work is replaced by the previous one.
//! Only then do the apps get their packages, so the server is always the first to change.
//!
//! The rules are here. What they act on, GitHub (or a folder) and Docker, is behind two traits.
mod docker;
mod finding;
mod folders;
mod github;
mod going_back;
mod install;
mod memory;
mod replacing;
mod shared_folder;
#[cfg(test)]
mod tests;

pub use docker::DockerHost;
pub use github::GitHub;
pub use install::{Installation, settings_of};
pub use memory::{Installed, Memory};
pub use shared_folder::SharedFolder;

use crate::base::config::ReleasesFrom;
use folders::{changes_between, point_to, unpack};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use memory::{Prepared, Step};
use muselens_core::{
    Error, Result,
    contracts::updates::{ComingApp, NextRelease, UpdateProblem, UpdateState, UpdateStatus},
};
use muselens_release::{
    MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE, ServerPart, Shelf, Target, TrustedKeys,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// The published release as it lies at its source. Nothing in it is trusted yet.
pub struct Published {
    pub manifest: Vec<u8>,
    pub signature: String,
}

#[async_trait]
pub trait Releases: Send + Sync {
    /// The latest release, or nothing when none was published for this updater.
    async fn latest(&self) -> std::result::Result<Option<Published>, UpdateProblem>;
    /// Bring one file of the latest release to `path`, going on with a part that is there.
    async fn fetch(&self, package: &Package, path: &Path)
    -> std::result::Result<(), UpdateProblem>;
}

/// The releases of the place that the settings name. `token_file` and `work` are for GitHub.
#[must_use]
pub fn from_place(place: &ReleasesFrom, token_file: PathBuf, work: PathBuf) -> Box<dyn Releases> {
    match place {
        ReleasesFrom::GitHub(address) => Box::new(GitHub {
            address: address.clone(),
            token_file,
            work,
        }),
        ReleasesFrom::Folder(folder) => Box::new(SharedFolder(folder.clone())),
    }
}

/// The machine that runs the server.
#[async_trait]
pub trait Host: Send + Sync {
    /// Make the unpacked release ready to start: its image and its settings.
    async fn load(&self, release: &Path, build: i64) -> Result<()>;
    /// Identity of the schema that the database has now.
    async fn database(&self) -> Result<String>;
    /// Run one change script while the server is stopped.
    async fn change_database(&self, script: &Path) -> Result<()>;
    /// `kept` backups are never removed by a later one.
    async fn back_up(&self, kept: bool) -> Result<()>;
    async fn idle(&self) -> Result<bool>;
    /// The owner lets all work stand still, so nothing is installed.
    async fn stands_still(&self) -> Result<bool>;
    async fn stop(&self, release: &Path) -> Result<()>;
    /// Replace whatever runs by this release and wait until it answers.
    async fn start(&self, release: &Path) -> Result<()>;
    /// Whether exactly this release runs and answers.
    async fn works(&self, release: &Path, version: &str) -> bool;
    /// Write the installed version into the database, for whoever looks there.
    async fn record(&self, release: &Path, installed: &Installed, database: &str) -> Result<()>;
    /// Forget the image of a release that is not needed any more.
    async fn unload(&self, release: &Path);
}

#[derive(Clone, Copy)]
pub struct Patience {
    /// Longest wait for running work within one pass. The next pass goes on waiting.
    pub work: Duration,
    pub ask_every: Duration,
    /// For a version that may still be starting after a power cut.
    pub settle: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            work: Duration::from_secs(8 * 60),
            ask_every: Duration::from_secs(5),
            settle: Duration::from_secs(3 * 60),
        }
    }
}

/// A backup from before the change is good for this long while work is still running.
const BACKUP_HOURS: i64 = 24;
/// A backup that failed is tried again after this long, not in every pass.
const BACKUP_AGAIN_HOURS: i64 = 1;
/// Files that are not the published ones are fetched again after this long.
const FETCH_AGAIN_HOURS: i64 = 1;
/// New work is held back for no longer than this. Then the computers work again for a
/// while, and a release still goes in as soon as nothing happens to run.
const HOLD_MINUTES: i64 = 60;
const HOLD_AGAIN_HOURS: i64 = 4;

pub struct Updater<'a> {
    pub home: PathBuf,
    pub keys: TrustedKeys,
    pub releases: &'a dyn Releases,
    pub host: &'a dyn Host,
    pub patience: Patience,
}

/// A verified release in the inbox.
struct Candidate {
    manifest: Manifest,
    folder: PathBuf,
    /// The server of the release, when it is newer than the present one.
    server: Option<ServerPart>,
    /// The apps do not have the packages of the release yet.
    stock: bool,
}

impl Updater<'_> {
    fn updates(&self) -> PathBuf {
        self.home.join("updates")
    }
    fn shelf(&self) -> Shelf {
        Shelf::new(&self.updates())
    }
    fn release(&self, build: i64) -> PathBuf {
        self.home.join("releases").join(build.to_string())
    }

    /// The database that an installed release knows, when `scripts/try-server.sh` noted it.
    fn known_database(&self, build: i64) -> Option<String> {
        let noted = fs::read_to_string(self.release(build).join("database.identity")).ok()?;
        Some(noted.trim().to_owned()).filter(|identity| !identity.is_empty())
    }

    /// One pass. Its outcome is what it left in the status and in the memory.
    pub async fn pass(&self) -> Result<()> {
        // Says first whether updates are set up here at all.
        Memory::load(&self.updates())?;
        let alone = fs::File::create(self.updates().join("pass.lock"))
            .map_err(|_| Error::unavailable("The update folder cannot be used."))?;
        if alone.try_lock().is_err() {
            return Err(Error::conflict("Another update pass is running."));
        }
        let ended = self.pass_alone().await;
        // A program that is just being started still holds the file, so closing it is not enough.
        let _ = alone.unlock();
        ended
    }
    async fn pass_alone(&self) -> Result<()> {
        let mut memory = Memory::load(&self.updates())?;
        self.shelf().prepare().map_err(storage)?;
        if let Some(step) = memory.step.clone() {
            self.settle(&mut memory, step).await?;
            if memory.step.is_some() {
                return Ok(());
            }
        }
        // The same trouble in every pass would fill the log.
        let before = memory.problem.as_ref().map(|noted| noted.problem);
        let candidate = match self.look(&mut memory).await {
            Ok(Some(candidate)) => candidate,
            Ok(None) => return self.tell(&memory, UpdateState::UpToDate, None),
            Err(problem) => {
                if before != Some(problem) {
                    tracing::warn!(
                        event = "release_not_found",
                        problem = %name(problem),
                        "No published release could be looked at"
                    );
                }
                memory.report(problem, None);
                memory.save(&self.updates())?;
                return self.tell(&memory, UpdateState::UpToDate, None);
            }
        };
        let next = candidate.server.as_ref();
        let build = next.map(|server| server.build);
        if let Some(build) = build.filter(|build| memory.refuses(*build)) {
            // The owner may ask for another try of a release that did not work.
            if self.shelf().agreed() != Some(build) {
                return self.tell(&memory, UpdateState::UpToDate, next);
            }
            memory.allow_again(build);
            memory.save(&self.updates())?;
        }
        let number = candidate.manifest.number();
        let recent = |at: DateTime<Utc>| (Utc::now() - at).num_hours() < FETCH_AGAIN_HOURS;
        let brought = match memory.mismatch {
            Some((bad, at)) if bad == number && recent(at) => Err(UpdateProblem::NotGenuine),
            _ => {
                let brought = self.bring(&memory, &candidate).await;
                memory.mismatch =
                    matches!(brought, Err(UpdateProblem::NotGenuine)).then(|| (number, Utc::now()));
                brought
            }
        };
        match brought {
            Ok(()) => {}
            Err(problem) => {
                if before != Some(problem) {
                    tracing::warn!(
                        event = "release_not_brought",
                        problem = %name(problem),
                        build = number,
                        "The files of the release did not come"
                    );
                }
                memory.report(problem, build);
                memory.save(&self.updates())?;
                return self.tell(&memory, UpdateState::UpToDate, next);
            }
        }
        if let Some(server) = next {
            if self.host.stands_still().await? {
                return self.tell(&memory, UpdateState::UpToDate, next);
            }
            return self
                .install_when_possible(&mut memory, &candidate, server)
                .await;
        }
        let stocked = self.stock(&memory, number);
        memory.apps = stocked.or(memory.apps);
        memory.coming = None;
        memory.save(&self.updates())?;
        self.tell(&memory, UpdateState::UpToDate, None)?;
        // What was fetched is still needed for another try.
        if stocked.is_some() {
            self.tidy(&memory).await;
        }
        Ok(())
    }

    /// Offer the packages of a release to the apps, once its server runs. Gives their build, or
    /// nothing when they have them already. When it fails, a later pass does it again.
    fn stock(&self, memory: &Memory, number: i64) -> Option<i64> {
        let folder = self.updates().join("inbox").join(number.to_string());
        let bytes = fs::read(folder.join(MANIFEST_FILE)).ok()?;
        let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
        if memory.apps.is_some_and(|apps| apps >= manifest.build) {
            return None;
        }
        self.shelf()
            .stock(&manifest, &folder)
            .inspect_err(|error| tracing::warn!(event="packages_not_offered",detail=%error,"The apps do not get their packages yet"))
            .ok()
            .map(|()| manifest.build)
    }

    /// Keep the installed and the previous release, and nothing of older ones.
    async fn tidy(&self, memory: &Memory) {
        let kept = memory.kept();
        self.shelf()
            .keep_only(&memory.apps.into_iter().collect::<Vec<_>>());
        for (folder, images) in [("releases", true), ("updates/inbox", false)] {
            let Ok(entries) = fs::read_dir(self.home.join(folder)) else {
                continue;
            };
            for entry in entries.flatten() {
                let build = entry.file_name().to_string_lossy().parse::<i64>().ok();
                // The inbox of an installed release has done its work.
                if let Some(build) = build
                    && (!images || !kept.contains(&build))
                {
                    if images {
                        self.host.unload(&entry.path()).await;
                    }
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
    }

    fn tell(&self, memory: &Memory, state: UpdateState, next: Option<&ServerPart>) -> Result<()> {
        self.note(memory, state, next, false)
    }
    fn tell_next(
        &self,
        memory: &Memory,
        state: UpdateState,
        next: &ServerPart,
        changes_database: bool,
    ) -> Result<()> {
        self.note(memory, state, Some(next), changes_database)
    }
    fn note(
        &self,
        memory: &Memory,
        state: UpdateState,
        next: Option<&ServerPart>,
        changes_database: bool,
    ) -> Result<()> {
        self.shelf()
            .tell(&UpdateStatus {
                seen_at: Utc::now().into(),
                checked_at: memory.checked_at.map(Into::into),
                state,
                next: next.map(|next| NextRelease {
                    version: next.version.clone(),
                    build: next.build,
                    notes: next.notes.clone(),
                    notes_en: next.notes_en.clone(),
                    changes_database,
                }),
                problem: memory.problem.as_ref().map(|noted| noted.problem),
                problem_build: memory.problem.as_ref().and_then(|noted| noted.build),
                apps: memory.apps,
                coming: memory.coming.clone(),
            })
            .map_err(storage)
    }
}

/// As the status names it.
fn name(problem: UpdateProblem) -> String {
    serde_json::to_value(problem)
        .ok()
        .and_then(|name| name.as_str().map(ToOwned::to_owned))
        .unwrap_or_default()
}

fn storage(error: muselens_release::Refused) -> Error {
    tracing::error!(event="update_folder_failed",detail=%error,"The update folder cannot be used");
    Error::unavailable("The update folder cannot be used.")
}
