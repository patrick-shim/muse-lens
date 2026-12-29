//! Files, permissions and locks that macOS and Linux share. Every step works on
//! open descriptors, so an exchanged name or a symbolic link is refused.
use super::{FileLock, PrivateDirectory, Stamp};
use crate::base::error::{Error, Kind, Result};
use rustix::fs::{
    AtFlags, FlockOperation, Mode, OFlags, RenameFlags, flock, fstat, open, openat, renameat_with,
    statat,
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::{
        fd::OwnedFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, Path},
    time::{Duration, Instant},
};
pub const KEY_LIMIT: usize = 8192;

pub fn absolute(path: &Path) -> Result<()> {
    let bytes = path.as_os_str().as_bytes();
    if !bytes.starts_with(b"/") {
        return Err(Error::new(Kind::Bootstrap));
    }
    // Path::components normalizes `.` and repeated separators. Reject the raw
    // spelling before using components for descriptor-owned traversal.
    if bytes != b"/" {
        for component in bytes[1..].split(|byte| *byte == b'/') {
            validate_component(OsStr::from_bytes(component))?;
        }
    }
    Ok(())
}
fn validate_component(name: &OsStr) -> Result<()> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || matches!(bytes, b"." | b"..")
        || bytes
            .iter()
            .any(|byte| *byte == b'/' || byte.is_ascii_control())
    {
        return Err(Error::new(Kind::Bootstrap));
    }
    Ok(())
}
struct Node {
    name: OsString,
    fd: OwnedFd,
}
/// Every ancestor stays open and every current name binding is checked before/after I/O.
pub struct Directory {
    root: OwnedFd,
    nodes: Vec<Node>,
}
impl Directory {
    fn fd(&self) -> &OwnedFd {
        self.nodes.last().map(|n| &n.fd).unwrap_or(&self.root)
    }
}
impl PrivateDirectory for Directory {
    type Stamp = FileStamp;
    fn child(&self, name: &OsStr, create: bool) -> Result<Self> {
        validate_component(name)?;
        self.private()?;
        if create {
            rustix::fs::mkdirat(self.fd(), name, Mode::RUSR | Mode::WUSR | Mode::XUSR)
                .map_err(crate::base::error::filesystem)?;
        }
        let fd = openat(
            self.fd(),
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(crate::base::error::filesystem)?;
        let root = rustix::io::dup(&self.root).map_err(crate::base::error::filesystem)?;
        let mut nodes = self
            .nodes
            .iter()
            .map(|node| {
                Ok(Node {
                    name: node.name.clone(),
                    fd: rustix::io::dup(&node.fd).map_err(crate::base::error::filesystem)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        nodes.push(Node {
            name: name.to_owned(),
            fd,
        });
        let child = Self { root, nodes };
        child.private()?;
        Ok(child)
    }
    fn entries(&self, maximum: usize) -> Result<Vec<OsString>> {
        self.verify()?;
        let mut result = Vec::new();
        for entry in
            rustix::fs::Dir::read_from(self.fd()).map_err(crate::base::error::filesystem)?
        {
            let entry = entry.map_err(crate::base::error::filesystem)?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            if result.len() >= maximum {
                return Err(Error::new(Kind::Validation));
            }
            result.push(name.to_owned());
        }
        self.verify()?;
        Ok(result)
    }
    fn open(path: &Path, create: bool) -> Result<Self> {
        absolute(path)?;
        let root = open(
            "/",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(crate::base::error::filesystem)?;
        let mut result = Self {
            root,
            nodes: Vec::new(),
        };
        for component in path.components() {
            let Component::Normal(name) = component else {
                continue;
            };
            let parent = result.fd();
            let fd = match openat(
                parent,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            ) {
                Ok(fd) => fd,
                Err(error) if create && error == rustix::io::Errno::NOENT => {
                    rustix::fs::mkdirat(parent, name, Mode::RUSR | Mode::WUSR | Mode::XUSR)
                        .map_err(crate::base::error::filesystem)?;
                    openat(
                        parent,
                        name,
                        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                        Mode::empty(),
                    )
                    .map_err(crate::base::error::filesystem)?
                }
                Err(_) => return Err(Error::new(Kind::Bootstrap)),
            };
            result.nodes.push(Node {
                name: name.to_owned(),
                fd,
            });
        }
        result.verify()?;
        Ok(result)
    }
    fn verify(&self) -> Result<()> {
        let mut parent = &self.root;
        for node in &self.nodes {
            let visible = statat(parent, &node.name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(crate::base::error::filesystem)?;
            let held = fstat(&node.fd).map_err(crate::base::error::filesystem)?;
            if visible.st_dev != held.st_dev
                || visible.st_ino != held.st_ino
                || visible.st_mode != held.st_mode
                || visible.st_uid != held.st_uid
            {
                return Err(Error::new(Kind::Bootstrap));
            }
            parent = &node.fd;
        }
        Ok(())
    }
    fn private(&self) -> Result<()> {
        self.verify()?;
        let m = fstat(self.fd()).map_err(crate::base::error::filesystem)?;
        if m.st_uid != rustix::process::getuid().as_raw() || m.st_mode & 0o077 != 0 {
            return Err(Error::new(Kind::Bootstrap));
        }
        Ok(())
    }
    fn open_file(&self, name: &OsStr, create: bool, private: bool) -> Result<File> {
        validate_component(name)?;
        self.verify()?;
        let fd = openat(
            self.fd(),
            name,
            (if create || private {
                OFlags::RDWR
            } else {
                OFlags::RDONLY | OFlags::NONBLOCK
            }) | OFlags::NOFOLLOW
                | OFlags::CLOEXEC
                | if create {
                    OFlags::CREATE
                } else {
                    OFlags::empty()
                },
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(crate::base::error::filesystem)?;
        let file = File::from(fd);
        let m = file.metadata().map_err(crate::base::error::filesystem)?;
        let visible = statat(self.fd(), name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(crate::base::error::filesystem)?;
        if !m.is_file()
            || m.nlink() != 1
            || visible.st_dev as u64 != m.dev()
            || visible.st_ino != m.ino()
            || (private && (m.uid() != rustix::process::getuid().as_raw() || m.mode() & 0o077 != 0))
        {
            return Err(Error::new(Kind::Bootstrap));
        }
        self.verify()?;
        Ok(file)
    }
    fn remove(&self, name: &OsStr) -> Result<()> {
        self.private()?;
        // Any file that is private to this user, also one with other owner bits.
        let _ = self.open_file(name, false, true)?;
        rustix::fs::unlinkat(self.fd(), name, AtFlags::empty())
            .map_err(crate::base::error::filesystem)?;
        rustix::fs::fsync(self.fd()).map_err(crate::base::error::filesystem)?;
        self.verify()
    }
    fn create_file(&self, name: &OsStr) -> Result<File> {
        validate_component(name)?;
        self.private()?;
        let file = File::from(
            openat(
                self.fd(),
                name,
                OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(crate::base::error::filesystem)?,
        );
        self.verify_file(name, &file, true)?;
        Ok(file)
    }
    fn binds(&self, name: &OsStr, file: &File, private: bool) -> Result<bool> {
        validate_component(name)?;
        if private {
            self.private()?;
        } else {
            self.verify()?;
        }
        let held = file.metadata().map_err(crate::base::error::filesystem)?;
        let visible = statat(self.fd(), name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(crate::base::error::filesystem)?;
        if !held.is_file()
            || held.nlink() != 1
            || held.dev() != visible.st_dev as u64
            || held.ino() != visible.st_ino
            || (private
                && (held.uid() != rustix::process::getuid().as_raw()
                    || held.mode() & 0o777 != 0o600
                    || visible.st_mode as u32 != held.mode()
                    || visible.st_uid != held.uid()))
        {
            return Ok(false);
        }
        self.verify()?;
        Ok(true)
    }
    fn exists(&self, name: &OsStr) -> Result<bool> {
        validate_component(name)?;
        self.verify()?;
        match statat(self.fd(), name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => Ok(true),
            Err(error) if error == rustix::io::Errno::NOENT => Ok(false),
            Err(error) => Err(crate::base::error::filesystem(error)),
        }
    }
    fn sync(&self) -> Result<()> {
        self.private()?;
        rustix::fs::fsync(self.fd()).map_err(crate::base::error::filesystem)?;
        self.verify()
    }
    fn exact_private_directory(&self) -> Result<bool> {
        self.private()?;
        Ok(fstat(self.fd())
            .map_err(crate::base::error::filesystem)?
            .st_mode
            & 0o777
            == 0o700)
    }
    fn remove_file(&self, name: &OsStr, file: &File) -> Result<()> {
        self.verify_file(name, file, true)?;
        rustix::fs::unlinkat(self.fd(), name, AtFlags::empty())
            .map_err(crate::base::error::filesystem)?;
        self.sync()
    }
    fn remove_directory(&self, name: &OsStr, directory: &Self) -> Result<()> {
        let visible = self.child(name, false)?;
        directory.private()?;
        let expected = fstat(directory.fd()).map_err(crate::base::error::filesystem)?;
        let actual = fstat(visible.fd()).map_err(crate::base::error::filesystem)?;
        if expected.st_dev != actual.st_dev || expected.st_ino != actual.st_ino {
            return Err(Error::new(Kind::Bootstrap));
        }
        rustix::fs::unlinkat(self.fd(), name, AtFlags::REMOVEDIR)
            .map_err(crate::base::error::filesystem)?;
        self.sync()
    }
    fn rename_file(
        &self,
        name: &OsStr,
        file: &File,
        destination: &Self,
        target: &OsStr,
        replace: bool,
    ) -> Result<()> {
        validate_component(name)?;
        validate_component(target)?;
        self.verify_file(name, file, true)?;
        destination.private()?;
        if replace {
            rustix::fs::renameat(self.fd(), name, destination.fd(), target)
        } else {
            renameat_with(
                self.fd(),
                name,
                destination.fd(),
                target,
                RenameFlags::NOREPLACE,
            )
        }
        .map_err(crate::base::error::filesystem)?;
        destination.verify_file(target, file, true)
    }
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct FileStamp(u64, u64, u64, i64, i64, i64, i64);
impl Stamp for FileStamp {
    fn of(file: &File) -> Result<Self> {
        let m = file.metadata().map_err(crate::base::error::filesystem)?;
        Ok(Self(
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        ))
    }
    fn length(self) -> u64 {
        self.2
    }
}

pub struct NativeLock(File);
impl FileLock for NativeLock {
    fn file(&self) -> &File {
        &self.0
    }
    fn acquire(file: File, wait: Duration) -> Result<Self> {
        let end = Instant::now() + wait;
        loop {
            match flock(&file, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => return Ok(Self(file)),
                Err(error) if error == rustix::io::Errno::WOULDBLOCK && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => return Err(Error::new(Kind::Busy)),
            }
        }
    }
}
impl Drop for NativeLock {
    fn drop(&mut self) {
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::bootstrap::{atomic_private, private_directory, read_regular};
    use std::os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    };
    fn root() -> tempfile::TempDir {
        let directory = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        directory
    }
    #[test]
    fn ancestor_symlinks_are_never_followed() {
        let root = root();
        let real = root.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
        symlink(&real, root.path().join("link")).unwrap();
        assert!(private_directory(&root.path().join("link"), false).is_err());
        assert!(atomic_private(&root.path().join("link/new"), b"x", false).is_err());
        assert!(!real.join("new").exists());
    }
    #[test]
    fn descriptor_binding_detects_ancestor_rename() {
        let root = root();
        let path = root.path().join("owned");
        std::fs::create_dir(&path).unwrap();
        let directory = Directory::open(&path, false).unwrap();
        std::fs::rename(&path, root.path().join("moved")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(directory.verify().is_err());
    }
    #[test]
    fn dangling_leaf_is_not_replaced() {
        let root = root();
        let path = root.path().join("leaf");
        symlink("absent", &path).unwrap();
        assert!(atomic_private(&path, b"private", true).is_err());
        assert_eq!(
            std::fs::read_link(path).unwrap().as_os_str().as_bytes(),
            b"absent"
        );
    }
    #[test]
    fn exclusive_publication_never_adds_a_hardlink_or_replaces_an_existing_file() {
        let root = root();
        let path = root.path().join("private");
        atomic_private(&path, b"first", false).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        assert_eq!(before.nlink(), 1);
        assert_eq!(before.mode() & 0o777, 0o600);
        assert!(atomic_private(&path, b"second", false).is_err());
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(before.ino(), after.ino());
        assert_eq!(after.nlink(), 1);
        assert_eq!(read_regular(&path, 100, true).unwrap(), b"first");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
        atomic_private(&path, b"replacement", true).unwrap();
        assert_eq!(read_regular(&path, 100, true).unwrap(), b"replacement");
        assert_eq!(std::fs::metadata(path).unwrap().nlink(), 1);
    }

    #[test]
    fn publication_binding_rejects_a_substituted_name_without_removing_it() {
        let root = root();
        let directory = Directory::open(root.path(), false).unwrap();
        let name = std::ffi::OsStr::new("temporary");
        let held = directory.open_file(name, true, true).unwrap();
        let metadata = held.metadata().unwrap();
        let visible = statat(directory.fd(), name, AtFlags::SYMLINK_NOFOLLOW).unwrap();
        assert_eq!(
            (
                visible.st_dev as u64,
                visible.st_ino,
                visible.st_mode as u32,
                visible.st_uid
            ),
            (
                metadata.dev(),
                metadata.ino(),
                metadata.mode(),
                metadata.uid()
            )
        );
        assert_eq!((metadata.nlink(), metadata.mode() & 0o777), (1, 0o600));
        directory.verify_file(name, &held, true).unwrap();
        std::fs::rename(root.path().join(name), root.path().join("moved")).unwrap();
        atomic_private(&root.path().join(name), b"foreign", false).unwrap();
        assert!(directory.verify_file(name, &held, true).is_err());
        assert_eq!(
            read_regular(&root.path().join(name), 100, true).unwrap(),
            b"foreign"
        );
    }
    #[test]
    fn raw_components_are_rejected_before_path_normalization_or_io() {
        for path in [
            "/private/tmp/./secret",
            "/private//tmp/secret",
            "/private/tmp/../secret",
            "/private/tmp/secret/",
            "/private/tmp/se\ncret",
            "/private/tmp/se\u{7f}cret",
        ] {
            assert!(absolute(Path::new(path)).is_err());
        }
        assert!(absolute(Path::new("/private/tmp/secret")).is_ok());
        let root = root();
        let directory = Directory::open(root.path(), false).unwrap();
        for name in ["", ".", "..", "new/.", "new/", "new//child", "bad\nname"] {
            let name = std::ffi::OsStr::new(name);
            assert!(directory.child(name, true).is_err());
            assert!(directory.open_file(name, true, true).is_err());
        }
        assert_eq!(directory.entries(1).unwrap().len(), 0);
    }
}
