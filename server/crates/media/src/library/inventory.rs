//! What is on the NAS now: the files of one folder or of the whole archive, and what a
//! photo contains. Everything is read from one proven mount, and nothing is written.
//!
//! The comparison with the database is in `muselens_core::archive::archive_plan`. The check before a
//! collection and the scanner both look through this module.
use crate::{
    base::bytes::hash_bytes,
    pictures::{decoder::NativeImageInspector, perceptual},
    storage::{
        ARCHIVE_OWNER, ARCHIVE_SENTINEL, ARCHIVE_TEMP_DIRECTORY, FileState, FilesystemArchive,
        Opened, VerifiedArchiveRoot, io_failure, open_folder,
    },
};
use muselens_core::{
    Error, ErrorKind, Result,
    archive::archive_plan::Stamp,
    base::limits::ARCHIVE_FOLDER_UNREADABLE,
    names::photo_names::TRASH_FOLDER,
    photos::media::{ByteIdentity, ImageInspector, VerifiedImageMetadata},
};
use rustix::fs::{self as posix, FileType};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

const SUFFIXES: &[&str] = &["jpg", "jpeg", "png", "webp", "heic", "heif", "avif"];
const MAXIMUM_PIXELS: u64 = 200_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub stamp: Stamp,
    /// When the NAS changed anything about the file, also its name.
    pub changed_ns: i64,
    /// False for a link or another thing that is no file.
    pub regular: bool,
}
impl From<FileState> for Seen {
    fn from(state: FileState) -> Self {
        Self {
            stamp: Stamp {
                size: state.size,
                modified_ns: state.mtime_ns,
            },
            changed_ns: state.ctime_ns,
            regular: state.is_regular(),
        }
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// Everything with the name of a photo, by its path below the archive.
    pub photos: BTreeMap<String, Seen>,
    /// What is in these folders is unknown.
    pub unread_folders: Vec<String>,
    /// Files that are no photos.
    pub others: usize,
    /// Links, special files and names that no database can hold. A link
    /// with the name of a photo is among the photos instead.
    pub strange: usize,
}
/// The paths of all photos, without looking at any file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub photos: Vec<String>,
    pub unread_folders: Vec<String>,
}
/// The bytes of one photo and everything that the library stores about them.
#[derive(Clone, Debug)]
pub struct Photo {
    pub identity: ByteIdentity,
    /// A row for `inventory::write_photos`.
    pub row: Value,
}
impl Photo {
    pub fn is_decoded(&self) -> bool {
        self.row["metadata_error"].is_null()
    }
}
/// Which names a walk leaves out, by their path below the archive. That is
/// `archive_plan::is_skipped` unless a tool has its own rule.
pub type Skip = fn(&str) -> bool;

