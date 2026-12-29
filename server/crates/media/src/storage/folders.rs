//! Folders of the mounted archive: found under the spelling they have there, opened without
//! following a link, and read as the server lists them now.
use super::*;
use muselens_core::{ErrorKind, names::photo_names::collision_key};
use rustix::io::Errno;

/// Holds files only while they move. Nothing cleans it by age.
pub const WORK_FOLDER: &str = ".muselens-work";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub inode: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Folder {
    /// With the spelling of the folder on the NAS.
    Open {
        folder: String,
        entries: Vec<Entry>,
    },
    Missing,
    /// Something that is no folder has this name.
    Blocked,
}

/// One name without a separator. Names that the owner gave can be unusual.
pub(crate) fn component(name: &str) -> Result<&str> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\0']) {
        return Err(Error::invalid("The archive path is invalid."));
    }
    Ok(name)
}

pub(crate) fn denied() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "archive_access",
        "The archive does not allow this change.",
    )
}

/// Errors that stay the same without somebody changing the archive.
pub(crate) fn refused(error: Errno) -> bool {
    [
        Errno::PERM,
        Errno::ACCESS,
        Errno::MLINK,
        Errno::NOTSUP,
        Errno::OPNOTSUPP,
        Errno::XDEV,
        Errno::NAMETOOLONG,
        Errno::INVAL,
    ]
    .contains(&error)
}

pub(crate) fn failure(error: Errno) -> Error {
    if refused(error) {
        denied()
    } else {
        io_failure()
    }
}

pub(crate) fn sync(directory: &File) -> Result<()> {
    directory.sync_all().map_err(|_| io_failure())
}

pub(crate) fn open_directory(parent: &File, name: &str) -> std::result::Result<File, Errno> {
    posix::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
}

/// The names that the server lists now. The entry number belongs to the name itself. A
/// file that is opened by its name can come from the memory of the mount instead.
pub(crate) fn entries(directory: &File) -> Result<Vec<Entry>> {
    let mut found = Vec::new();
    for entry in posix::Dir::read_from(directory).map_err(|_| io_failure())? {
        let entry = entry.map_err(|_| io_failure())?;
        if let Ok(name) = entry.file_name().to_str()
            && !matches!(name, "." | "..")
        {
            found.push(Entry {
                name: name.to_owned(),
                inode: entry.ino(),
            });
        }
    }
    Ok(found)
}

pub(crate) enum Opened {
    Folder(File, String),
    Missing,
    Blocked,
}

/// Opens a folder without following links. A folder that is missing under this exact name
/// is found in another case or Unicode form, so that no second one appears beside it.
pub(crate) fn open_folder(root: &VerifiedArchiveRoot, path: &str, create: bool) -> Result<Opened> {
    let mut directory = root.directory.try_clone().map_err(|_| io_failure())?;
    let mut actual: Vec<String> = Vec::new();
    for part in path.split('/').filter(|_| !path.is_empty()) {
        component(part)?;
        let mut name = part.to_owned();
        let mut opened = open_directory(&directory, part);
        if matches!(opened, Err(Errno::NOENT)) {
            let key = collision_key(part);
            let same = |entry: &Entry| collision_key(&entry.name) == key;
            if let Some(entry) = entries(&directory)?.into_iter().find(same) {
                name = entry.name;
            } else if create {
                // The owner can look into the trash. Emptying it needs more rights there.
                let mode = if part == WORK_FOLDER { 0o700 } else { 0o755 };
                let mode = Mode::from_raw_mode(mode);
                match posix::mkdirat(&directory, part, mode) {
                    Ok(()) => sync(&directory)?,
                    Err(Errno::EXIST) => (),
                    Err(error) => return Err(failure(error)),
                }
            } else {
                return Ok(Opened::Missing);
            }
            opened = open_directory(&directory, &name);
        }
        let child = match opened {
            Ok(child) => child,
            Err(Errno::NOTDIR | Errno::LOOP) => return Ok(Opened::Blocked),
            Err(error) => return Err(failure(error)),
        };
        root.mount.check_file(&child)?;
        directory = child;
        actual.push(name);
    }
    Ok(Opened::Folder(directory, actual.join("/")))
}

impl FilesystemArchive {
    /// What the server lists now. Proves the mount and the sentinel, as every look does.
    pub(crate) fn read_folder(&self, folder: &str) -> Result<Folder> {
        let mut root = self.verified_root(self.archive_uuid)?;
        let found = match open_folder(&root, folder, false)? {
            Opened::Folder(directory, folder) => Folder::Open {
                entries: entries(&directory)?,
                folder,
            },
            Opened::Missing => Folder::Missing,
            Opened::Blocked => Folder::Blocked,
        };
        root.verify()?;
        Ok(found)
    }
}
