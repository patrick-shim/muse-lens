//! What versions before 0.00.13 kept under the names of the earlier apps moves to the names of
//! this one, once: the data folder with the login, the connection, the settings and the caption
//! program, what lies beside it, and how the system knows the caption program.
//!
//! Everything about the former names is here, in `muselens_core::computers::app_folder` and in
//! `desktop/src/main/upkeep/former.ts`. When no computer has such a version any more, all three go.
//!
//! The data folder moves in one step, so there is never a half of it. Each other step looks at
//! what is still there under a former name, so a start that was cut off goes on at the next
//! one. Nothing is ever moved over something that exists.
#[cfg(unix)]
mod mac;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use mac::Mac as Computer;
#[cfg(windows)]
pub use windows::{Pc as Computer, protect_anew};

use crate::{
    app::bootstrap::{self, Bootstrap},
    base::error::{Error, Kind},
    platform::{KeyStore, Keys},
    upkeep::update::Folder,
};
use muselens_core::computers::app_folder::AppFolder;
use serde::Serialize;
use serde_json::Value;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// By this name the system starts the program that writes captions, and the keychain keeps its
/// keys. The former one is [`FORMER_CAPTIONS`].
pub const CAPTIONS: &str = "kr.co.neostation.MuseLens.captions";
pub const FORMER_CAPTIONS: &str = "kr.co.neostation.InstagramScrapper.captions";
/// The caption program in its folder, now and before.
pub(crate) const PROGRAM: [&str; 2] = ["muselens-captions", "scrapper-captions"];

/// What only one system has.
pub trait System {
    /// The program that writes captions ends, and does not start again by itself.
    fn stop_captions(&self) -> io::Result<()>;
    /// It goes on under its former name, as nothing was moved.
    fn captions_again(&self) -> io::Result<()>;
    /// It is known by its new name and place from now on, and no longer by the former ones.
    /// Also for a move that was cut off before this.
    fn name_captions(&self, folder: &AppFolder) -> io::Result<bool>;
    /// Whether that still has to be done.
    fn captions_left(&self) -> bool;
    /// A setting that the system keeps names a file in the former folder.
    fn settings(&self, folder: &AppFolder) -> io::Result<()>;
    /// Remove what only the versions before needed. Says what went. `keys` when the login works
    /// without the key that they kept in the system.
    fn forget(&self, folder: &AppFolder, keys: bool) -> Vec<String>;
}

/// Why the former folder stays in use for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Waits {
    /// The update to this version may still be undone, and the version before needs its folder.
    Update,
    /// The app or its engine still works in it.
    Running,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Look {
    /// The folder to use now.
    pub data: PathBuf,
    /// Something is to be moved, and it can be done now.
    pub due: bool,
    /// Then this is the former folder itself, with the data in it.
    pub moves: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits: Option<Waits>,
    /// Both folders hold something. The own one is used, the other is left as it is.
    pub both: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The caption program did not end.
    Captions,
    /// Another program holds the folder, or the system does not allow the move.
    NotAllowed,
    /// The settings could not be changed, so everything is as it was.
    Settings,
    /// The data moved. The caption program did not come along yet, the next start tries again.
    CaptionsLeft,
    /// The data moved. Some folder beside it did not.
    Beside,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moved {
    pub data: PathBuf,
    /// From where to where, for the log.
    pub moved: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Where the keys of the caption services are. An update that is undone needs them under the
/// former name, so they follow the data folder.
fn caption_keys() -> &'static str {
    match AppFolder::of_this_computer() {
        Some(folder) if folder.in_use() == folder.former => FORMER_CAPTIONS,
        _ => CAPTIONS,
    }
}
/// The key of a caption service. One that was kept under the former name comes along.
pub fn caption_key(account: &str) -> crate::base::error::Result<String> {
    let service = caption_keys();
    let key = Keys::stored(service, account).or_else(|error| {
        let key = Keys::stored(FORMER_CAPTIONS, account).map_err(|_| error)?;
        Keys::store(service, account, &key)?;
        let _ = Keys::remove(FORMER_CAPTIONS, account);
        Ok::<_, Error>(key)
    })?;
    String::from_utf8(key).map_err(|_| Error::new(Kind::Bootstrap))
}
pub fn store_caption_key(account: &str, key: &[u8]) -> crate::base::error::Result<()> {
    Keys::store(caption_keys(), account, key)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
fn holds_something(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut inside| inside.next().is_some())
}
/// A lock that is given back at once. Closing the file is not enough: a program that starts at
/// this moment holds a copy of it until it runs.
struct Locked(File);
impl Locked {
    fn take(file: File) -> std::result::Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }
}
impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
/// Whether a program holds this lock. A lock that nobody ever made is free.
fn held(lock: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).write(true).open(lock) else {
        return false;
    };
    matches!(Locked::take(file), Err(TryLockError::WouldBlock))
}
/// Hold the lock of the updater. Without its folder there is none to hold.
fn still(updates: &Path) -> io::Result<Option<Locked>> {
    if !updates.is_dir() {
        return Ok(None);
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(Folder(updates.to_owned()).lock())?;
    Ok(Some(Locked::take(file)?))
}
/// The locks of the engine.
fn at_work(data: &Path) -> bool {
    let client = data.join("data").join("client");
    let mut folders = vec![client.clone()];
    folders.extend(
        fs::read_dir(client)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path()),
    );
    folders
        .iter()
        .any(|folder| held(&folder.join("campaign-run.lock")))
}

