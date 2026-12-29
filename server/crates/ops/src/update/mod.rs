//! Keeps the server on the latest published release, without anyone at the keyboard.
//!
//! A timer on the host runs one pass every few minutes. A pass looks for a newer release,
//! fetches and checks it, waits until no computer collects, makes a backup, replaces the
//! server and checks it. A server that does not work is replaced by the previous one.
//! Only then do the apps get their packages, so the server is always the first to change.
//!
//! The rules are here. What they act on, GitHub and Docker, is behind two traits.
mod docker;
mod github;
mod install;
mod memory;
#[cfg(test)]
mod tests;

pub use docker::DockerHost;
pub use github::{GitHub, address as releases_address};
pub use install::{Installation, settings_of};
pub use memory::{Installed, Memory};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use memory::{Prepared, Step};
use muselens_core::{
    Error, Result,
    contracts::updates::{NextRelease, UpdateProblem, UpdateState, UpdateStatus},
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
        let candidate = match self.look(&mut memory).await {
            Ok(Some(candidate)) => candidate,
            Ok(None) => return self.tell(&memory, UpdateState::UpToDate, None),
            Err(problem) => {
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
        memory.save(&self.updates())?;
        self.tell(&memory, UpdateState::UpToDate, None)?;
        // What was fetched is still needed for another try.
        if stocked.is_some() {
            self.tidy(&memory).await;
        }
        Ok(())
    }

    /// The published release, signed with a known key, when something is left to do with it: its
    /// server is newer, or the apps do not have theirs.
    async fn look(
        &self,
        memory: &mut Memory,
    ) -> std::result::Result<Option<Candidate>, UpdateProblem> {
        let published = self.releases.latest().await?;
        memory.checked_at = Some(Utc::now());
        memory.forget_passing_problem();
        let Some(published) = published else {
            return Ok(None);
        };
        let manifest = Manifest::open(&published.manifest, &published.signature, &self.keys)
            .map_err(|error| {
                tracing::error!(event="release_refused",detail=%error,"The published release was refused");
                UpdateProblem::NotGenuine
            })?;
        let server = manifest.server();
        let present = memory.installed.build;
        let stock = memory.apps.is_none_or(|apps| apps < manifest.build);
        // An app goes only with a server that is at least the one it was published with.
        if server.build < present || (server.build == present && !stock) {
            return Ok(None);
        }
        let folder = self
            .updates()
            .join("inbox")
            .join(manifest.number().to_string());
        let keep = || -> std::io::Result<()> {
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(MANIFEST_FILE), &published.manifest)?;
            fs::write(folder.join(SIGNATURE_FILE), &published.signature)
        };
        keep().map_err(|_| UpdateProblem::NotFitting)?;
        Ok(Some(Candidate {
            manifest,
            folder,
            server: (server.build > present).then_some(server),
            stock,
        }))
    }

    /// Every file of the release that is needed, each checked, and the server's part unpacked.
    async fn bring(
        &self,
        memory: &Memory,
        candidate: &Candidate,
    ) -> std::result::Result<(), UpdateProblem> {
        let manifest = &candidate.manifest;
        let Some(package) = manifest.package(Target::Server) else {
            return Err(UpdateProblem::NotFitting);
        };
        let next = candidate.server.as_ref();
        let missing: Vec<_> = manifest
            .packages
            .iter()
            .filter(|package| match Target::named(&package.target) {
                Some(Target::Server) => next.is_some(),
                known => candidate.stock && known.is_some(),
            })
            .filter(|package| {
                package
                    .verify(&candidate.folder.join(&package.file))
                    .is_err()
            })
            .collect();
        for package in missing {
            self.tell(memory, UpdateState::Fetching, next)
                .map_err(|_| UpdateProblem::NotFitting)?;
            let path = candidate.folder.join(&package.file);
            let partial = candidate.folder.join(format!("{}.partial", package.file));
            self.releases.fetch(package, &partial).await?;
            if let Err(error) = package.verify(&partial) {
                tracing::error!(event="package_refused",detail=%error,"A package of the release was refused");
                let _ = fs::remove_file(&partial);
                return Err(UpdateProblem::NotGenuine);
            }
            fs::rename(partial, path).map_err(|_| UpdateProblem::NotFitting)?;
        }
        let release = next.map(|server| self.release(server.build));
        if let Some(release) = release.filter(|release| !release.is_dir()) {
            unpack(&candidate.folder.join(&package.file), &release).map_err(|error| {
                tracing::error!(event="package_not_unpacked",detail=%error,"The server package could not be unpacked");
                UpdateProblem::NotFitting
            })?;
        }
        Ok(())
    }

    async fn install_when_possible(
        &self,
        memory: &mut Memory,
        candidate: &Candidate,
        server: &ServerPart,
    ) -> Result<()> {
        let manifest = &candidate.manifest;
        let build = server.build;
        let release = self.release(build);
        let present = self.host.database().await?;
        let changes = match changes_between(&release, &present, &manifest.database) {
            Some(changes) => changes,
            None => {
                memory.refuse(build, UpdateProblem::NotFitting);
                memory.save(&self.updates())?;
                return self.tell(memory, UpdateState::UpToDate, Some(server));
            }
        };
        // Beside a trial of `scripts/try-server.sh` the database can be another one than that of
        // the version to go back to.
        let changing = !changes.is_empty();
        let before = self
            .known_database(memory.installed.build)
            .unwrap_or_else(|| present.clone());
        if before != present && changes_between(&release, &manifest.database, &before).is_none() {
            memory.refuse(build, UpdateProblem::NotFitting);
            memory.save(&self.updates())?;
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }
        if changing && self.shelf().agreed() != Some(build) {
            return self.tell_next(memory, UpdateState::WaitingForOwner, server, true);
        }
        if let Err(error) = self.host.load(&release, build).await {
            tracing::error!(event="update_not_prepared",error_type=%error.code,detail=%error.message,"The new version could not be prepared");
            memory.report(UpdateProblem::NotFitting, Some(build));
            memory.save(&self.updates())?;
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }

        // Without a database change the backup may come before the wait, so that new work
        // is held back for less than a minute.
        if !changing && !self.backed_up(memory, build).await? {
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }
        if !self.wait_for_work(memory, server, changing).await? {
            return Ok(());
        }

        let step = Step {
            from: memory.installed.clone(),
            to: Installed {
                version: server.version.clone(),
                build,
            },
            database_before: before,
            database_after: manifest.database.clone(),
            release: Some(manifest.number()).filter(|number| *number != build),
        };
        self.tell_next(memory, UpdateState::Installing, server, changing)?;
        memory.step = Some(step.clone());
        memory.save(&self.updates())?;
        match self.replace(&step, &changes).await {
            Ok(()) => self.finish(memory, &step).await,
            Err(problem) => {
                self.go_back(memory, &step, Some(problem)).await?;
                self.tell(memory, UpdateState::UpToDate, Some(server))
            }
        }
    }

    async fn backed_up(&self, memory: &mut Memory, build: i64) -> Result<bool> {
        let now = Utc::now();
        let recent = |at: DateTime<Utc>, hours: i64| (now - at).num_hours() < hours;
        if let Some(prepared) = &memory.prepared
            && prepared.build == build
        {
            if prepared.backed_up && recent(prepared.at, BACKUP_HOURS) {
                return Ok(true);
            }
            if !prepared.backed_up && recent(prepared.at, BACKUP_AGAIN_HOURS) {
                return Ok(false);
            }
        }
        let made = self.host.back_up(false).await;
        if let Err(error) = &made {
            tracing::error!(event="backup_failed",error_type=%error.code,detail=%error.message,"The backup before the update failed");
            memory.report(UpdateProblem::BackupFailed, Some(build));
        }
        memory.prepared = Some(Prepared {
            build,
            backed_up: made.is_ok(),
            at: now,
        });
        memory.save(&self.updates())?;
        Ok(made.is_ok())
    }

    /// Hold new work back and wait for the running work, for a while.
    async fn wait_for_work(
        &self,
        memory: &mut Memory,
        server: &ServerPart,
        changing: bool,
    ) -> Result<bool> {
        let build = server.build;
        let since = match memory.held {
            Some((held, since)) if held == build => since,
            _ => Utc::now(),
        };
        let waited = Utc::now() - since;
        if waited.num_hours() >= HOLD_AGAIN_HOURS {
            memory.held = Some((build, Utc::now()));
        } else if waited.num_minutes() >= HOLD_MINUTES {
            // One look without holding anything back.
            self.tell(memory, UpdateState::UpToDate, Some(server))?;
            return self.host.idle().await;
        } else {
            memory.held = Some((build, since));
        }
        memory.save(&self.updates())?;
        let deadline = tokio::time::Instant::now() + self.patience.work;
        loop {
            // Told again each time: the server holds work back only for a living updater.
            self.tell_next(memory, UpdateState::WaitingForWork, server, changing)?;
            // A claim that was already on its way when the server read the note above.
            tokio::time::sleep(self.patience.ask_every).await;
            if self.host.idle().await? {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= deadline {
                return Ok(false);
            }
        }
    }

    async fn replace(
        &self,
        step: &Step,
        changes: &[PathBuf],
    ) -> std::result::Result<(), UpdateProblem> {
        let failed = |what: &str, error: Error| {
            tracing::error!(event="update_step_failed",error_type=%error.code,detail=%error.message,"{what}");
        };
        let release = self.release(step.to.build);
        if !changes.is_empty() {
            let stopped = self.host.stop(&self.release(step.from.build)).await;
            if let Err(error) = stopped {
                failed("The server could not be stopped", error);
                return Err(UpdateProblem::WentBack);
            }
            if let Err(error) = self.host.back_up(true).await {
                failed("The backup before the database change failed", error);
                return Err(UpdateProblem::BackupFailed);
            }
            for change in changes {
                if let Err(error) = self.host.change_database(change).await {
                    failed("The database change failed", error);
                    return Err(UpdateProblem::WentBack);
                }
            }
            if !matches!(self.host.database().await, Ok(now) if now == step.database_after) {
                tracing::error!(
                    event = "update_step_failed",
                    error_type = "wrong_schema",
                    "The changed database is not what the release needs"
                );
                return Err(UpdateProblem::WentBack);
            }
        }
        if let Err(error) = self.host.start(&release).await {
            failed("The new version did not start", error);
            return Err(UpdateProblem::WentBack);
        }
        if !self.host.works(&release, &step.to.version).await {
            tracing::error!(
                event = "update_step_failed",
                error_type = "no_answer",
                "The new version started but does not answer as it should"
            );
            return Err(UpdateProblem::WentBack);
        }
        Ok(())
    }

    async fn finish(&self, memory: &mut Memory, step: &Step) -> Result<()> {
        let build = step.to.build;
        point_to(&self.home.join("current"), &format!("releases/{build}"))?;
        let release = self.release(build);
        let recorded = self
            .host
            .record(&release, &step.to, &step.database_after)
            .await;
        if let Err(error) = recorded {
            // The next release writes its own. The server does not read it.
            tracing::warn!(event="version_not_recorded",error_type=%error.code,detail=%error.message,"The version in the database is the old one");
        }
        memory.finished(step, self.stock(memory, step.release.unwrap_or(build)));
        memory.save(&self.updates())?;
        self.shelf().forget_answers();
        self.tell(memory, UpdateState::UpToDate, None)?;
        self.tidy(memory).await;
        tracing::info!(
            event = "server_updated",
            build = step.to.build,
            "The server runs the new version"
        );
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

    /// Start the previous version again. Without a `problem` nobody is to blame, for
    /// example after a power failure, and the release gets another try.
    async fn go_back(
        &self,
        memory: &mut Memory,
        step: &Step,
        problem: Option<UpdateProblem>,
    ) -> Result<()> {
        let old = self.release(step.from.build);
        let new = self.release(step.to.build);
        let restored = async {
            match self.host.database().await {
                Ok(present) if present != step.database_before => {
                    self.host.stop(&new).await?;
                    // The way back is part of the release that made the change.
                    let back = changes_between(&new, &present, &step.database_before)
                        .ok_or_else(|| Error::conflict("The release has no way back."))?;
                    for change in back {
                        self.host.change_database(&change).await?;
                    }
                }
                Err(error) if step.database_before != step.database_after => return Err(error),
                _ => {}
            }
            // A trial had put its own there, which knows the other database only.
            let program = old.join("bin/muselens-ops");
            let published = program.with_extension("published");
            if published.is_file() {
                fs::rename(&published, &program).map_err(|_| {
                    Error::unavailable("The published program could not be put back.")
                })?;
            }
            if !self.host.works(&old, &step.from.version).await {
                self.host.start(&old).await?;
            }
            if self.host.works(&old, &step.from.version).await {
                Ok(())
            } else {
                Err(Error::unavailable("The previous version does not answer."))
            }
        }
        .await;
        match restored {
            Ok(()) => {
                point_to(
                    &self.home.join("current"),
                    &format!("releases/{}", step.from.build),
                )?;
                memory.went_back(step, problem);
                // Without a problem it goes on soon, and the owner agreed already.
                if problem.is_some() {
                    self.shelf().forget_answers();
                }
            }
            Err(error) => {
                tracing::error!(event="previous_version_failed",error_type=%error.code,detail=%error.message,"The previous version could not be started");
                memory.report(UpdateProblem::NeedsHelp, Some(step.to.build));
            }
        }
        memory.save(&self.updates())
    }

    /// The last pass ended in the middle of a replacement.
    async fn settle(&self, memory: &mut Memory, step: Step) -> Result<()> {
        let new = self.release(step.to.build);
        let old = self.release(step.from.build);
        let deadline = tokio::time::Instant::now() + self.patience.settle;
        loop {
            if self.host.works(&new, &step.to.version).await {
                return self.finish(memory, &step).await;
            }
            let decided = self.host.works(&old, &step.from.version).await;
            if decided || tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(self.patience.ask_every).await;
        }
        let again = memory.needs_help();
        // Twice in the middle of the same release is not a coincidence any more.
        let problem =
            (again || memory.interrupted_before(step.to.build)).then_some(UpdateProblem::WentBack);
        self.go_back(memory, &step, problem).await?;
        self.tell(memory, UpdateState::UpToDate, None)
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
                    changes_database,
                }),
                problem: memory.problem.as_ref().map(|noted| noted.problem),
                problem_build: memory.problem.as_ref().and_then(|noted| noted.build),
                apps: memory.apps,
            })
            .map_err(storage)
    }
}

