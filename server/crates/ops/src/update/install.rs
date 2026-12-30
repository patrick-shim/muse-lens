//! The first server of a computer that has nothing yet, such as a new one after the old one was
//! lost: from the package of a release and the settings, which were put back before.
use super::{
    Host, Installed, Memory,
    docker::{OPERATOR_SETTINGS, SERVER_SETTINGS, value},
    point_to, storage, unpack,
};
use crate::base::{config::DeploymentSettings, filesystem::read_private};
use muselens_core::{Error, Result};
use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

/// The only folder of a release that a server writes to. The database setup keeps its choice.
const DATABASE_SETTINGS: &str = "MUSELENS_DATABASE_SETTINGS_DIR";
/// Folders that a server needs and that hold nothing which could not be made again.
const OWN_FOLDERS: [&str; 4] = [
    "MUSELENS_STAGING_HOST_PATH",
    DATABASE_SETTINGS,
    "MUSELENS_BACKUP_DIR",
    "MUSELENS_IMAGE_EVIDENCE_DIR",
];

pub struct Installation<'a> {
    pub home: &'a Path,
    /// The `server.tar` of the release.
    pub package: &'a Path,
    /// The release of this program, which is in the package too.
    pub installed: Installed,
    /// Identity of the schema that the release works with.
    pub database: &'a str,
    pub host: &'a dyn Host,
}

/// The settings of the operator as they were put back into the home of the server.
pub fn settings_of(home: &Path) -> Result<DeploymentSettings> {
    DeploymentSettings::load(home, &home.join(OPERATOR_SETTINGS))
}

impl Installation<'_> {
    fn updates(&self) -> PathBuf {
        self.home.join("updates")
    }

    /// Whether it can be done here. Changes nothing, and gives the folders that are missing.
    pub async fn look(&self) -> Result<Vec<PathBuf>> {
        if self.updates().join("memory.json").exists() {
            return Err(Error::conflict(
                "A server is installed here already. Its updates go by themselves.",
            ));
        }
        if !self.package.is_file() {
            return Err(Error::invalid("There is no such server package."));
        }
        let missing = self.missing_folders()?;
        if self.host.database().await? != self.database {
            return Err(Error::conflict(
                "The database has another schema than this release. Install the release that the database was last used with.",
            ));
        }
        Ok(missing)
    }

    fn settings(&self) -> Result<String> {
        let mut text = String::new();
        for name in [SERVER_SETTINGS, OPERATOR_SETTINGS] {
            text += &String::from_utf8(read_private(&self.home.join(name), 65_536)?)
                .map_err(|_| Error::invalid("The settings are not text."))?;
            text.push('\n');
        }
        Ok(text)
    }

    fn missing_folders(&self) -> Result<Vec<PathBuf>> {
        let text = self.settings()?;
        let folder = |key: &str| {
            value(&text, key)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .ok_or_else(|| Error::invalid(&format!("{key} names no whole path.")))
        };
        if folder("MUSELENS_UPDATES_DIR")? != self.updates() {
            return Err(Error::invalid(
                "MUSELENS_UPDATES_DIR names another folder than updates in this home. Change it or the home.",
            ));
        }
        // An empty folder in the place of the NAS would look like an archive without photos.
        let archive = folder("MUSELENS_ARCHIVE_HOST_PATH")?;
        if !fs::read_dir(&archive).is_ok_and(|mut inside| inside.next().is_some()) {
            return Err(Error::unavailable(
                "The folder of the photos is not there or empty. Connect the NAS first.",
            ));
        }
        let mut missing = Vec::new();
        for key in OWN_FOLDERS {
            let folder = folder(key)?;
            if !folder.is_dir() {
                missing.push(folder);
            }
        }
        Ok(missing)
    }

    /// The memory of the updater comes last. Until then the same command does it again.
    pub async fn run(&self) -> Result<()> {
        for folder in self.look().await? {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .map_err(|_| Error::unavailable("A folder of the server could not be made."))?;
        }
        let shelf = muselens_release::Shelf::new(&self.updates());
        shelf.prepare().map_err(storage)?;
        let build = self.installed.build;
        let release = self.home.join("releases").join(build.to_string());
        if !release.is_dir() {
            unpack(self.package, &release)
                .map_err(|_| Error::invalid("The server package could not be unpacked."))?;
        }
        self.host.load(&release, build).await?;
        point_to(&self.home.join("current"), &format!("releases/{build}"))?;
        point_to(&self.home.join("bin"), "current/bin")?;
        self.host.start(&release).await.map_err(|_| {
            Error::unavailable(
                "Docker could not start the server. See: docker ps --all, and docker logs with the name of its container. Then do this again.",
            )
        })?;
        if !self.host.works(&release, &self.installed.version).await {
            return Err(Error::unavailable(
                "The server started but does not answer as it should. See its log, then do this again.",
            ));
        }
        self.host
            .record(&release, &self.installed, self.database)
            .await?;
        Memory::new(self.installed.clone()).save(&self.updates())
    }
}
