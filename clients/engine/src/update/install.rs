//! While the app is closed: put the new version in place, start it, and go back to the one
//! before unless the new one reaches the server.
use super::{Folder, read, remove, write};
use chrono::{DateTime, Utc};
use muselens_release::{MANIFEST_FILE, Manifest, SIGNATURE_FILE, Target, TrustedKeys};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant},
};

/// Why an update did not work. The app before it runs again after every one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The package is not the published one, or none for this system.
    NotGenuine,
    NoSpace,
    /// The system does not let the app be replaced.
    NotAllowed,
    /// The system could not install the package.
    NotInstalled,
    /// The new version did not start or ended by itself.
    DidNotStart,
    /// The new version did not reach the server.
    NoServer,
    /// The owner closed the new version before it could reach the server.
    Closed,
}
impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::NoSpace,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::NotAllowed,
            _ => Self::NotInstalled,
        }
    }
}
pub type Step<T = ()> = std::result::Result<T, Problem>;

/// How one system replaces an installed app.
pub trait Machine {
    /// Everything that can fail while the installed app is still untouched.
    fn prepare(&self, package: &Path, build: i64) -> Step;
    /// The new version takes the place of the present one, which is kept.
    fn replace(&self, package: &Path, build: i64) -> Step;
    /// The kept version takes its place again. Does nothing when `build` never got there.
    fn restore(&self, build: i64) -> Step;
    /// While the app may be in pieces, have the system start [`recover`] after a power cut.
    /// Not needed where replacing is one step.
    fn guard(&self, _on: bool) {}
    /// Remove what is not in place.
    fn forget(&self) -> io::Result<()>;
    fn start(&self, arguments: &[&str]) -> io::Result<()>;
    fn alive(&self, process: u32) -> bool;
    /// End a new version that does not work, and wait until it is gone.
    fn stop(&self, process: u32);
}