/// What the updater keeps beside the data, and the copies of the data of earlier versions.
fn leftovers(former: &Path) -> Vec<(PathBuf, String)> {
    let (Some(parent), Some(name)) = (former.parent(), former.file_name()) else {
        return Vec::new();
    };
    let name = name.to_string_lossy();
    let mut found: Vec<_> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let suffix = entry.file_name().to_str()?.strip_prefix(&*name)?.to_owned();
            let ours =
                suffix == "-updates" || suffix == "-not-used" || suffix.starts_with("-before-");
            ours.then(|| (entry.path(), suffix))
        })
        .collect();
    found.sort();
    found
}

/// The former folder of an update that is not decided yet. It may be missing for a moment while
/// the updater puts it back.
fn undecided(former: &Path) -> bool {
    let updates = Folder(beside(former, "-updates"));
    // The updater still works for a moment after it has taken the trial away.
    updates.trial().exists() || held(&updates.lock())
}

pub fn look(folder: &AppFolder, system: &impl System) -> Look {
    let AppFolder { own, former } = folder;
    let (whole, earlier) = (holds_something(own), former.is_dir());
    let used = |data: &PathBuf, due, waits| Look {
        data: data.clone(),
        due,
        moves: due && data == former,
        waits,
        both: whole && holds_something(former),
    };
    if whole {
        // The updates of this version use the own folder, so nothing waits for the others.
        let left =
            !leftovers(former).is_empty() || system.captions_left() || earlier || !named(folder);
        return used(own, left && !undecided(former), None);
    }
    if undecided(former) {
        return used(former, false, Some(Waits::Update));
    }
    if !earlier {
        let left = !leftovers(former).is_empty() || system.captions_left() || !named(folder);
        return used(own, left, None);
    }
    if at_work(former) || app_runs(&former.join("Chromium")) {
        return used(former, false, Some(Waits::Running));
    }
    used(former, true, None)
}

/// Chromium names the process that uses its folder. On Windows it holds a file open there,
/// and then the folder cannot be moved.
#[cfg(unix)]
fn app_runs(chromium: &Path) -> bool {
    use rustix::process::{Pid, test_kill_process};
    fs::read_link(chromium.join("SingletonLock"))
        .ok()
        .and_then(|name| name.to_str()?.rsplit_once('-')?.1.parse().ok())
        .and_then(Pid::from_raw)
        .is_some_and(|process| test_kill_process(process).is_ok())
}
#[cfg(windows)]
fn app_runs(chromium: &Path) -> bool {
    // It is there only while the app runs, and nobody else may open it.
    File::open(chromium.join("lockfile"))
        .is_err_and(|error| error.kind() != io::ErrorKind::NotFound)
}

/// In one step, and never over something that is there.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    #[cfg(unix)]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
        if let Some(parent) = to.parent() {
            // The names count only when they are on the disk. Moved it is in any case.
            let _ = File::open(parent).and_then(|parent| parent.sync_all());
        }
        Ok(())
    }
    // Windows refuses a folder that exists by itself. A program that has just ended can hold
    // its files for a moment.
    #[cfg(windows)]
    crate::upkeep::update::rename(from, to)
}

