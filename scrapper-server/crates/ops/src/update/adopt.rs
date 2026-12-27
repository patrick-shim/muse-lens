//! The one time that a server installed by hand is taken over. Afterwards everything that
//! stays from release to release is in the update home, and nothing needs the folder of the
//! release that was installed by hand any more.
use super::{
    Installed, Memory,
    docker::{COMPOSE, RELEASE_SETTINGS, SERVER_SETTINGS, value, write_new},
};
use crate::filesystem::read_private;
use scrapper_core::{Error, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The settings of the operator's programs. The backup and the caption source read them too.
const OPERATOR_SETTINGS: &str = "settings/operator.env";
/// The only folder of a release that a server writes to. The database setup keeps its choice.
const DATABASE_SETTINGS: &str = "SCRAPPER_DATABASE_SETTINGS_DIR";

fn failed(_: std::io::Error) -> Error {
    Error::invalid("The present release could not be copied.")
}

/// Take over a server that was installed by hand: copy its release into the numbered
/// layout, split its settings into the part that stays and the part of the release, bring
/// what they name in the old folder along, and remember what runs. Nothing that runs is
/// touched and the old folder stays as it is. The folder `bin` becomes a link to the programs
/// of the current release and its old content is kept beside it. `updater` is this program,
/// which goes on from there.
pub fn adopt(home: &Path, present: &Path, updater: &Path, installed: Installed) -> Result<()> {
    if home.join("updates/memory.json").exists() {
        return Err(Error::conflict("Updates are already set up here."));
    }
    let text = settings(&present.join(".env"))?;
    let tag = value(&text, "SCRAPPER_IMAGE_TAG")
        .ok_or_else(|| Error::invalid("The present release names no image."))?;
    let updates = home.join("updates");
    let mut staying: String = text
        .lines()
        .filter(|line| !line.starts_with("SCRAPPER_IMAGE_TAG="))
        .filter(|line| !line.starts_with("SCRAPPER_UPDATES_DIR="))
        .map(|line| format!("{line}\n"))
        .collect();
    if value(&text, DATABASE_SETTINGS).is_none() {
        // The default is relative to the release and would point to another folder later.
        let folder = present.join("database-settings");
        staying += &format!("{DATABASE_SETTINGS}={}\n", folder.display());
    }
    let operator = home.join(OPERATOR_SETTINGS);
    let operator_text = operator.exists().then(|| settings(&operator)).transpose()?;

    // All of it is decided before anything is written.
    let mut moving = Moving::new(present, home)?;
    let mut staying = moving.settle(&staying)?;
    let operator_text = operator_text.map(|text| moving.settle(&text)).transpose()?;
    staying += &format!("SCRAPPER_UPDATES_DIR={}\n", updates.display());

    let release = home.join("releases").join(installed.build.to_string());
    fs::create_dir_all(release.join("bin")).map_err(failed)?;
    fs::create_dir_all(home.join("settings")).map_err(failed)?;
    fs::copy(present.join(COMPOSE), release.join(COMPOSE)).map_err(failed)?;
    // The Mac's caption tool starts a program through this folder.
    let programs = home.join("bin");
    for folder in [&programs, &present.join("bin")] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                fs::copy(entry.path(), release.join("bin").join(entry.file_name()))
                    .map_err(failed)?;
            }
        }
    }
    // The programs of the present release may be from before automatic updates.
    fs::copy(updater, release.join("bin/scrapper-ops")).map_err(failed)?;
    moving.bring()?;
    write_new(
        &release.join(RELEASE_SETTINGS),
        &format!("SCRAPPER_IMAGE_TAG={tag}\n"),
    )?;
    write_new(&home.join(SERVER_SETTINGS), &staying)?;
    if let Some(text) = operator_text {
        write_new(&operator, &text)?;
    }
    scrapper_release::Shelf::new(&updates)
        .prepare()
        .map_err(super::storage)?;
    super::point_to(
        &home.join("current"),
        &format!("releases/{}", installed.build),
    )?;
    if programs.is_dir() && !programs.is_symlink() {
        fs::rename(&programs, home.join("bin-before-updates")).map_err(failed)?;
    }
    super::point_to(&programs, "current/bin")?;
    Memory::adopting(installed).save(&updates)
}

fn settings(path: &Path) -> Result<String> {
    String::from_utf8(read_private(path, 65_536)?)
        .map_err(|_| Error::invalid("The settings are not text."))
}

/// Files and folders that settings name inside the old release, and their new places.
struct Moving {
    old: PathBuf,
    new: PathBuf,
    paths: Vec<(PathBuf, PathBuf)>,
}

impl Moving {
    fn new(present: &Path, home: &Path) -> Result<Self> {
        Ok(Self {
            old: fs::canonicalize(present).map_err(failed)?,
            new: home.join("settings"),
            paths: Vec::new(),
        })
    }

    /// The settings with every path into the old release replaced by its new place.
    fn settle(&mut self, text: &str) -> Result<String> {
        text.lines()
            .map(|line| {
                let Some((key, named)) = line.split_once('=').filter(|_| !line.starts_with('#'))
                else {
                    return Ok(format!("{line}\n"));
                };
                let from = Path::new(named);
                if !self.inside(from) {
                    return Ok(format!("{line}\n"));
                }
                // Photos or backups are nothing to copy on the way.
                if !from.is_file() && key != DATABASE_SETTINGS {
                    return Err(Error::invalid(&format!(
                        "{key} names something in the folder of the present release that cannot be brought along. Move it out of there first."
                    )));
                }
                let to = self.place(from)?;
                Ok(format!("{key}={}\n", to.display()))
            })
            .collect()
    }
    /// Also when the way there leads over a link, or when it does not exist yet.
    fn inside(&self, path: &Path) -> bool {
        path.is_absolute()
            && path
                .ancestors()
                .any(|part| fs::canonicalize(part).is_ok_and(|real| real.starts_with(&self.old)))
    }
    fn place(&mut self, from: &Path) -> Result<PathBuf> {
        let name = from
            .file_name()
            .ok_or_else(|| Error::invalid("A setting names no file."))?;
        let to = self.new.join(name);
        let other = self
            .paths
            .iter()
            .any(|(known, place)| *place == to && known != from);
        // One that is there already is from a try that was cut off.
        if other || (from.is_file() && to.exists() && fs::read(from).ok() != fs::read(&to).ok()) {
            return Err(Error::conflict(&format!(
                "Two different files want to be {}.",
                to.display()
            )));
        }
        if !other && !self.paths.iter().any(|(known, _)| known == from) {
            self.paths.push((from.to_owned(), to.clone()));
        }
        Ok(to)
    }
    /// With the rights that they have. The old ones stay.
    fn bring(&self) -> Result<()> {
        for (from, to) in &self.paths {
            if from.is_file() {
                copy(from, to)?;
                continue;
            }
            fs::create_dir_all(to).map_err(failed)?;
            for entry in fs::read_dir(from).into_iter().flatten() {
                let entry = entry.map_err(failed)?;
                copy(&entry.path(), &to.join(entry.file_name()))?;
            }
            if let Ok(old) = fs::metadata(from) {
                fs::set_permissions(to, old.permissions()).map_err(failed)?;
            }
        }
        Ok(())
    }
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let partial = to.with_extension("partial");
    fs::copy(from, &partial)
        .and_then(|_| fs::File::open(&partial)?.sync_all())
        .and_then(|()| fs::rename(&partial, to))
        .map_err(failed)
}