fn storage(error: muselens_release::Refused) -> Error {
    tracing::error!(event="update_folder_failed",detail=%error,"The update folder cannot be used");
    Error::unavailable("The update folder cannot be used.")
}

/// The scripts that lead from one schema to another, in order. Each is named by the first
/// sixteen characters of the identity before and after it. Empty when nothing has to
/// change, nothing when no way is known.
fn changes_between(release: &Path, from: &str, to: &str) -> Option<Vec<PathBuf>> {
    let folder = release.join("database");
    let short = |identity: &str| identity.get(..16).map(str::to_owned);
    let (mut at, to) = (short(from)?, short(to)?);
    let known: Vec<(String, String, PathBuf)> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (before, after) = name.strip_suffix(".sql")?.split_once('-')?;
            Some((before.to_owned(), after.to_owned(), entry.path()))
        })
        .collect();
    // Shortest way first: breadth over a handful of scripts.
    let mut ways = std::collections::VecDeque::from([Vec::<usize>::new()]);
    let mut seen = std::collections::BTreeSet::from([at.clone()]);
    while let Some(way) = ways.pop_front() {
        if let Some(&last) = way.last() {
            let (_, after, _) = &known[last];
            at.clone_from(after);
        }
        if at == to {
            return Some(way.into_iter().map(|step| known[step].2.clone()).collect());
        }
        for (step, (before, after, _)) in known.iter().enumerate() {
            if *before == at && seen.insert(after.clone()) {
                ways.push_back([way.clone(), vec![step]].concat());
            }
        }
    }
    None
}

/// Unpack plain files and folders only. The signature already vouches for the content,
/// this keeps a mistake in packing from writing anywhere else.
fn unpack(package: &Path, release: &Path) -> std::io::Result<()> {
    let partial = release.with_extension("partial");
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    fs::create_dir_all(&partial)?;
    let mut archive = tar::Archive::new(fs::File::open(package)?);
    archive.set_preserve_mtime(false);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) || !entry.unpack_in(&partial)? {
            return Err(std::io::Error::other("unexpected entry"));
        }
        // The name of the folder says later that all of it is there, also after a power cut.
        fs::File::open(partial.join(entry.path()?))?.sync_all()?;
    }
    fs::File::open(&partial)?.sync_all()?;
    fs::rename(partial, release)?;
    fs::File::open(release.parent().unwrap_or(Path::new(".")))?.sync_all()
}

/// Replace a symbolic link in one step.
fn point_to(link: &Path, target: &str) -> Result<()> {
    let next = link.with_extension("next");
    let _ = fs::remove_file(&next);
    std::os::unix::fs::symlink(target, &next)
        .and_then(|()| fs::rename(&next, link))
        .map_err(|_| Error::unavailable("The current release could not be marked."))
}