/// These files name another one with its whole path: the connection its key, and two settings
/// the connection.
const NAMED: [&str; 3] = [
    "data/client/bootstrap.toml",
    "preferences.json",
    "Operations/caption-settings.json",
];
/// The file with its new name in it, when it still has the former one.
fn renamed(at: &Path, folder: &AppFolder, file: &str) -> io::Result<Option<(PathBuf, Vec<u8>)>> {
    let path = file
        .split('/')
        .fold(at.to_owned(), |path, part| path.join(part));
    if !path.exists() {
        return Ok(None);
    }
    let failed = || io::Error::other(format!("{file} cannot be read"));
    let bytes = bootstrap::read_regular(&path, 262_144, true).map_err(|_| failed())?;
    let new = |named: &Path| {
        let inside = named.strip_prefix(&folder.former).ok()?;
        Some(folder.own.join(inside))
    };
    let bytes = if file.ends_with(".toml") {
        let text = std::str::from_utf8(&bytes).map_err(|_| failed())?;
        let mut connection: Bootstrap = toml::from_str(text).map_err(|_| failed())?;
        let key = &mut connection.control_plane.token_file;
        let beside = new(key).is_some_and(|named| named.parent() == path.parent());
        let (true, Some(name)) = (beside, key.file_name()) else {
            return Ok(None);
        };
        // The key lies beside it, so without a path it is right in either folder.
        *key = PathBuf::from(name);
        toml::to_string(&connection)
            .map_err(|_| failed())?
            .into_bytes()
    } else {
        let mut value: Value = serde_json::from_slice(&bytes)?;
        let found = ["bootstrapPath", "bootstrap"]
            .into_iter()
            .find_map(|key| Some((key, new(Path::new(value[key].as_str()?))?)));
        let Some((key, named)) = found else {
            return Ok(None);
        };
        value[key] = Value::from(named.to_string_lossy());
        let mut bytes = serde_json::to_vec(&value)?;
        bytes.push(b'\n');
        bytes
    };
    Ok(Some((path, bytes)))
}
/// Whether every file has the new names. One that cannot be read is no reason to move again.
fn named(folder: &AppFolder) -> bool {
    !NAMED
        .iter()
        .any(|file| matches!(renamed(&folder.own, folder, file), Ok(Some(_))))
}
fn settings(folder: &AppFolder) -> io::Result<()> {
    settings_at(&folder.own, folder)
}
/// The files in the folder `at` name the own folder of `folder` instead of the former one.
fn settings_at(at: &Path, folder: &AppFolder) -> io::Result<()> {
    // All are read before the first one changes.
    let changes = NAMED
        .iter()
        .filter_map(|file| renamed(at, folder, file).transpose())
        .collect::<io::Result<Vec<_>>>()?;
    for (path, bytes) in changes {
        bootstrap::atomic_private(&path, &bytes, true)
            .map_err(|_| io::Error::other(format!("{} could not be changed", path.display())))?;
    }
    Ok(())
}

/// To be called when [`look`] said that it is due.
pub fn go(folder: &AppFolder, system: &impl System) -> Moved {
    let AppFolder { own, former } = folder;
    let mut done = Moved {
        data: folder.in_use().to_owned(),
        moved: Vec::new(),
        problem: None,
        why: None,
    };
    let trouble = |done: &mut Moved, problem, error: io::Error| {
        done.problem = Some(problem);
        done.why = Some(error.to_string());
    };
    // Of two starts at the same moment one does all of it.
    let lock = own.with_file_name(".MuseLens-move.lock");
    let one = File::create(&lock).and_then(|file| file.lock().map(|()| file));
    let _one = match one {
        Ok(file) => file,
        Err(error) => {
            trouble(&mut done, Problem::NotAllowed, error);
            return done;
        }
    };
    let look = look(folder, system);
    if look.due {
        if look.data == *former {
            match data(folder, system) {
                Ok(()) => {
                    done.data.clone_from(own);
                    done.moved.push(said(former, own));
                }
                Err((problem, error)) => {
                    done.data.clone_from(former);
                    trouble(&mut done, problem, error);
                }
            }
        }
        if done.data == *own {
            rest(folder, system, &mut done, trouble);
        }
    } else {
        done.data = look.data;
    }
    let _ = fs::remove_file(lock);
    done
}
fn said(from: &Path, to: &Path) -> (String, String) {
    (from.display().to_string(), to.display().to_string())
}

