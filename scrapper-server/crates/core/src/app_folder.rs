//! Where the installed app keeps the login, settings and records of this computer. The app, its
//! caption program and `muselens app` all ask here, so they always mean the same folder.
use std::path::{Path, PathBuf};

/// The data folder of the installed app, and the one that versions before 0.00.13 used. The app
/// moves the second to the first (`scrapper-clients/engine/src/former`). When no computer has
/// a version from before that any more, `former` goes, and only the first is left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFolder {
    pub own: PathBuf,
    pub former: PathBuf,
}

impl AppFolder {
    /// Nothing on a system without an installed app.
    pub fn of_this_computer() -> Option<Self> {
        let from = |name| std::env::var_os(name).map(PathBuf::from);
        if cfg!(target_os = "macos") {
            Some(Self::on_mac(&from("HOME")?))
        } else if cfg!(windows) {
            Some(Self::on_windows(&from("LOCALAPPDATA")?))
        } else {
            None
        }
    }
    pub fn on_mac(home: &Path) -> Self {
        let support = home.join("Library/Application Support");
        Self {
            own: support.join("MuseLens"),
            former: support.join("InstagramScrapper"),
        }
    }
    pub fn on_windows(local: &Path) -> Self {
        Self {
            own: local.join("MuseLens"),
            former: local.join("Neostation").join("Scrapper.Chromium"),
        }
    }
    /// The folder in use now. The former one stays in use until it is moved, for example while
    /// an update still may be undone.
    pub fn in_use(&self) -> &Path {
        // Moving takes one step, so an own folder with something in it is a whole one.
        let whole = std::fs::read_dir(&self.own).is_ok_and(|mut inside| inside.next().is_some());
        if whole || !self.former.is_dir() {
            &self.own
        } else {
            &self.former
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_former_folder_counts_until_it_was_moved() {
        let base = std::env::temp_dir().join(format!("app-folder-{}", std::process::id()));
        let folder = AppFolder::on_mac(&base);
        assert_eq!(folder.in_use(), folder.own);
        fs::create_dir_all(&folder.former).unwrap();
        assert_eq!(folder.in_use(), folder.former);
        // An empty folder holds no login.
        fs::create_dir(&folder.own).unwrap();
        assert_eq!(folder.in_use(), folder.former);
        fs::write(folder.own.join("preferences.json"), "{}").unwrap();
        assert_eq!(folder.in_use(), folder.own);
        fs::remove_dir_all(base).unwrap();
    }
}