/// The archive on one proven mount.
pub struct Inventory {
    root: VerifiedArchiveRoot,
}
impl Inventory {
    pub fn open(archive: &FilesystemArchive) -> Result<Self> {
        let root = archive.verified_root(archive.archive_uuid)?;
        Ok(Self { root })
    }
    /// Prove that it is still the same mount with the same sentinel. Ask after a listing,
    /// because an archive that went away looks empty.
    pub fn verify(&mut self) -> Result<()> {
        self.root.verify()
    }
    /// How the NAS spells this folder of a profile. None: it is not there.
    pub fn spelled(&mut self, folder: &str) -> Result<Option<String>> {
        let spelled = self.root.spelled_folder(folder)?;
        self.verify()?;
        Ok(spelled)
    }
    /// The photos below a folder, or in the whole archive for an empty path. A folder that
    /// does not exist is empty.
    pub fn list(&mut self, folder: &str, skip: Skip) -> Result<Listing> {
        let mut listing = Listing::default();
        let mut unread = Vec::new();
        self.walk(folder, skip, None, &mut unread, |root, parent, entry| {
            match entry {
                Found::Photo { path, name } => {
                    // It may have gone away after its name was read.
                    if let Some(seen) = look(root, parent, name)? {
                        listing.photos.insert(path, seen);
                    }
                }
                Found::Other => listing.others += 1,
                Found::Strange => listing.strange += 1,
            }
            Ok(())
        })?;
        listing.unread_folders = unread;
        self.verify()?;
        Ok(listing)
    }
    /// All paths of the archive, or None when that takes longer than the deadline.
    pub fn paths(&mut self, skip: Skip, deadline: Instant) -> Result<Option<Paths>> {
        let mut paths = Paths::default();
        let mut unread = Vec::new();
        let complete = self.walk("", skip, Some(deadline), &mut unread, |_, _, entry| {
            if let Found::Photo { path, .. } = entry {
                paths.photos.push(path);
            }
            Ok(())
        })?;
        paths.unread_folders = unread;
        self.verify()?;
        Ok(complete.then_some(paths))
    }
    /// One file, under the path that the NAS shows. None: nothing is there. Ask `verify`
    /// before believing that.
    pub fn look(&self, path: &str) -> Result<Option<(String, Seen)>> {
        let (folder, name) = split(path);
        let (parent, folder) = match open_folder(&self.root, folder, false).map_err(|_| unread())? {
            Opened::Folder(parent, folder) => (parent, folder),
            Opened::Missing => return Ok(None),
            Opened::Blocked => return Err(unread()),
        };
        let seen = look(&self.root, &parent, name).map_err(|_| unread())?;
        Ok(seen.map(|seen| (join(&folder, name), seen)))
    }
    /// The places whose file is in the trash.
    pub fn trash(&mut self) -> Result<HashSet<i64>> {
        let folder = match open_folder(&self.root, TRASH_FOLDER, false)? {
            Opened::Folder(folder, _) => folder,
            // Nothing was thrown away yet, or the owner removed all of it.
            Opened::Missing => {
                self.verify()?;
                return Ok(HashSet::new());
            }
            Opened::Blocked => return Err(unread()),
        };
        let entries = entries(&folder).ok_or_else(unread)?;
        self.verify()?;
        let names = entries.into_iter().filter_map(|(name, _)| name.ok());
        Ok(names.filter_map(|name| name.parse().ok()).collect())
    }
    /// None when the file is not the expected one any more.
    pub fn read(&self, path: &str, expected: Seen) -> Result<Option<Photo>> {
        self.bytes(path, expected)?
            .map(|bytes| describe(&bytes, expected.stamp.modified_ns))
            .transpose()
    }
    /// Only which bytes it has, without a look at the picture.
    pub fn identity(&self, path: &str, expected: Seen) -> Result<Option<ByteIdentity>> {
        self.bytes(path, expected)?
            .map(|bytes| hash_bytes(&bytes))
            .transpose()
    }
    fn bytes(&self, path: &str, expected: Seen) -> Result<Option<Vec<u8>>> {
        let (folder, name) = split(path);
        let Opened::Folder(parent, _) = open_folder(&self.root, folder, false)? else {
            return Ok(None);
        };
        let same = |parent: &File| Ok(look(&self.root, parent, name)? == Some(expected));
        if !expected.regular || !same(&parent)? {
            return Ok(None);
        }
        let mut file = match self.root.open_file(&parent, name) {
            Ok(file) => file,
            Err(error) if error.kind == ErrorKind::Conflict => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|_| io_failure())?;
        if Seen::from(FileState::file(&file)?) != expected
            || bytes.len() as u64 != expected.stamp.size
            || !same(&parent)?
        {
            return Ok(None);
        }
        Ok(Some(bytes))
    }

