//! Read-only access to the photo archive, through the listing that the server uses too.
use super::{
    Result,
    model::{Facts, Seen},
};
use muselens_media::{
    library::inventory::{self, Inventory},
    storage::FilesystemArchive,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use uuid::Uuid;

/// Made by Synology and macOS beside the photos. Never part of the collection.
const SYSTEM: &[&str] = &["@eadir", "#recycle", "#snapshot", ".muselens-trash"];
fn skipped(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("._") || SYSTEM.contains(&name.to_ascii_lowercase().as_str())
}

/// The source of truth. It is never written.
pub(crate) struct Archive {
    files: FilesystemArchive,
}
impl Archive {
    /// The mounted archive with this identity, or an error.
    pub(crate) fn mounted(root: &Path, id: Uuid) -> Result<Self> {
        let archive = Self {
            files: FilesystemArchive {
                staging_root: root.to_owned(),
                archive_root: root.to_owned(),
                archive_uuid: id,
                require_mount: true,
            },
        };
        archive.prove()?;
        Ok(archive)
    }
    /// The live mount has this identity.
    pub(crate) fn prove(&self) -> Result<()> {
        Inventory::open(&self.files)?;
        Ok(())
    }
    /// Every photo by relative path, and the number of other files. Links, unknown entries
    /// and folders that cannot be read stop the run.
    pub(crate) fn walk(&self) -> Result<(BTreeMap<String, Seen>, usize)> {
        let listing = Inventory::open(&self.files)?.list("", skipped)?;
        inventory::complete(&listing.unread_folders)?;
        if listing.strange > 0 || listing.photos.values().any(|seen| !seen.regular) {
            return Err("archive contains a link, a special file or an unknown name".into());
        }
        let files = listing
            .photos
            .into_iter()
            .map(|(path, found)| Ok((path, seen(found)?)))
            .collect::<Result<_>>()?;
        Ok((files, listing.others))
    }
    /// Read one photo once and derive everything the library stores about it.
    fn inspect(&self, path: &str, expected: Seen) -> Result<Facts> {
        let inventory = Inventory::open(&self.files)?;
        let found = inventory.look(path)?.filter(|(actual, _)| actual == path);
        let photo = match found {
            Some((_, found)) if seen(found)? == expected => inventory.read(path, found)?,
            _ => None,
        };
        let photo = photo.ok_or("file changed while reading")?;
        Ok(Facts {
            seen: expected,
            identity: photo.identity,
            row: photo.row,
        })
    }
}
fn seen(found: inventory::Seen) -> Result<Seen> {
    Ok(Seen {
        size: i64::try_from(found.stamp.size)?,
        mtime_ns: found.stamp.modified_ns,
    })
}
pub(crate) fn inspect_all(
    archive: &Archive,
    work: &[(&String, Seen)],
    workers: usize,
) -> (HashMap<String, Facts>, usize) {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(HashMap::with_capacity(work.len()));
    let failed = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((path, state)) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match archive.inspect(path, *state) {
                        Ok(facts) => {
                            found
                                .lock()
                                .expect("no poisoned worker")
                                .insert((*path).clone(), facts);
                        }
                        Err(_) => {
                            failed.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    });
    (
        found.into_inner().expect("workers finished"),
        failed.into_inner(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn walk_skips_control_and_system_entries_only() {
        const SENTINEL: &str = ".instagram-archive-id";
        const TEMPORARY: &str = ".instagram-tmp";
        let root = tempfile::tempdir().unwrap();
        let archive = Archive {
            files: FilesystemArchive {
                staging_root: root.path().into(),
                archive_root: root.path().into(),
                archive_uuid: Uuid::new_v4(),
                require_mount: false,
            },
        };
        std::fs::create_dir_all(root.path().join("이름/하위")).unwrap();
        std::fs::create_dir(root.path().join(TEMPORARY)).unwrap();
        std::fs::create_dir(root.path().join("이름/@eaDir")).unwrap();
        for name in [
            "이름/하위/a.JPG",
            "이름/note.txt",
            "이름/._a.jpg",
            "이름/@eaDir/thumb.jpg",
        ] {
            std::fs::write(root.path().join(name), b"x").unwrap();
        }
        let id = archive.files.archive_uuid.to_string();
        std::fs::write(root.path().join(SENTINEL), id).unwrap();
        let (files, other) = archive.walk().unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["이름/하위/a.JPG"]);
        assert_eq!(other, 1);
        std::os::unix::fs::symlink("note.txt", root.path().join("이름/link.jpg")).unwrap();
        assert!(archive.walk().is_err());
        std::fs::remove_file(root.path().join("이름/link.jpg")).unwrap();
        let path = "이름/하위/a.JPG".to_owned();
        let (read, failed) = inspect_all(&archive, &[(&path, files[&path])], 1);
        assert_eq!((read[&path].identity.byte_size, failed), (1, 0));
        std::fs::write(root.path().join(&path), b"changed").unwrap();
        assert_eq!(inspect_all(&archive, &[(&path, files[&path])], 1).1, 1);
        let mounted = Archive::mounted(root.path(), archive.files.archive_uuid);
        assert!(mounted.is_err(), "a folder is no mount");
    }
}
