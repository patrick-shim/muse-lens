//! The settings and secrets of the server inside its backup, so that a kept recovery key and one
//! backup are enough for another computer. They are always locked: without a key in use a backup
//! has none. Left out are the recovery keys, as the one that opens this is needed first, and the
//! password that the owner chose on the screen, which is theirs alone: the one of the installation
//! signs in on the other computer.
use super::{sealing::Keys, *};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
};

/// All of them together. The manifest, which carries them, may have a MiB.
const LIMIT: usize = 384 * 1024;
const DATABASE_SETTINGS: &str = "MUSELENS_DATABASE_SETTINGS_DIR";
/// The file with the recovery keys, its lock and what is left of an unfinished one. Then what an
/// interrupted change of any secret left.
const LEFT_OUT: [&str; 2] = ["recovery-keys.", "pending-"];
/// In the folder of the settings that the owner changes on the screen.
const CHOSEN_PASSWORD: &str = "admin_password";

#[derive(Serialize, Deserialize)]
struct Bundle {
    version: u32,
    /// The folder with `operator.env`, where the recovery key belongs too.
    folder: PathBuf,
    files: Vec<Kept>,
}
#[derive(Serialize, Deserialize)]
struct Kept {
    path: PathBuf,
    mode: u32,
    content: String,
}

/// What a backup carries, or nothing when backups are not locked. A backup is no less whole
/// without it, so the caller only tells when this fails.
pub(super) fn collect(settings: &DeploymentSettings, keys: &Keys) -> Result<Option<String>> {
    // Beside the settings of a checkout lies everything else.
    let Some(folder) = settings
        .updates()
        .and_then(|_| settings.environment_file.parent())
    else {
        return Ok(None);
    };
    if keys.locked_to().is_none() {
        return Ok(None);
    }
    let named = settings
        .values
        .iter()
        .filter(|(key, _)| key.ends_with("_FILE"))
        .map(|(_, path)| PathBuf::from(path));
    sealed(folder, named, keys).map(Some)
}
fn sealed(folder: &Path, named: impl Iterator<Item = PathBuf>, keys: &Keys) -> Result<String> {
    let on_screen = on_screen(folder)?;
    let chosen: Vec<_> = on_screen
        .iter()
        .filter_map(|folder| folder.join(CHOSEN_PASSWORD).canonicalize().ok())
        .collect();
    let mut found = BTreeMap::new();
    for path in [folder.to_owned()]
        .into_iter()
        .chain(named)
        .chain(on_screen)
    {
        take(&path, &chosen, &mut found)?;
    }
    let bundle = Bundle {
        version: 1,
        folder: folder.to_owned(),
        files: found
            .into_iter()
            .map(|(path, (mode, content))| Kept {
                path,
                mode,
                content: STANDARD.encode(content),
            })
            .collect(),
    };
    let text = serde_json::to_vec(&bundle).map_err(|_| Error::internal("Encoding failed."))?;
    let mut sealed = keys.seal(Vec::new())?;
    sealed.write_all(&text).map_err(|_| unkept())?;
    let sealed = sealed.finish()?;
    if keys.unlock(&sealed)? != text {
        return Err(unkept());
    }
    Ok(STANDARD.encode(sealed))
}
fn unkept() -> Error {
    Error::unavailable("The settings could not be put into the backup.")
}
/// The folders for the settings that the owner changes on the screen: the usual one and the one
/// that the settings name.
fn on_screen(folder: &Path) -> Result<Vec<PathBuf>> {
    let text = match fs::read_to_string(folder.join("server.env")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|_| unkept())?,
    };
    let named = text
        .lines()
        .filter_map(|line| line.trim().split_once('='))
        .filter(|(key, _)| *key == DATABASE_SETTINGS)
        .map(|(_, value)| PathBuf::from(value.trim_matches(['\'', '"'])));
    Ok([folder.join("database-settings")]
        .into_iter()
        .chain(named)
        .filter(|path| path.is_absolute() && path.exists())
        .collect())
}
/// A file, or everything in a folder. Links are followed only when the settings name them.
fn take(
    path: &Path,
    chosen: &[PathBuf],
    found: &mut BTreeMap<PathBuf, (u32, Vec<u8>)>,
) -> Result<()> {
    let about = fs::metadata(path).map_err(|_| unkept())?;
    if about.is_file() {
        let left_out = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                let name = name.trim_start_matches('.');
                LEFT_OUT.iter().any(|start| name.starts_with(start))
            });
        let chosen = path.canonicalize().is_ok_and(|path| chosen.contains(&path));
        if left_out || chosen || !path.is_absolute() {
            return Ok(());
        }
        let size = |found: &BTreeMap<_, (u32, Vec<u8>)>| -> usize {
            found.values().map(|(_, content)| content.len()).sum()
        };
        if about.len() > LIMIT as u64 {
            return Err(Error::invalid("The settings are too large for a backup."));
        }
        let content = fs::read(path).map_err(|_| unkept())?;
        found.insert(
            path.to_owned(),
            (about.permissions().mode() & 0o777, content),
        );
        if size(found) > LIMIT {
            return Err(Error::invalid("The settings are too large for a backup."));
        }
    } else if about.is_dir() {
        for entry in fs::read_dir(path).map_err(|_| unkept())? {
            let entry = entry.map_err(|_| unkept())?;
            let kind = entry.file_type().map_err(|_| unkept())?;
            if kind.is_file() || kind.is_dir() {
                take(&entry.path(), chosen, found)?;
            }
        }
    }
    Ok(())
}

