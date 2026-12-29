//! Read-only archive byte proofs with held descriptor and pathname bindings.

use std::{collections::BTreeSet, fs::File, io::Read, os::unix::fs::MetadataExt, path::Path};

use muselens_core::{Error, Result, base::canonical, names::profiles, photos::media::ByteIdentity};
use muselens_media::base::bytes::hash_reader;
use rustix::fs::{Mode, OFlags};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

const MAX_CANDIDATES: usize = 100_000;
const MAX_PATH_BYTES: usize = 4096;
const SENTINEL: &str = ".instagram-archive-id";

pub(crate) struct ArchiveCandidate {
    pub file_instance_id: i64,
    pub relative_directory: String,
    pub filename: String,
    pub identity: ByteIdentity,
}

#[derive(Serialize)]
pub(crate) struct ArchiveFileProof {
    pub file_instance_id: i64,
    pub byte_size: u64,
    pub identity_sha256: String,
    pub binding_sha256: String,
}

#[derive(Serialize)]
pub(crate) struct ArchiveVerification {
    pub files: Vec<ArchiveFileProof>,
    pub total_files: u64,
    pub total_bytes: u64,
}

fn invalid() -> Error {
    Error::invalid("Archive observation candidates or paths are invalid.")
}

fn unavailable() -> Error {
    Error::unavailable("Archive observation could not read its protected filesystem binding.")
}

fn changed() -> Error {
    Error::conflict("Archive observation bytes or filesystem bindings changed.")
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
struct DirectoryBinding {
    device: u64,
    inode: u64,
    uid: u32,
    gid: u32,
    mode: u32,
}

impl DirectoryBinding {
    fn read(file: &File) -> Result<Self> {
        let metadata = file.metadata().map_err(|_| unavailable())?;
        if !metadata.is_dir() {
            return Err(changed());
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            uid: metadata.uid(),
            gid: metadata.gid(),
            mode: metadata.mode(),
        })
    }
}

struct DirectoryEntry {
    name: Option<String>,
    file: File,
    binding: DirectoryBinding,
}

/// Retains every directory used to resolve an archive pathname. Directory
/// timestamps and child counts are deliberately not file-content identities.
struct Directories {
    entries: Vec<DirectoryEntry>,
}

impl Directories {
    fn from_base(base: File, components: &[&str], device: Option<u64>) -> Result<Self> {
        let binding = DirectoryBinding::read(&base)?;
        let mut result = Self {
            entries: vec![DirectoryEntry {
                name: None,
                file: base,
                binding,
            }],
        };
        for component in components {
            let file = File::from(
                rustix::fs::openat(
                    result.file(),
                    *component,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| unavailable())?,
            );
            let binding = DirectoryBinding::read(&file)?;
            if device.is_some_and(|expected| binding.device != expected) {
                return Err(changed());
            }
            result.entries.push(DirectoryEntry {
                name: Some((*component).to_owned()),
                file,
                binding,
            });
        }
        result.verify()?;
        Ok(result)
    }

    fn root(path: &Path) -> Result<Self> {
        let raw = path.to_str().ok_or_else(invalid)?;
        if !raw.starts_with('/') || raw.len() > MAX_PATH_BYTES || raw == "/" {
            return Err(invalid());
        }
        let components = raw[1..].split('/').collect::<Vec<_>>();
        if components.len() > 128
            || components.iter().any(|value| {
                value.is_empty() || [".", ".."].contains(value) || value.contains('\0')
            })
        {
            return Err(invalid());
        }
        let base = File::from(
            rustix::fs::open(
                "/",
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| unavailable())?,
        );
        Self::from_base(base, &components, None)
    }

    fn child(&self, relative: &str) -> Result<Self> {
        let components = relative_components(relative)?;
        Self::from_base(
            self.file().try_clone().map_err(|_| unavailable())?,
            &components,
            Some(self.binding().device),
        )
    }

    fn file(&self) -> &File {
        &self.entries[self.entries.len() - 1].file
    }

    fn binding(&self) -> DirectoryBinding {
        self.entries[self.entries.len() - 1].binding
    }

    fn verify(&self) -> Result<()> {
        for (index, entry) in self.entries.iter().enumerate() {
            if DirectoryBinding::read(&entry.file)? != entry.binding {
                return Err(changed());
            }
            if let Some(name) = &entry.name {
                let current = File::from(
                    rustix::fs::openat(
                        &self.entries[index - 1].file,
                        name.as_str(),
                        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                        Mode::empty(),
                    )
                    .map_err(|_| changed())?,
                );
                if DirectoryBinding::read(&current)? != entry.binding {
                    return Err(changed());
                }
            }
        }
        Ok(())
    }