    /// Calls `visit` for every entry that is not left out. False when time was up.
    fn walk(
        &self,
        folder: &str,
        skip: Skip,
        deadline: Option<Instant>,
        unread: &mut Vec<String>,
        mut visit: impl FnMut(&VerifiedArchiveRoot, &File, Found<'_>) -> Result<()>,
    ) -> Result<bool> {
        let start = match open_folder(&self.root, folder, false) {
            Ok(Opened::Folder(directory, folder)) => (directory, folder),
            Ok(Opened::Missing) => return Ok(true),
            Ok(Opened::Blocked) | Err(_) => {
                unread.push(folder.to_owned());
                return Ok(true);
            }
        };
        // A folder is opened only when it is its turn, because there may be more folders
        // side by side than files that a program may have open.
        let (first, folder) = start;
        let mut pending: Vec<(Rc<File>, Option<String>, String)> =
            vec![(Rc::new(first), None, folder)];
        while let Some((parent, name, folder)) = pending.pop() {
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(false);
            }
            let directory = match name {
                None => parent,
                Some(name) => match self.root.open_directory(&parent, &name) {
                    Ok(directory) => Rc::new(directory),
                    // Deleted or renamed after its name was read.
                    Err(_) if is_gone(&parent, &name) => continue,
                    Err(_) => {
                        unread.push(folder);
                        continue;
                    }
                },
            };
            // A folder counts only as a whole.
            let Some(entries) = entries(&directory) else {
                unread.push(folder);
                continue;
            };
            for (name, kind) in entries {
                // The entry itself cannot be looked at, so its folder is not known.
                let mut cannot_look = || {
                    if unread.last() != Some(&folder) {
                        unread.push(folder.clone());
                    }
                };
                let Ok(name) = name else {
                    visit(&self.root, &directory, Found::Strange)?;
                    continue;
                };
                let path = join(&folder, &name);
                if (folder.is_empty()
                    && [ARCHIVE_SENTINEL, ARCHIVE_OWNER, ARCHIVE_TEMP_DIRECTORY].contains(&&*name))
                    || skip(&path)
                {
                    continue;
                }
                let kind = match kind {
                    FileType::Unknown => match posix::statat(
                        &directory,
                        name.as_str(),
                        posix::AtFlags::SYMLINK_NOFOLLOW,
                    ) {
                        Ok(status) => FileType::from_raw_mode(status.st_mode),
                        Err(rustix::io::Errno::NOENT) => continue,
                        Err(_) => {
                            cannot_look();
                            continue;
                        }
                    },
                    kind => kind,
                };
                if kind == FileType::Directory {
                    pending.push((directory.clone(), Some(name), path));
                } else if is_photo(&name) {
                    let photo = Found::Photo { path, name: &name };
                    if visit(&self.root, &directory, photo).is_err() {
                        cannot_look();
                    }
                } else if kind == FileType::RegularFile {
                    visit(&self.root, &directory, Found::Other)?;
                } else {
                    visit(&self.root, &directory, Found::Strange)?;
                }
            }
        }
        Ok(true)
    }
}
enum Found<'a> {
    Photo { path: String, name: &'a str },
    Other,
    Strange,
}
type Name = std::result::Result<String, ()>;
fn entries(directory: &File) -> Option<Vec<(Name, FileType)>> {
    let mut found = Vec::new();
    for entry in posix::Dir::read_from(directory).ok()? {
        let entry = entry.ok()?;
        if !matches!(entry.file_name().to_bytes(), b"." | b"..") {
            let name = entry.file_name().to_str();
            found.push((name.map(str::to_owned).map_err(|_| ()), entry.file_type()));
        }
    }
    Some(found)
}
fn is_gone(directory: &File, name: &str) -> bool {
    matches!(
        posix::statat(directory, name, posix::AtFlags::SYMLINK_NOFOLLOW),
        Err(rustix::io::Errno::NOENT)
    )
}
fn look(root: &VerifiedArchiveRoot, parent: &File, name: &str) -> Result<Option<Seen>> {
    match root.live_file(parent, name) {
        Ok(state) => Ok(Some(state.into())),
        Err(error) if error.kind == ErrorKind::Conflict => Ok(None),
        Err(error) => Err(error),
    }
}
fn is_photo(name: &str) -> bool {
    let suffix = Path::new(name)
        .extension()
        .and_then(|suffix| suffix.to_str());
    suffix.is_some_and(|suffix| SUFFIXES.contains(&suffix.to_ascii_lowercase().as_str()))
}
fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// Hash and decode a photo once.
pub fn describe(bytes: &[u8], modified_ns: i64) -> Result<Photo> {
    let identity = hash_bytes(bytes)?;
    let mimes: &[&str] = if bytes.starts_with(&[0xff, 0xd8]) {
        &["image/jpeg"]
    } else if bytes.starts_with(b"\x89PNG") {
        &["image/png"]
    } else if bytes.starts_with(b"RIFF") {
        &["image/webp"]
    } else {
        &["image/heic", "image/avif"]
    };
    let metadata = mimes.iter().find_map(|mime| {
        let accepted = [(*mime).to_owned()];
        NativeImageInspector
            .inspect(
                bytes,
                &identity,
                modified_ns,
                mime,
                &accepted,
                MAXIMUM_PIXELS,
            )
            .ok()
    });
    let similar = perceptual::hashes(bytes).ok();
    Ok(Photo {
        row: record(&identity, metadata.as_ref(), similar),
        identity,
    })
}
/// The row of a photo. Without metadata it says that the picture could not be decoded.
pub fn record(
    id: &ByteIdentity,
    metadata: Option<&VerifiedImageMetadata>,
    similar: Option<perceptual::PerceptualHashes>,
) -> Value {
    let mut row = json!({"byte_size":id.byte_size,"sha256":id.sha256,"sha512":id.sha512,"blake3":id.blake3,
        "metadata_error":"Image did not pass strict inspection."});
    if let Some(m) = metadata {
        row = json!({"byte_size":id.byte_size,"sha256":id.sha256,"sha512":id.sha512,"blake3":id.blake3,
            "detected_mime_type":m.detected_mime_type,"image_format":m.image_format,
            "pixel_width":m.pixel_width,"pixel_height":m.pixel_height,
            "display_width":m.display_width,"display_height":m.display_height,
            "color_mode":m.color_mode,"bits_per_channel":m.bits_per_channel,"has_alpha":m.has_alpha,
            "frame_count":m.frame_count,"is_animated":m.is_animated,
            "exif_orientation":m.exif_orientation,"exif_present":m.exif_present,
            "exif_sha256":m.exif_sha256,"icc_profile_sha256":m.icc_profile_sha256,
            "metadata_extractor":m.metadata_extractor,"metadata_extractor_version":m.metadata_extractor_version});
    }
    if let Some(s) = similar {
        for (name, value) in [("phash", s.phash), ("dhash", s.dhash), ("ahash", s.ahash)] {
            row[name] = json!(format!("{value:064b}"));
        }
    }
    row
}
/// A listing that is not complete proves nothing.
pub fn complete(unread_folders: &[String]) -> Result<()> {
    if unread_folders.is_empty() {
        return Ok(());
    }
    Err(unread())
}
fn unread() -> Error {
    Error::new(
        ErrorKind::Unavailable,
        ARCHIVE_FOLDER_UNREADABLE,
        "A folder of the archive could not be read.",
    )
}