/// A path that says where it leads: whole, without a way up and with letters that can be shown.
fn plain(path: &Path) -> bool {
    use std::path::Component;
    path.is_absolute()
        && path.components().all(|part| part != Component::ParentDir)
        && path
            .to_str()
            .is_some_and(|path| !path.chars().any(char::is_control))
}
/// The settings of a lost computer, read with the key that its owner kept.
pub struct Returning {
    key: String,
    made_at: DateTime<Utc>,
    bundle: Bundle,
}
/// What a person agrees to, and what was done.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Returned {
    pub folder: PathBuf,
    pub made_at: DateTime<Utc>,
    pub files: Vec<PathBuf>,
    /// Those of them that are not in the folder of the settings. Whoever can write into the folder
    /// of the backups can lock other settings with its public key, so a person looks at these.
    pub outside: Vec<PathBuf>,
    /// These are there already as they were.
    pub there: usize,
}
impl Returning {
    /// `dump` is any copy of a backup. Only its manifest is read.
    pub fn read(dump: &Path, key: &str) -> Result<Self> {
        let mut path = dump.as_os_str().to_owned();
        path.push(".manifest.json");
        let text = fs::read(&path)
            .map_err(|_| Error::unavailable("The manifest beside the backup could not be read."))?;
        let manifest: BackupManifest = serde_json::from_slice(&text)
            .map_err(|_| Error::invalid("The manifest of the backup is invalid."))?;
        let sealed = manifest
            .settings
            .ok_or_else(|| Error::conflict("This backup has no settings in it."))?;
        let damaged = || Error::conflict("The settings in the backup are damaged.");
        let sealed = STANDARD.decode(sealed).map_err(|_| damaged())?;
        let text = Keys::entered(key)?.unlock(&sealed)?;
        let bundle: Bundle = serde_json::from_slice(&text).map_err(|_| damaged())?;
        let mut paths = bundle.files.iter().map(|file| &file.path);
        if bundle.version != 1 || !plain(&bundle.folder) || !paths.all(|path| plain(path)) {
            return Err(damaged());
        }
        Ok(Self {
            key: key.to_owned(),
            made_at: manifest.created_at,
            bundle,
        })
    }
    /// What is missing here. Refuses when a file is there with something else in it.
    fn missing(&self) -> Result<Vec<(&Kept, Vec<u8>)>> {
        let mut missing = Vec::new();
        for file in &self.bundle.files {
            let content = STANDARD
                .decode(&file.content)
                .map_err(|_| Error::conflict("The settings in the backup are damaged."))?;
            match fs::read(&file.path) {
                Ok(there) if there == content => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    missing.push((file, content));
                }
                _ => {
                    return Err(Error::conflict(&format!(
                        "{} is there and differs from the one in the backup. Nothing was changed.",
                        file.path.display()
                    )));
                }
            }
        }
        Ok(missing)
    }
    pub fn plan(&self) -> Result<Returned> {
        let missing = self.missing()?;
        let files: Vec<_> = missing.iter().map(|(file, _)| file.path.clone()).collect();
        Ok(Returned {
            outside: files
                .iter()
                .filter(|path| !path.starts_with(&self.bundle.folder))
                .cloned()
                .collect(),
            folder: self.bundle.folder.clone(),
            made_at: self.made_at,
            there: self.bundle.files.len() - missing.len(),
            files,
        })
    }
    /// Puts back what is missing, each file whole or not at all, and then the key. One that was
    /// cut goes on when it is done again.
    pub fn put_back(self) -> Result<Returned> {
        let done = self.plan()?;
        let failed =
            |path: &Path| Error::unavailable(&format!("{} could not be written.", path.display()));
        for (file, content) in self.missing()? {
            let path = &file.path;
            let folder = path.parent().ok_or_else(|| failed(path))?;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .map_err(|_| failed(folder))?;
            let mut partial = path.as_os_str().to_owned();
            partial.push(".partial");
            let partial = PathBuf::from(partial);
            let write = || -> std::io::Result<()> {
                let _ = fs::remove_file(&partial);
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&partial)?;
                out.write_all(&content)?;
                out.set_permissions(fs::Permissions::from_mode(file.mode & 0o777))?;
                out.sync_all()?;
                fs::rename(&partial, path)?;
                fs::File::open(folder)?.sync_all()
            };
            write().map_err(|_| failed(path))?;
        }
        Keys::in_folder(&self.bundle.folder)?.enter(&self.key)?;
        Ok(done)
    }
}

#[cfg(test)]
mod tests;