    fn bindings(&self) -> Vec<DirectoryBinding> {
        self.entries.iter().map(|entry| entry.binding).collect()
    }
}

pub(super) fn relative_components(relative: &str) -> Result<Vec<&str>> {
    if relative.is_empty() || relative.len() > MAX_PATH_BYTES {
        return Err(invalid());
    }
    let components = relative.split('/').collect::<Vec<_>>();
    if components.len() > 64 {
        return Err(invalid());
    }
    for component in &components {
        profiles::validate_folder_component(component).map_err(|_| invalid())?;
    }
    Ok(components)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
struct FileBinding {
    device: u64,
    inode: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    links: u64,
    byte_size: u64,
    mtime_seconds: i64,
    mtime_nanoseconds: i64,
    ctime_seconds: i64,
    ctime_nanoseconds: i64,
}

impl FileBinding {
    fn read(file: &File, device: u64, maximum: u64) -> Result<Self> {
        let metadata = file.metadata().map_err(|_| unavailable())?;
        if !metadata.is_file()
            || metadata.nlink() != 1
            || metadata.dev() != device
            || !(1..=maximum).contains(&metadata.len())
        {
            return Err(changed());
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            uid: metadata.uid(),
            gid: metadata.gid(),
            mode: metadata.mode(),
            links: metadata.nlink(),
            byte_size: metadata.len(),
            mtime_seconds: metadata.mtime(),
            mtime_nanoseconds: metadata.mtime_nsec(),
            ctime_seconds: metadata.ctime(),
            ctime_nanoseconds: metadata.ctime_nsec(),
        })
    }
}

struct BoundFile {
    name: String,
    file: File,
    binding: FileBinding,
    maximum: u64,
}

impl BoundFile {
    fn open(parent: &Directories, name: &str, maximum: u64) -> Result<Self> {
        let file = File::from(
            rustix::fs::openat(
                parent.file(),
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| unavailable())?,
        );
        let binding = FileBinding::read(&file, parent.binding().device, maximum)?;
        let result = Self {
            name: name.to_owned(),
            file,
            binding,
            maximum,
        };
        result.verify(parent)?;
        Ok(result)
    }

    fn verify(&self, parent: &Directories) -> Result<()> {
        parent.verify()?;
        let current = File::from(
            rustix::fs::openat(
                parent.file(),
                self.name.as_str(),
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| changed())?,
        );
        if FileBinding::read(&self.file, parent.binding().device, self.maximum)? != self.binding
            || FileBinding::read(&current, parent.binding().device, self.maximum)? != self.binding
        {
            return Err(changed());
        }
        Ok(())
    }
}