/// The data folder, or everything as it was.
fn data(folder: &AppFolder, system: &impl System) -> Result<(), (Problem, io::Error)> {
    let AppFolder { own, former } = folder;
    // No update begins while the folder moves.
    let _updates = still(&beside(former, "-updates")).map_err(|e| (Problem::NotAllowed, e))?;
    let captions = former.join("Captions").is_dir();
    let again = || {
        if captions && let Err(error) = system.captions_again() {
            eprintln!("The caption program did not go on: {error}");
        }
    };
    if captions && let Err(error) = system.stop_captions() {
        again();
        return Err((Problem::Captions, error));
    }
    // One that somebody started by hand is no concern of the system.
    if held(&former.join("Captions").join("person-check.lock")) {
        again();
        return Err((
            Problem::Captions,
            io::Error::other("Another caption program works"),
        ));
    }
    let back = AppFolder {
        own: former.clone(),
        former: own.clone(),
    };
    // A move that was undone may have been cut off before its names were turned back.
    let _ = settings_at(former, &back);
    // Only an empty folder goes this way.
    let _ = fs::remove_dir(own);
    if let Err(error) = rename(former, own) {
        again();
        return Err((Problem::NotAllowed, error));
    }
    if let Err(error) = settings(folder).and_then(|()| system.settings(folder)) {
        // Without them the app would not find its connection.
        // First the names, so that the former folder never comes back with wrong ones.
        let _ = settings_at(own, &back);
        return match rename(own, former) {
            Ok(()) => {
                again();
                Err((Problem::Settings, error))
            }
            // The next start changes them.
            Err(_) => Ok(()),
        };
    }
    Ok(())
}

/// What a computer may live without for a while. The next start tries again.
fn rest(
    folder: &AppFolder,
    system: &impl System,
    done: &mut Moved,
    trouble: impl Fn(&mut Moved, Problem, io::Error),
) {
    let AppFolder { own, former } = folder;
    // An earlier start may have been cut off just after the folder moved.
    if let Err(error) = settings(folder).and_then(|()| system.settings(folder)) {
        trouble(done, Problem::Settings, error);
    }
    for (from, suffix) in leftovers(former) {
        let mut to = beside(own, &suffix);
        // Two copies of one version: both are kept.
        if suffix != "-updates" && to.exists() {
            to = beside(own, &format!("{suffix}-former"));
        }
        // What the updater keeps is worth nothing twice.
        let result = if suffix == "-updates" && to.exists() {
            fs::remove_dir_all(&from)
        } else {
            rename(&from, &to)
        };
        match result {
            Ok(()) => done.moved.push(said(&from, &to)),
            Err(error) => trouble(done, Problem::Beside, error),
        }
    }
    let folder_of_captions = own.join("Captions");
    let [now, before] = PROGRAM.map(|name| folder_of_captions.join(name));
    let program = if !before.exists() {
        Ok(())
    } else if now.exists() {
        fs::remove_file(&before)
    } else {
        rename(&before, &now)
    };
    match program.and_then(|()| system.name_captions(folder)) {
        Ok(true) => done
            .moved
            .push((FORMER_CAPTIONS.to_owned(), CAPTIONS.to_owned())),
        Ok(false) => {}
        Err(error) => trouble(done, Problem::CaptionsLeft, error),
    }
    // Empty folders say nothing. One with something in it stays.
    let _ = fs::remove_dir(former);
}

/// Once this version works: remove what only the versions before needed.
pub fn forget(folder: &AppFolder, system: &impl System, keys: bool) -> Vec<String> {
    if folder.in_use() != folder.own || undecided(&folder.former) {
        return Vec::new();
    }
    let mut gone = Vec::new();
    // The updater under its former name.
    let updates = beside(&folder.own, "-updates");
    for file in ["scrapper-update", "scrapper-update.exe"].map(|name| updates.join(name)) {
        if fs::remove_file(&file).is_ok() {
            gone.push(file.display().to_string());
        }
    }
    gone.extend(system.forget(folder, keys));
    gone
}

#[cfg(all(test, unix))]
pub(crate) mod tests;
