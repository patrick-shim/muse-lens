//! Where the installed app keeps the login, settings and records of this computer. The app, its
//! caption program and `muselens app` all ask here, so they always mean the same folder.
use super::app_settings::LANGUAGE;
use crate::base::situations::Start;
use muselens_language::{BEFORE, Language};
use std::path::{Path, PathBuf};

/// The data folder of the installed app. Nothing on a system without one.
pub fn installed() -> Option<PathBuf> {
    let from = |name| std::env::var_os(name).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(on_mac(&from("HOME")?))
    } else if cfg!(windows) {
        Some(on_windows(&from("LOCALAPPDATA")?))
    } else {
        None
    }
}
pub fn on_mac(home: &Path) -> PathBuf {
    let support = home.join("Library").join("Application Support");
    support.join("MuseLens")
}
pub fn on_windows(local: &Path) -> PathBuf {
    local.join("MuseLens")
}

/// Chromium cannot open a file on Windows whose whole name is longer than 259 letters, and does
/// not say so. The longest name of the login is 63 letters below the folder
/// (`Chromium\Partitions\instagram-proof-v1\Network\Cookies-journal`); the rest is room to spare.
const LONGEST_ON_WINDOWS: usize = 180;

/// Why the app cannot keep its data in `folder`, seen before anything is written there. The app
/// asks it through the engine and the command line asks here, so both say the same.
pub fn refused(folder: &Path) -> Option<Start> {
    if cfg!(windows) && too_long_on_windows(&folder.to_string_lossy()) {
        Some(Start::FolderTooLong)
    } else if elsewhere(folder) {
        Some(Start::FolderElsewhere)
    } else if closed(folder) {
        Some(Start::FolderClosed)
    } else {
        None
    }
}

/// Windows counts the units of UTF-16.
fn too_long_on_windows(folder: &str) -> bool {
    folder.encode_utf16().count() > LONGEST_ON_WINDOWS
}

/// The folder, or what there is of the way to it.
fn existing(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|part| part.exists())
}

/// Whether this user may write nothing there. The rights alone do not tell it on every system, so
/// it makes an empty file and takes it away again. A full disk is another matter.
fn closed(folder: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, PermissionDenied, ReadOnlyFilesystem};
    let Some(part) = existing(folder) else {
        return false;
    };
    let trial = part.join(format!(".muselens-{}", std::process::id()));
    let made = std::fs::File::create_new(&trial);
    let closed = matches!(&made, Err(error) if matches!(error.kind(), NotADirectory | PermissionDenied | ReadOnlyFilesystem));
    if made.is_ok() {
        // Windows keeps an open file.
        drop(made);
        let _ = std::fs::remove_file(trial);
    }
    closed
}

/// On the disk of another computer. Nobody promises there that only one program writes the login
/// at a time, or that only the owner can read it.
#[cfg(windows)]
fn elsewhere(folder: &Path) -> bool {
    use std::path::{Component, Prefix};
    let shared = |path: &Path| {
        matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        )
    };
    // The whole name of a folder on a drive letter of the network begins with the other computer.
    shared(folder)
        || existing(folder)
            .and_then(|part| part.canonicalize().ok())
            .is_some_and(|whole| shared(&whole))
}
#[cfg(target_os = "macos")]
fn elsewhere(folder: &Path) -> bool {
    /// `MNT_LOCAL` of `sys/mount.h`: the volume is a disk of this computer.
    const LOCAL: u32 = 0x1000;
    existing(folder)
        .and_then(|part| rustix::fs::statfs(part).ok())
        .is_some_and(|volume| volume.f_flags & LOCAL == 0)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn elsewhere(_: &Path) -> bool {
    false
}

/// How this computer reaches the server.
pub fn connection(folder: &Path) -> PathBuf {
    folder.join("data").join("client").join("bootstrap.toml")
}
/// Where the app and the programs beside it write what they did.
pub fn logs(folder: &Path) -> PathBuf {
    folder.join("Operations").join("logs")
}

/// The language that the app speaks, once it has run. One that ran before there was a choice
/// keeps the language that it had then.
pub fn language(folder: &Path) -> Option<Language> {
    let kept = std::fs::read(settings(folder)).ok()?;
    let kept: serde_json::Value = serde_json::from_slice(&kept).ok()?;
    let settings = kept["settings"].as_object()?;
    match settings.get(LANGUAGE) {
        Some(held) => Language::named(held["value"].as_str()?),
        None => (!settings.is_empty()).then_some(BEFORE),
    }
}
/// What the app keeps of its settings.
fn settings(folder: &Path) -> PathBuf {
    folder.join("Chromium").join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_long_folder_is_refused_before_the_login_would_be_lost() {
        let login = r"\Chromium\Partitions\instagram-proof-v1\Network\Cookies-journal";
        assert!(LONGEST_ON_WINDOWS + login.len() < 260);
        let folder = |letters| format!(r"C:\{}", "가".repeat(letters - 3));
        assert!(!too_long_on_windows(&folder(LONGEST_ON_WINDOWS)));
        assert!(too_long_on_windows(&folder(LONGEST_ON_WINDOWS + 1)));
        // One such letter counts as two.
        assert!(too_long_on_windows(
            &"📷".repeat(LONGEST_ON_WINDOWS / 2 + 1)
        ));
    }

    #[test]
    fn the_language_of_the_app_is_read_from_what_it_keeps() {
        let here = std::env::temp_dir().join(format!("app-language-{}", std::process::id()));
        fs::create_dir_all(settings(&here).parent().unwrap()).unwrap();
        assert_eq!(language(&here), None);
        for (kept, expected) in [
            (
                r#"{"settings":{"language":{"value":"en"}}}"#,
                Some(Language::English),
            ),
            (
                r#"{"settings":{"language":{"value":"ko"}}}"#,
                Some(Language::Korean),
            ),
            (r#"{"settings":{"language":{"value":"fr"}}}"#, None),
            (
                r#"{"settings":{"theme":{"value":"dark"}}}"#,
                Some(Language::Korean),
            ),
            (r#"{"settings":{}}"#, None),
            ("[", None),
        ] {
            fs::write(settings(&here), kept).unwrap();
            assert_eq!(language(&here), expected, "{kept}");
        }
        fs::remove_dir_all(here).unwrap();
    }

    #[test]
    fn a_folder_of_this_computer_is_fine_also_before_it_is_there() {
        let here = std::env::temp_dir();
        assert_eq!(refused(&here), None);
        assert_eq!(refused(&here.join("not there yet").join("MuseLens")), None);
    }

    #[test]
    fn a_folder_that_takes_no_files_is_refused_and_left_as_it_is() {
        let here = std::env::temp_dir().join(format!("app-closed-{}", std::process::id()));
        fs::create_dir_all(&here).unwrap();
        assert_eq!(refused(&here), None);
        assert_eq!(fs::read_dir(&here).unwrap().count(), 0);
        // Rights stop no administrator, so a file stands where the folder should be.
        let file = here.join("MuseLens");
        fs::write(&file, "mine").unwrap();
        for folder in [file.clone(), file.join("deeper")] {
            assert_eq!(refused(&folder), Some(Start::FolderClosed), "{folder:?}");
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
        fs::remove_dir_all(here).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_of_another_computer_is_refused() {
        for folder in [r"\\nas\home\MuseLens", r"\\?\UNC\nas\home\MuseLens"] {
            assert_eq!(refused(Path::new(folder)), Some(Start::FolderElsewhere));
        }
    }
}