#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// For the first sign of the new version.
    pub start: Duration,
    /// For its first answer from the server. The system may ask the owner something first.
    pub server: Duration,
    pub look: Duration,
}
impl Default for Patience {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(90),
            server: Duration::from_secs(5 * 60),
            look: Duration::from_secs(1),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Install {
    pub folder: Folder,
    /// The data folder of the app.
    pub data: PathBuf,
    /// Start without a window, because there was none before.
    pub hidden: bool,
    pub patience: Patience,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Trial {
    build: i64,
    version: String,
    /// The copy of the data that the new version makes was there already.
    had_copy: bool,
    data: PathBuf,
    /// The app reads it too: when the power went between two steps, it puts it back.
    copy: PathBuf,
    stage: Stage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Installing,
    Trying,
    GoingBack,
}
/// The app reads this file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub build: i64,
    pub version: String,
    /// None when it was installed.
    pub problem: Option<Problem>,
    pub at: DateTime<Utc>,
    /// How often this build did not work.
    pub failures: u32,
}

/// How many copies of data stay after an update.
const COPIES: usize = 2;

/// `keys` and `target` are those of the running program outside tests. With `resume` the app
/// already runs, and a trial that a power cut interrupted goes on. Returns nothing when
/// there was nothing to do.
pub fn install(
    plan: &Install,
    machine: &impl Machine,
    keys: &TrustedKeys,
    target: Option<Target>,
    present: i64,
    resume: bool,
) -> io::Result<Option<Last>> {
    let lock = File::create(plan.folder.lock())?;
    // A look whether it is held takes it for a moment, too. See `former`.
    for left in (0..10).rev() {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if left == 0 => return Ok(None),
            Err(TryLockError::WouldBlock) => sleep(Duration::from_millis(100)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    let interrupted: Option<Trial> = read(&plan.folder.trial());
    if resume {
        return match interrupted {
            None => Ok(None),
            // The version before runs. Only what is left has to go.
            Some(trial) if trial.build != present => {
                // An installation that was cut off can have damaged it. Then the copy is
                // the only good one, and the next update removes it.
                if trial.stage != Stage::Installing {
                    machine.forget()?;
                }
                Ok(Some(plan.ended(
                    machine,
                    &trial,
                    Some(Problem::NotInstalled),
                )))
            }
            Some(trial) if trial.stage == Stage::GoingBack => {
                let process = read(&plan.folder.running());
                Ok(Some(plan.back(
                    machine,
                    trial,
                    Problem::NotInstalled,
                    process,
                )))
            }
            Some(trial) => {
                // From before the computer was switched off.
                remove(&plan.folder.closed())?;
                Ok(Some(plan.judge(machine, trial)))
            }
        };
    }
    let release = plan.release(keys, target, present);
    let (build, version) = match &release {
        Ok((manifest, _)) => (manifest.build, manifest.version.clone()),
        Err(_) => (0, String::new()),
    };
    let copy = plan.copy(&version);
    let mut trial = Trial {
        build,
        version,
        had_copy: build == 0 || copy.exists(),
        data: plan.data.clone(),
        copy,
        stage: Stage::Installing,
    };
    let ready = release.and_then(|(_, package)| {
        machine.prepare(&package, trial.build)?;
        for note in [
            plan.folder.running(),
            plan.folder.works(),
            plan.folder.closed(),
        ] {
            remove(&note)?;
        }
        write(&plan.folder.trial(), &trial)?;
        machine.guard(true);
        machine.replace(&package, trial.build)?;
        trial.stage = Stage::Trying;
        Ok(write(&plan.folder.trial(), &trial)?)
    });
    Ok(Some(if let Err(problem) = ready {
        plan.back(machine, trial, problem, None)
    } else if plan.start(machine, "--updated").is_err() {
        plan.back(machine, trial, Problem::DidNotStart, None)
    } else {
        plan.judge(machine, trial)
    }))
}

/// Before anybody starts the app after a power cut: put an app that is in pieces back.
/// Whether a whole new version works is for its own start to find out.
pub fn recover(folder: &Folder, machine: &impl Machine) -> io::Result<Option<Last>> {
    let lock = File::create(folder.lock())?;
    lock.lock()?;
    let Some(trial) = read::<Trial>(&folder.trial()).filter(|trial| trial.stage != Stage::Trying)
    else {
        return Ok(None);
    };
    // The system forgets it with each start.
    machine.guard(true);
    let plan = Install {
        folder: folder.clone(),
        data: trial.data.clone(),
        hidden: true,
        patience: Patience::default(),
    };
    if !plan.put_back(machine, &trial) {
        return Ok(None);
    }
    Ok(Some(plan.ended(
        machine,
        &trial,
        Some(Problem::NotInstalled),
    )))
}

impl Install {
    fn release(
        &self,
        keys: &TrustedKeys,
        target: Option<Target>,
        present: i64,
    ) -> Step<(Manifest, PathBuf)> {
        let offer = self.folder.offer();
        let genuine = || -> muselens_release::Result<(Manifest, PathBuf)> {
            let refused = muselens_release::Refused::Manifest("packages");
            let manifest = fs::read(offer.join(MANIFEST_FILE))?;
            let signature = fs::read_to_string(offer.join(SIGNATURE_FILE))?;
            let manifest = Manifest::open(&manifest, &signature, keys)?;
            let package = target.and_then(|target| manifest.package(target));
            let package = package
                .filter(|_| manifest.build > present)
                .ok_or(refused)?;
            let path = offer.join(&package.file);
            package.verify(&path)?;
            Ok((manifest, path))
        };
        genuine().map_err(|error| {
            eprintln!("{error}");
            Problem::NotGenuine
        })
    }
    fn start(&self, machine: &impl Machine, why: &str) -> io::Result<()> {
        let mut arguments = vec![why];
        arguments.push(if self.hidden { "--hidden" } else { "--show" });
        machine.start(&arguments)
    }
    /// Wait until the new version shows that it works.
    fn judge(&self, machine: &impl Machine, trial: Trial) -> Last {
        let began = Instant::now();
        let mut missing = 0;
        loop {
            let build = |path: PathBuf| read::<i64>(&path);
            if build(self.folder.works()) == Some(trial.build) {
                if let Err(error) = machine.forget() {
                    // It is in nobody's way, and the next update removes it.
                    eprintln!("The version before could not be removed: {error}");
                }
                self.tidy_copies();
                return self.ended(machine, &trial, None);
            }
            let process = read::<u32>(&self.folder.running());
            if self.folder.closed().exists() {
                return self.back(machine, trial, Problem::Closed, process);
            }
            match process {
                None if began.elapsed() > self.patience.start => {
                    return self.back(machine, trial, Problem::DidNotStart, None);
                }
                Some(_) if began.elapsed() > self.patience.server => {
                    return self.back(machine, trial, Problem::NoServer, process);
                }
                // Seen gone twice, as it may write that it was closed at this moment.
                Some(process) if !machine.alive(process) => missing += 1,
                _ => missing = 0,
            }
            if missing == 2 {
                return self.back(machine, trial, Problem::DidNotStart, None);
            }
            sleep(self.patience.look);
        }
    }
    /// Return to the version before, with the data that it left.
    fn back(
        &self,
        machine: &impl Machine,
        mut trial: Trial,
        problem: Problem,
        process: Option<u32>,
    ) -> Last {
        eprintln!("The update did not work: {problem:?}");
        if let Some(process) = process {
            machine.stop(process);
        }
        // When it cannot be put back, nothing better is possible than the version there.
        let mut back = true;
        if trial.build != 0 {
            trial.stage = Stage::GoingBack;
            if let Err(error) = write(&self.folder.trial(), &trial) {
                eprintln!("The way back could not be noted: {error}");
            }
            back = self.put_back(machine, &trial);
        }
        let last = self.ended(machine, &trial, Some(problem));
        if (problem != Problem::Closed || !back)
            && let Err(error) = self.start(machine, "--not-updated")
        {
            eprintln!("The app could not be started: {error}");
        }
        last
    }
    /// The data first: the new version simply makes its copy again, while the old one could
    /// not read what the new one made of them.
    fn put_back(&self, machine: &impl Machine, trial: &Trial) -> bool {
        if let Err(error) = self.old_data(trial) {
            eprintln!("The data of before could not be put back: {error}");
        }
        if let Err(error) = machine.restore(trial.build) {
            eprintln!("The version before could not be put back: {error:?}");
            return false;
        }
        let _ = machine.forget();
        true
    }
    /// Nothing here may keep the app from starting again, so a failure is only noted.
    fn ended(&self, machine: &impl Machine, trial: &Trial, problem: Option<Problem>) -> Last {
        let before = read::<Last>(&self.folder.last())
            .filter(|last| last.build == trial.build)
            .map_or(0, |last| last.failures);
        let last = Last {
            build: trial.build,
            version: trial.version.clone(),
            problem,
            at: Utc::now(),
            failures: before + u32::from(!matches!(problem, None | Some(Problem::Closed))),
        };
        // Kept for another try, unless the file itself was the problem.
        let done = problem.is_none() || problem == Some(Problem::NotGenuine);
        for result in [
            remove(&self.folder.trial()),
            if done {
                remove(&self.folder.offer())
            } else {
                Ok(())
            },
            write(&self.folder.last(), &last),
        ] {
            if let Err(error) = result {
                eprintln!("The end of the update could not be noted: {error}");
            }
        }
        machine.guard(false);
        last
    }

    /// The copy that a new version makes of the data before it uses them, named after the
    /// version as the packages write it.
    fn copy(&self, version: &str) -> PathBuf {
        let numbers: Vec<_> = version
            .split('.')
            .map(|part| {
                part.parse::<u32>()
                    .map_or(part.to_owned(), |n| n.to_string())
            })
            .collect();
        beside(&self.data, &format!("-before-{}", numbers.join(".")))
    }
    /// The new version did no work, so what it made of the data is not needed.
    fn old_data(&self, trial: &Trial) -> io::Result<()> {
        let copy = &trial.copy;
        if trial.had_copy || !copy.exists() {
            return Ok(());
        }
        if fs::read_dir(copy)?.next().is_none() {
            // There were no data before.
            return remove(copy);
        }
        let aside = beside(&self.data, "-not-used");
        remove(&aside)?;
        // Gone already when the power went between these two steps.
        if self.data.exists() {
            rename(&self.data, &aside)?;
        }
        if let Err(error) = rename(copy, &self.data) {
            fs::rename(&aside, &self.data)?;
            return Err(error);
        }
        remove(&aside)
    }
    /// Only the last copies stay. Each is as large as the data.
    fn tidy_copies(&self) {
        let (Some(parent), Some(name)) = (self.data.parent(), self.data.file_name()) else {
            return;
        };
        let prefix = format!("{}-before-", name.to_string_lossy());
        let mut copies: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let version = name.strip_prefix(&prefix)?;
                // `former` adds this to a second copy of one version.
                let numbers = version.strip_suffix("-former").unwrap_or(version);
                let numbers = numbers.split('.').map(|part| part.parse().ok());
                Some((numbers.collect::<Option<Vec<u32>>>()?, entry.path()))
            })
            .collect();
        copies.sort();
        copies.truncate(copies.len().saturating_sub(COPIES));
        for (_, copy) in copies {
            let _ = remove(&copy);
        }
    }
}

pub(super) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
/// Windows says it in three ways. A virus scanner holds a new file with a sharing violation
/// (32) or a lock (33), and neither has a kind of its own.
pub(super) fn held(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied || matches!(error.raw_os_error(), Some(32 | 33))
}
/// A program that just ended can hold its files for a moment.
pub(crate) fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match work() {
            Err(error) if cfg!(windows) && held(&error) => {
                sleep(Duration::from_millis(500));
            }
            result => return result,
        }
    }
    work()
}
/// One open file is enough to hold the name of its whole folder.
pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| fs::rename(from, to))
}