fn validate_candidates(candidates: &[ArchiveCandidate]) -> Result<()> {
    if candidates.len() > MAX_CANDIDATES {
        return Err(invalid());
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for candidate in candidates {
        if candidate.file_instance_id <= 0
            || !ids.insert(candidate.file_instance_id)
            || !paths.insert((&candidate.relative_directory, &candidate.filename))
        {
            return Err(invalid());
        }
        relative_components(&candidate.relative_directory)?;
        profiles::validate_folder_component(&candidate.filename).map_err(|_| invalid())?;
        candidate.identity.validate().map_err(|_| invalid())?;
    }
    Ok(())
}

pub(crate) fn verify(
    root: &Path,
    archive_uuid: Uuid,
    candidates: &[ArchiveCandidate],
) -> Result<ArchiveVerification> {
    validate_candidates(candidates)?;
    if archive_uuid.is_nil() {
        return Err(invalid());
    }
    let root = Directories::root(root)?;
    let mut sentinel = BoundFile::open(&root, SENTINEL, 128)?;
    let mut content = Vec::new();
    sentinel
        .file
        .by_ref()
        .take(129)
        .read_to_end(&mut content)
        .map_err(|_| unavailable())?;
    let recorded_uuid = std::str::from_utf8(&content)
        .ok()
        .and_then(|value| Uuid::parse_str(value.trim()).ok());
    if content.len() > 128 || recorded_uuid != Some(archive_uuid) {
        return Err(changed());
    }
    sentinel.verify(&root)?;
    let mut files = Vec::with_capacity(candidates.len());
    let mut total_bytes = 0_u64;
    for candidate in candidates {
        root.verify()?;
        sentinel.verify(&root)?;
        let parent = root.child(&candidate.relative_directory)?;
        let mut file = BoundFile::open(&parent, &candidate.filename, candidate.identity.byte_size)?;
        if file.binding.byte_size != candidate.identity.byte_size {
            return Err(changed());
        }
        let actual =
            hash_reader(&mut file.file, candidate.identity.byte_size).map_err(|_| changed())?;
        if actual != candidate.identity {
            return Err(changed());
        }
        file.verify(&parent)?;
        root.verify()?;
        sentinel.verify(&root)?;
        total_bytes = total_bytes
            .checked_add(actual.byte_size)
            .ok_or_else(invalid)?;
        files.push(ArchiveFileProof {
            file_instance_id: candidate.file_instance_id,
            byte_size: actual.byte_size,
            identity_sha256: canonical::sha256(&actual)?,
            binding_sha256: canonical::sha256(&json!({
                "archive_uuid": archive_uuid,
                "file_instance_id": candidate.file_instance_id,
                "relative_directory": candidate.relative_directory,
                "filename": candidate.filename,
                "archive_binding": root.binding(),
                "sentinel_binding": sentinel.binding,
                "directory_bindings": parent.bindings(),
                "file_binding": file.binding
            }))?,
        });
    }
    root.verify()?;
    sentinel.verify(&root)?;
    files.sort_by_key(|file| file.file_instance_id);
    Ok(ArchiveVerification {
        total_files: files.len() as u64,
        total_bytes,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    struct Fixture {
        _temporary: tempfile::TempDir,
        root: std::path::PathBuf,
        uuid: Uuid,
    }

    impl Fixture {
        fn new() -> Self {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().canonicalize().unwrap().join("archive");
            fs::create_dir(&root).unwrap();
            let uuid = Uuid::new_v4();
            fs::write(root.join(SENTINEL), format!("{uuid}\n")).unwrap();
            Self {
                _temporary: temporary,
                root,
                uuid,
            }
        }

        fn candidate(&self, id: i64, payload: &[u8]) -> ArchiveCandidate {
            let directory = self.root.join("profile");
            fs::create_dir_all(&directory).unwrap();
            let filename = format!("photo-{id}.jpg");
            fs::write(directory.join(&filename), payload).unwrap();
            ArchiveCandidate {
                file_instance_id: id,
                relative_directory: "profile".into(),
                filename,
                identity: muselens_media::base::bytes::hash_bytes(payload).unwrap(),
            }
        }
    }

    #[test]
    fn verifies_original_triple_hashes_and_stable_identity_sets_without_outputs() {
        let fixture = Fixture::new();
        let candidates = [
            fixture.candidate(2, b"second original"),
            fixture.candidate(1, b"first"),
        ];
        let before = fs::read_dir(&fixture.root).unwrap().count();
        let first = verify(&fixture.root, fixture.uuid, &candidates).unwrap();
        let again = verify(&fixture.root, fixture.uuid, &candidates).unwrap();
        assert_eq!(first.total_files, 2);
        assert_eq!(first.total_bytes, 20);
        assert_eq!(first.files[0].file_instance_id, 1);
        assert_eq!(first.files[1].file_instance_id, 2);
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::to_value(&again).unwrap()
        );
        assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), before);
        let output = serde_json::to_string(&first).unwrap();
        assert!(!output.contains("photo-") && !output.contains("profile"));
        assert!(!output.contains(&candidates[0].identity.sha256));
    }

    #[test]
    fn empty_archive_selection_still_requires_the_bound_sentinel() {
        let fixture = Fixture::new();
        assert_eq!(
            verify(&fixture.root, fixture.uuid, &[])
                .unwrap()
                .total_files,
            0
        );
        assert!(verify(&fixture.root, Uuid::new_v4(), &[]).is_err());
        fs::remove_file(fixture.root.join(SENTINEL)).unwrap();
        assert!(verify(&fixture.root, fixture.uuid, &[]).is_err());
    }

    #[test]
    fn refuses_wrong_size_or_any_of_the_three_hashes() {
        for field in 0..4 {
            let fixture = Fixture::new();
            let mut candidate = fixture.candidate(1, b"original photo");
            match field {
                0 => candidate.identity.byte_size += 1,
                1 => candidate.identity.sha256 = "0".repeat(64),
                2 => candidate.identity.sha512 = "0".repeat(128),
                _ => candidate.identity.blake3 = "0".repeat(64),
            }
            assert!(verify(&fixture.root, fixture.uuid, &[candidate]).is_err());
        }
    }

    #[test]
    fn refuses_lexical_escapes_reserved_names_and_duplicate_identities() {
        let fixture = Fixture::new();
        for directory in [
            "../outside",
            "/outside",
            "profile//child",
            "profile/./child",
            "profile/",
        ] {
            let mut candidate = fixture.candidate(1, b"original");
            candidate.relative_directory = directory.into();
            assert!(verify(&fixture.root, fixture.uuid, &[candidate]).is_err());
        }
        for name in [
            "../outside",
            "one/two.jpg",
            "one\\two.jpg",
            ".instagram-archive-id",
        ] {
            let mut candidate = fixture.candidate(1, b"original");
            candidate.filename = name.into();
            assert!(verify(&fixture.root, fixture.uuid, &[candidate]).is_err());
        }
        let one = fixture.candidate(1, b"original");
        let two = fixture.candidate(1, b"original");
        assert!(verify(&fixture.root, fixture.uuid, &[one, two]).is_err());
    }

    #[test]
    fn refuses_symlinked_ancestors_directories_files_and_sentinel() {
        for component in 0..4 {
            let fixture = Fixture::new();
            let candidate = fixture.candidate(1, b"original");
            let parent = fixture.root.parent().unwrap();
            match component {
                0 => {
                    let alias = parent.join("alias");
                    symlink(parent, &alias).unwrap();
                    assert!(verify(&alias.join("archive"), fixture.uuid, &[candidate]).is_err());
                    continue;
                }
                1 => {
                    fs::rename(fixture.root.join("profile"), parent.join("moved")).unwrap();
                    symlink(parent.join("moved"), fixture.root.join("profile")).unwrap();
                }
                2 => {
                    let path = fixture.root.join("profile").join(&candidate.filename);
                    fs::rename(&path, parent.join("moved")).unwrap();
                    symlink(parent.join("moved"), path).unwrap();
                }
                _ => {
                    fs::rename(fixture.root.join(SENTINEL), parent.join("moved")).unwrap();
                    symlink(parent.join("moved"), fixture.root.join(SENTINEL)).unwrap();
                }
            }
            assert!(verify(&fixture.root, fixture.uuid, &[candidate]).is_err());
        }
    }

    #[test]
    fn refuses_hardlinks_and_nonregular_entries_without_mutation() {
        for kind in 0..3 {
            let fixture = Fixture::new();
            let candidate = fixture.candidate(1, b"original");
            let path = fixture.root.join("profile").join(&candidate.filename);
            if kind == 0 {
                fs::hard_link(&path, fixture.root.join("outside-link")).unwrap();
            } else if kind == 1 {
                fs::remove_file(&path).unwrap();
                fs::create_dir(&path).unwrap();
            } else {
                fs::hard_link(
                    fixture.root.join(SENTINEL),
                    fixture.root.join("sentinel-link"),
                )
                .unwrap();
            }
            assert!(verify(&fixture.root, fixture.uuid, &[candidate]).is_err());
            assert!(path.exists());
        }
    }

    #[test]
    fn bound_file_rejects_same_bytes_at_a_replaced_inode() {
        let fixture = Fixture::new();
        let candidate = fixture.candidate(1, b"original");
        let root = Directories::root(&fixture.root).unwrap();
        let parent = root.child("profile").unwrap();
        let mut bound =
            BoundFile::open(&parent, &candidate.filename, candidate.identity.byte_size).unwrap();
        assert_eq!(
            hash_reader(&mut bound.file, candidate.identity.byte_size).unwrap(),
            candidate.identity
        );
        let path = fixture.root.join("profile").join(&candidate.filename);
        fs::rename(&path, fixture.root.join("moved-original")).unwrap();
        fs::write(&path, b"original").unwrap();
        assert!(bound.verify(&parent).is_err());
    }

    #[test]
    fn held_directory_rejects_renamed_ancestor_and_replaced_profile() {
        for replace_root in [false, true] {
            let fixture = Fixture::new();
            let candidate = fixture.candidate(1, b"original");
            let root = Directories::root(&fixture.root).unwrap();
            let parent = root.child("profile").unwrap();
            let bound = BoundFile::open(&parent, &candidate.filename, candidate.identity.byte_size)
                .unwrap();
            if replace_root {
                fs::rename(
                    &fixture.root,
                    fixture.root.parent().unwrap().join("moved-root"),
                )
                .unwrap();
                fs::create_dir(&fixture.root).unwrap();
                assert!(root.verify().is_err());
            } else {
                fs::rename(
                    fixture.root.join("profile"),
                    fixture.root.join("moved-profile"),
                )
                .unwrap();
                fs::create_dir(fixture.root.join("profile")).unwrap();
                assert!(bound.verify(&parent).is_err());
            }
        }
    }
}