#[derive(Clone, Debug)]
pub enum Reading {
    Photo(Box<Photo>),
    /// It is not the expected file any more.
    Changed,
    /// It cannot be read, or it is no photo of a size that the library takes.
    Unusable,
}
/// Reads files with several threads, the first ones first. What is not in the answer was not
/// read before the deadline. An error says that the archive went away.
pub fn read_all(
    archive: &FilesystemArchive,
    files: &[(String, Seen)],
    threads: usize,
    deadline: Instant,
) -> Result<HashMap<String, Reading>> {
    each(
        archive,
        files,
        threads,
        deadline,
        |inventory, path, seen| match inventory.read(path, seen) {
            Ok(Some(photo)) => Reading::Photo(Box::new(photo)),
            Ok(None) => Reading::Changed,
            Err(_) => Reading::Unusable,
        },
    )
}
/// The bytes of a file that should not have changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reread {
    Bytes(ByteIdentity),
    /// It changed after it was listed, so the next check reads it.
    Changed,
    Unreadable,
}
/// Like [`read_all`], for the check of files that did not change.
pub fn reread_all(
    archive: &FilesystemArchive,
    files: &[(String, Seen)],
    threads: usize,
    deadline: Instant,
) -> Result<HashMap<String, Reread>> {
    each(
        archive,
        files,
        threads,
        deadline,
        |inventory, path, seen| match inventory.identity(path, seen) {
            Ok(Some(identity)) => Reread::Bytes(identity),
            Ok(None) => Reread::Changed,
            Err(_) => Reread::Unreadable,
        },
    )
}
fn each<T: Send>(
    archive: &FilesystemArchive,
    files: &[(String, Seen)],
    threads: usize,
    deadline: Instant,
    read: impl Fn(&Inventory, &str, Seen) -> T + Sync,
) -> Result<HashMap<String, T>> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut inventory = Inventory::open(archive)?;
        let mut found = Vec::new();
        while Instant::now() < deadline
            && let Some((path, seen)) = files.get(next.fetch_add(1, Ordering::Relaxed))
        {
            found.push((path.clone(), read(&inventory, path, *seen)));
        }
        inventory.verify()?;
        Ok(found)
    };
    std::thread::scope(|scope| {
        let threads = threads.min(files.len());
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let mut all = HashMap::with_capacity(files.len());
        for thread in threads {
            let found: Result<Vec<_>> = thread
                .join()
                .map_err(|_| Error::internal("A reader of the archive stopped."))?;
            all.extend(found?);
        }
        Ok(all)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_core::archive::archive_plan::is_skipped;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
    };
    use uuid::Uuid;

    struct Nas {
        root: tempfile::TempDir,
        archive: FilesystemArchive,
    }
    impl Nas {
        fn new(files: &[(&str, &[u8])]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let archive = FilesystemArchive {
                staging_root: root.path().into(),
                archive_root: root.path().into(),
                archive_uuid: Uuid::new_v4(),
                require_mount: false,
            };
            let nas = Self { root, archive };
            nas.write(
                ARCHIVE_SENTINEL,
                nas.archive.archive_uuid.to_string().as_bytes(),
            );
            for (path, bytes) in files {
                nas.write(path, bytes);
            }
            nas
        }
        fn at(&self, path: &str) -> PathBuf {
            self.root.path().join(path)
        }
        fn write(&self, path: &str, bytes: &[u8]) {
            fs::create_dir_all(self.at(path).parent().unwrap()).unwrap();
            fs::write(self.at(path), bytes).unwrap();
        }
        fn open(&self) -> Inventory {
            Inventory::open(&self.archive).unwrap()
        }
    }
    fn picture() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3, 2, image::Rgb([9, 9, 9])))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_listing_has_the_photos_of_one_folder_and_all_below_it() {
        let nas = Nas::new(&[
            ("김/1.JPG", b"one"),
            ("김/하위/2.webp", b"four"),
            ("김/메모.txt", b"x"),
            ("김/.숨김.jpg", b"x"),
            ("김/@eaDir/1.JPG", b"x"),
            ("이/3.png", b"x"),
        ]);
        symlink("1.JPG", nas.at("김/link.jpg")).unwrap();
        symlink("하위", nas.at("김/link")).unwrap();
        let listing = nas.open().list("김", is_skipped).unwrap();
        let photos: Vec<_> = listing
            .photos
            .iter()
            .map(|(path, seen)| (path.as_str(), seen.stamp.size, seen.regular))
            .collect();
        assert_eq!(
            photos,
            [
                ("김/1.JPG", 3, true),
                ("김/link.jpg", 5, false),
                ("김/하위/2.webp", 4, true)
            ]
        );
        assert_eq!((listing.others, listing.strange), (1, 1));
        complete(&listing.unread_folders).unwrap();
        assert_eq!(
            nas.open().list("없음", is_skipped).unwrap(),
            Listing::default()
        );
        let everything = nas.open().list("", is_skipped).unwrap();
        assert_eq!(everything.photos.len(), 4);
    }
    #[test]
    fn a_folder_that_is_a_file_is_not_an_empty_folder() {
        let nas = Nas::new(&[("김", b"x")]);
        let listing = nas.open().list("김", is_skipped).unwrap();
        assert_eq!(listing.unread_folders, ["김"]);
        assert!(complete(&listing.unread_folders).is_err());
    }
    #[test]
    fn an_unreadable_folder_is_named() {
        let nas = Nas::new(&[("김/a.jpg", b"x"), ("김/닫힘/b.jpg", b"x")]);
        let closed = nas.at("김/닫힘");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o0)).unwrap();
        if fs::read_dir(&closed).is_ok() {
            return; // The superuser reads everything.
        }
        let listing = nas.open().list("김", is_skipped).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(listing.unread_folders, ["김/닫힘"]);
    }
    #[test]
    fn an_archive_that_went_away_is_never_an_empty_one() {
        let nas = Nas::new(&[("김/a.jpg", b"x")]);
        let mut inventory = nas.open();
        fs::remove_file(nas.at(ARCHIVE_SENTINEL)).unwrap();
        assert!(inventory.list("김", is_skipped).is_err());
        assert!(inventory.verify().is_err());
        assert!(Inventory::open(&nas.archive).is_err());
    }
    #[test]
    fn all_paths_are_read_within_the_time_or_not_at_all() {
        let nas = Nas::new(&[("김/a.jpg", b"x"), ("이/b.jpg", b"x"), ("이/.c.jpg", b"x")]);
        let later = Instant::now() + std::time::Duration::from_secs(60);
        let mut found = nas.open().paths(is_skipped, later).unwrap().unwrap();
        found.photos.sort();
        assert_eq!(found.photos, ["김/a.jpg", "이/b.jpg"]);
        assert!(
            nas.open()
                .paths(is_skipped, Instant::now())
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn a_look_shows_the_spelling_of_the_folder() {
        let nas = Nas::new(&[("Kim/a.jpg", b"xy")]);
        let inventory = nas.open();
        let (path, seen) = inventory.look("Kim/a.jpg").unwrap().unwrap();
        assert_eq!((path.as_str(), seen.stamp.size), ("Kim/a.jpg", 2));
        assert_eq!(inventory.look("kim/a.jpg").unwrap().unwrap().0, "Kim/a.jpg");
        assert_eq!(inventory.look("Kim/b.jpg").unwrap(), None);
        assert_eq!(inventory.look("Lee/a.jpg").unwrap(), None);
    }
    #[test]
    fn a_photo_is_read_only_while_it_is_the_expected_file() {
        let nas = Nas::new(&[("김/a.png", &picture()), ("김/b.png", b"no picture")]);
        let inventory = nas.open();
        let seen = |path: &str| inventory.look(path).unwrap().unwrap().1;
        let expected = seen("김/a.png");
        let photo = inventory.read("김/a.png", expected).unwrap().unwrap();
        assert_eq!(photo.identity, hash_bytes(&picture()).unwrap());
        assert!(photo.is_decoded() && photo.row["phash"].is_string());
        let other = inventory
            .read("김/b.png", seen("김/b.png"))
            .unwrap()
            .unwrap();
        assert!(!other.is_decoded());
        nas.write("김/a.png", b"changed");
        assert!(inventory.read("김/a.png", expected).unwrap().is_none());
    }
    #[test]
    fn many_files_are_read_until_time_is_up() {
        let nas = Nas::new(&[
            ("a.png", &picture()),
            ("b.png", b"no picture"),
            ("c.png", b""),
        ]);
        let later = Instant::now() + std::time::Duration::from_secs(60);
        let found = nas.open().list("", is_skipped).unwrap().photos;
        let mut files: Vec<_> = found.into_iter().collect();
        files[1].1.stamp.size += 1;
        let read = read_all(&nas.archive, &files, 8, later).unwrap();
        assert!(matches!(read["a.png"], Reading::Photo(_)));
        assert!(matches!(read["b.png"], Reading::Changed));
        assert!(matches!(read["c.png"], Reading::Unusable));
        assert!(
            read_all(&nas.archive, &files, 2, Instant::now())
                .unwrap()
                .is_empty()
        );
        fs::remove_file(nas.at(ARCHIVE_SENTINEL)).unwrap();
        assert!(read_all(&nas.archive, &files, 2, later).is_err());
    }
}
