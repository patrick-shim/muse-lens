//! The second place of the scheduled backups and of those from before a change of the database
//! or an update of the server, usually a share of the NAS.
//!
//! It is another disk with rules of its own: a share may give every file the same owner and
//! mode and know no hard links. So a copy is proven by its content alone: it is written under
//! another name, read again, and gets its own name only when its digest is right. The manifest
//! comes last, as in the first folder.
//!
//! A share that is not mounted leaves an empty folder of the own disk in its place. So nothing
//! is written into a folder without the mark that the operator put there once, and the mark
//! names the kind of disk: what was NFS then has to be NFS now. The share may hold other
//! things. Nothing outside of the one folder is read, and in it only what has our names.
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashSet},
    fs::File,
    io::{self, Read, Write},
};

use rustix::fs::{Advice, AtFlags, Mode, OFlags};

use super::{
    bound::{BoundFile, names},
    names::{Kind, set_of},
    *,
};

#[cfg(test)]
mod tests;

/// Its presence says: this is the folder for the copies.
pub const MARK: &str = ".muselens-backup-copies";
/// Held in the first folder by the one that copies.
const COPYING: &str = ".muselens-copying";
const SIDECAR_LIMIT: u64 = 1_048_576;
/// A share that hangs must not hold the next backup of the day.
const COPY_LIMIT: Duration = Duration::from_secs(60 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(60);

/// The kind of a disk, as far as it matters here.
fn kind(directory: &Directory) -> Result<&'static str> {
    let found = rustix::fs::fstatfs(directory.descriptor())
        .map_err(|_| Error::unavailable("The disk of the second backup folder is unknown."))?;
    // The numbers of statfs(2). The type of the field differs between computers.
    Ok(match found.f_type as u32 {
        0x6969 => "nfs",
        0xff53_4d42 | 0xfe53_4d42 | 0x517b => "smb",
        _ => "disk",
    })
}

/// Where the copies come from and go to.
#[derive(Clone)]
pub struct Copies {
    database: String,
    from: PathBuf,
    to: PathBuf,
    /// Of each kind.
    keep: usize,
    archive: PathBuf,
    staging: PathBuf,
}
/// One whole set in the second folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Copy {
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub bytes: u64,
}
#[derive(Debug, Default, Serialize)]
pub struct Copied {
    /// The scheduled ones, those from before a change, then those from before an update, each
    /// newest first.
    pub copies: Vec<Copy>,
    pub added: usize,
    pub removed: usize,
    /// Sets of the first folder that are damaged there, so they were not copied.
    pub damaged: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct CopiesState {
    pub directory: PathBuf,
    pub keep: usize,
    /// `nfs`, `smb` or `disk`.
    pub kind: Option<&'static str>,
    /// Why nothing can be copied now, such as a share that is not connected.
    pub problem: Option<String>,
    pub copies: Vec<Copy>,
    /// Sets of the first folder that have no copy yet.
    pub waiting: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct CopiesRead {
    pub whole: usize,
    pub damaged: Vec<String>,
}

/// The copy itself counts, not the note for the server. But then the server may tell the owner
/// something wrong about the copies, or nothing.
fn noted(note: std::result::Result<(), impl std::fmt::Display>) {
    if let Err(error) = note {
        tracing::warn!(event="copies_not_noted",stage="backup",detail=%error,"The server does not know about the copies of the backups");
    }
}
/// Copies, and leaves the time of the newest copy for the server.
pub async fn carry(settings: &DeploymentSettings) -> Result<Copied> {
    let copies = Copies::of(settings)?;
    let shelf = settings.updates();
    if let Some(shelf) = &shelf {
        noted(shelf.expect_copies(true));
    }
    let done = copies.copy().await?;
    if let (Some(shelf), Some(newest)) = (&shelf, done.copies.first()) {
        noted(shelf.note_copy(&newest.created_at.into()));
    }
    Ok(done)
}
/// Without a second folder the server must not wait for copies.
pub fn none_expected(settings: &DeploymentSettings) {
    if let Some(shelf) = settings.updates() {
        noted(shelf.expect_copies(false));
    }
}

impl Copies {
    pub fn of(settings: &DeploymentSettings) -> Result<Self> {
        let to = settings.backup_copy_directory.clone().ok_or_else(|| {
            Error::invalid("No second backup folder is set. Set MUSELENS_BACKUP_COPY_DIR.")
        })?;
        Ok(Self {
            database: settings.postgres_policy.database.clone(),
            from: settings.backup_directory.clone(),
            to,
            keep: settings.backup_copy_keep,
            archive: settings.archive_path.clone(),
            staging: settings.staging_path.clone(),
        })
    }

    /// Copies what is missing, reads it again, and then keeps only the newest.
    pub async fn copy(self) -> Result<Copied> {
        bounded(COPY_LIMIT, move || self.bring()).await
    }
    pub async fn state(self) -> Result<CopiesState> {
        let (directory, keep) = (self.to.clone(), self.keep);
        let looked = bounded(LOOK_LIMIT, move || self.look()).await;
        let (kind, copies, waiting, problem) = match looked {
            Ok((kind, copies, waiting)) => (Some(kind), copies, waiting, None),
            Err(error) => (None, Vec::new(), Vec::new(), Some(error.message)),
        };
        Ok(CopiesState {
            directory,
            keep,
            kind,
            problem,
            copies,
            waiting,
        })
    }
    /// Reads every copy again and compares it with its digest.
    pub async fn read(self) -> Result<CopiesRead> {
        bounded(COPY_LIMIT, move || self.read_all()).await
    }
    /// Says that this is the folder. Refuses one on the disk of the first folder: that is a
    /// share that is not connected, and a second copy there would be lost with the first.
    pub async fn mark(self) -> Result<&'static str> {
        bounded(LOOK_LIMIT, move || {
            let second = self.folder()?;
            let first = Directory::open(&self.from, false, true)?;
            if first.device()? == second.directory.device()? {
                return Err(Error::conflict(
                    "The second backup folder is on the same disk as the first. Is the share connected?",
                ));
            }
            second.put_mark()?;
            kind(&second.directory)
        })
        .await
    }

    /// The folder, if it may hold copies at all.
    fn folder(&self) -> Result<Second> {
        for own in [&self.from, &self.archive, &self.staging] {
            if self.to.starts_with(own) || own.starts_with(&self.to) {
                return Err(Error::invalid(
                    "The second backup folder must be apart from the photos, the staging folder and the first backup folder.",
                ));
            }
        }
        let directory = Directory::open(&self.to, false, false).map_err(|_| {
            Error::unavailable("The second backup folder is not there. Is the share connected?")
        })?;
        // The same photos may be mounted at a second place.
        if let Ok(photos) = self.archive.metadata() {
            let photos = (photos.dev(), photos.ino());
            if self.to.ancestors().any(|folder| {
                folder
                    .metadata()
                    .is_ok_and(|folder| (folder.dev(), folder.ino()) == photos)
            }) {
                return Err(Error::invalid(
                    "The second backup folder is inside the folder of the photos.",
                ));
            }
        }
        Ok(Second { directory })
    }
    fn marked(&self) -> Result<Second> {
        let second = self.folder()?;
        second.marked()?;
        Ok(second)
    }

    /// The sets of the first folder that belong here, sorted as the copies.
    fn sources(&self, first: &Directory) -> Result<Vec<String>> {
        let there = names(first)?;
        let mut sets: Vec<String> = there
            .iter()
            .filter(|name| Kind::of(name, &self.database).is_some())
            .filter(|name| there.contains(&format!("{name}.manifest.json")))
            .cloned()
            .collect();
        sets.sort_by_key(|name| self.place(name));
        Ok(sets)
    }
    /// Scheduled ones come first, as the newest of them tells whether the copies go on. The time
    /// is the first part in which the names of one kind differ.
    fn place(&self, name: &str) -> (Option<Kind>, Reverse<String>) {
        (Kind::of(name, &self.database), Reverse(name.to_owned()))
    }
    /// What the first folder has and the second needs: nothing that would go again at once.
    fn missing(&self, first: &Directory, copies: &[Copy]) -> Result<Vec<String>> {
        let sources = self.sources(first)?;
        let mut all: BTreeSet<&str> = copies.iter().map(|copy| copy.name.as_str()).collect();
        all.extend(sources.iter().map(String::as_str));
        let kept = self.staying(all.iter().rev().copied());
        let same = |name: &str| {
            let size = std::fs::metadata(first.path().join(name)).map_or(0, |file| file.len());
            copies
                .iter()
                .any(|copy| copy.name == name && copy.bytes == size)
        };
        Ok(sources
            .iter()
            .filter(|name| kept.contains(name.as_str()) && !same(name))
            .cloned()
            .collect())
    }

    /// Which of these sets stay, all of them newest first.
    fn staying<'a>(&self, sets: impl Iterator<Item = &'a str> + Clone) -> HashSet<&'a str> {
        let of = |kind: Kind| {
            let same = sets
                .clone()
                .filter(move |name| Kind::of(name, &self.database) == Some(kind));
            kind.staying(&self.database, same, self.keep)
        };
        Kind::ALL.into_iter().flat_map(of).collect()
    }

    fn look(&self) -> Result<(&'static str, Vec<Copy>, Vec<String>)> {
        let second = self.marked()?;
        let first = Directory::open(&self.from, false, true)?;
        let copies = second.copies(self)?;
        let waiting = self.missing(&first, &copies)?;
        Ok((kind(&second.directory)?, copies, waiting))
    }

    fn bring(&self) -> Result<Copied> {
        // Before the lock, so that a folder that is not there is told as that.
        let second = self.marked()?;
        let first = Directory::open(&self.from, false, true)?;
        // Nothing is removed meanwhile, but a change of the database can make its backup.
        first.lock_shared()?;
        let _only_one = first.only_one(COPYING)?;
        second.clear_remains(&self.database)?;
        let mut done = Copied::default();
        let copies = second.copies(self)?;
        // Newest first: when it cannot finish, the most useful ones are there.
        for name in self.missing(&first, &copies)? {
            match Source::open(&first, &name) {
                Ok(source) => match second.copy(&first, source)? {
                    Outcome::Whole => done.added += 1,
                    Outcome::SourceDamaged => done.damaged.push(name),
                },
                Err(_) => done.damaged.push(name),
            }
        }
        done.copies = second.copies(self)?;
        // Only now, so that a failed copy leaves every older one in place.
        second.marked()?;
        let staying = self.staying(done.copies.iter().map(|copy| copy.name.as_str()));
        let old: Vec<String> = done
            .copies
            .iter()
            .map(|copy| copy.name.clone())
            .filter(|name| !staying.contains(name.as_str()))
            .collect();
        for name in &old {
            second.remove_set(name)?;
            done.removed += 1;
        }
        done.copies.retain(|copy| !old.contains(&copy.name));
        Ok(done)
    }

    fn read_all(&self) -> Result<CopiesRead> {
        let second = self.marked()?;
        let mut read = CopiesRead {
            whole: 0,
            damaged: Vec::new(),
        };
        for copy in second.copies(self)? {
            let expected = second.manifest(&copy.name)?.backup_sha256;
            if second.digest(&copy.name)? == expected {
                read.whole += 1;
            } else {
                read.damaged.push(copy.name);
            }
        }
        Ok(read)
    }
}

/// A disk that hangs cannot be asked to stop. The thread is left behind, and ends with the
/// program.
async fn bounded<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tell, told) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("backup-copies".into())
        .spawn(move || tell.send(work()))
        .map_err(|_| Error::unavailable("The backup copy could not start."))?;
    match tokio::time::timeout(limit, told).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(Error::internal("The backup copy ended without an answer.")),
        Err(_) => Err(Error::unavailable(
            "The second backup folder did not answer in time.",
        )),
    }
}

/// A set of the first folder whose small files agree with each other.
struct Source {
    name: String,
    digest: String,
    dump: BoundFile,
    checksum: Vec<u8>,
    manifest: Vec<u8>,
}
impl Source {
    fn open(first: &Directory, name: &str) -> Result<Self> {
        let small = |name: String| BoundFile::open(first, name)?.read_small(first);
        let manifest = small(format!("{name}.manifest.json"))?;
        let checksum = small(format!("{name}.sha256"))?;
        Ok(Self {
            name: name.to_owned(),
            digest: agreeing(name, &manifest, &checksum)?.backup_sha256,
            dump: BoundFile::open(first, name.to_owned())?,
            checksum,
            manifest,
        })
    }
}
fn agreeing(name: &str, manifest: &[u8], checksum: &[u8]) -> Result<BackupManifest> {
    let parsed: BackupManifest = serde_json::from_slice(manifest)
        .map_err(|_| Error::conflict("The manifest of a backup is damaged."))?;
    if parsed.backup_file != name
        || checksum != format!("{}  {name}\n", parsed.backup_sha256).as_bytes()
    {
        return Err(Error::conflict(
            "The files of a backup do not belong together.",
        ));
    }
    Ok(parsed)
}

enum Outcome {
    Whole,
    SourceDamaged,
}

/// The second folder, opened once. When the share goes away, writing fails instead of going
/// to the disk below it.
struct Second {
    directory: Directory,
}
impl Second {
    fn marked(&self) -> Result<()> {
        let mark = self.small(MARK).map_err(|_| {
            Error::unavailable(
                "The second backup folder has no mark, so nothing is written there. Connect the share, or say once with --mark that this is the folder.",
            )
        })?;
        if mark == self.mark()? {
            return Ok(());
        }
        Err(Error::unavailable(
            "The second backup folder is on another kind of disk than when it was marked, so nothing is written there.",
        ))
    }
    fn mark(&self) -> Result<Vec<u8>> {
        let kind = kind(&self.directory)?;
        Ok(format!("MuseLens keeps copies of its database here: {kind}\n").into_bytes())
    }
    fn put_mark(&self) -> Result<()> {
        self.write(MARK, &mut self.mark()?.as_slice())?;
        self.marked()
    }

    fn open(&self, name: &str) -> Result<File> {
        rustix::fs::openat(
            self.directory.descriptor(),
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map(File::from)
        .ok()
        .filter(|file| file.metadata().is_ok_and(|found| found.is_file()))
        .ok_or_else(|| Error::unavailable("A file of the second backup folder cannot be read."))
    }
    fn small(&self, name: &str) -> Result<Vec<u8>> {
        let mut payload = Vec::new();
        self.open(name)?
            .take(SIDECAR_LIMIT + 1)
            .read_to_end(&mut payload)
            .map_err(unread)?;
        Ok(payload)
    }
    fn manifest(&self, name: &str) -> Result<BackupManifest> {
        agreeing(
            name,
            &self.small(&format!("{name}.manifest.json"))?,
            &self.small(&format!("{name}.sha256"))?,
        )
    }
    /// What the disk has, not what the memory of this computer still holds.
    fn digest(&self, name: &str) -> Result<String> {
        let mut file = self.open(name)?;
        let _ = rustix::fs::fadvise(&file, 0, None, Advice::DontNeed);
        let mut digest = Sha256::new();
        io::copy(&mut file, &mut digest).map_err(unread)?;
        Ok(hex::encode(digest.finalize()))
    }

    /// The sets with all three files. Reading every dump would take many
    /// minutes, so this looks only at the small ones.
    fn copies(&self, of: &Copies) -> Result<Vec<Copy>> {
        let mut copies: Vec<Copy> = names(&self.directory)?
            .into_iter()
            .filter(|name| Kind::of(name, &of.database).is_some())
            .filter_map(|name| {
                let bytes = self.open(&name).ok()?.metadata().ok()?.len();
                let created_at = self.manifest(&name).ok()?.created_at;
                Some(Copy {
                    name,
                    created_at,
                    bytes,
                })
            })
            .collect();
        copies.sort_by_key(|copy| of.place(&copy.name));
        Ok(copies)
    }

    /// What a killed run left: unfinished files, and small files whose dump was removed.
    fn clear_remains(&self, database: &str) -> Result<()> {
        let there = names(&self.directory)?;
        for name in &there {
            let unfinished = name.strip_suffix(".partial");
            let set = set_of(unfinished.unwrap_or(name));
            if Kind::of(set, database).is_some() && (unfinished.is_some() || !there.contains(set)) {
                self.unlink(name)?;
            }
        }
        Ok(())
    }

    fn copy(&self, first: &Directory, source: Source) -> Result<Outcome> {
        let name = &source.name;
        let written = self.prepare(name, &mut &source.dump.descriptor)?;
        if written != source.digest || source.dump.verify(first).is_err() {
            self.unlink(&unfinished(name))?;
            return Ok(Outcome::SourceDamaged);
        }
        self.publish(name)?;
        self.write(&format!("{name}.sha256"), &mut source.checksum.as_slice())?;
        // As in the first folder, the manifest says that the set is complete.
        self.write(
            &format!("{name}.manifest.json"),
            &mut source.manifest.as_slice(),
        )?;
        Ok(Outcome::Whole)
    }
    fn write(&self, name: &str, content: &mut dyn Read) -> Result<()> {
        self.prepare(name, content)?;
        self.publish(name)
    }
    /// Writes under another name, reads it again and answers the digest of both.
    fn prepare(&self, name: &str, content: &mut dyn Read) -> Result<String> {
        let partial = unfinished(name);
        let written = self.fill(&partial, content).and_then(|written| {
            if self.digest(&partial)? == written {
                Ok(written)
            } else {
                Err(Error::conflict(
                    "A copy in the second backup folder was not what was written.",
                ))
            }
        });
        if written.is_err() {
            let _ = self.unlink(&partial);
        }
        written
    }
    fn fill(&self, partial: &str, content: &mut dyn Read) -> Result<String> {
        let mut file = File::from(
            rustix::fs::openat(
                self.directory.descriptor(),
                partial,
                OFlags::WRONLY
                    | OFlags::CREATE
                    | OFlags::TRUNC
                    | OFlags::NOFOLLOW
                    | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(|error| unwritten(error.into()))?,
        );
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 1024 * 1024];
        loop {
            let count = content
                .read(&mut buffer)
                .map_err(|_| Error::unavailable("A backup could not be read for its copy."))?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
            file.write_all(&buffer[..count]).map_err(unwritten)?;
        }
        file.sync_all().map_err(unwritten)?;
        Ok(hex::encode(digest.finalize()))
    }
    fn publish(&self, name: &str) -> Result<()> {
        let folder = self.directory.descriptor();
        rustix::fs::renameat(folder, unfinished(name), folder, name)
            .map_err(|error| unwritten(error.into()))?;
        // Some shares cannot do this for a folder.
        let _ = folder.sync_all();
        Ok(())
    }

    /// The dump first: what an interruption leaves is small, and cleared the next time.
    fn remove_set(&self, name: &str) -> Result<()> {
        self.unlink(name)?;
        self.unlink(&format!("{name}.sha256"))?;
        self.unlink(&format!("{name}.manifest.json"))
    }
    fn unlink(&self, name: &str) -> Result<()> {
        rustix::fs::unlinkat(self.directory.descriptor(), name, AtFlags::empty()).map_err(|_| {
            Error::unavailable("A file could not be removed from the second backup folder.")
        })
    }
}
fn unfinished(name: &str) -> String {
    format!("{name}.partial")
}
fn unread(_: io::Error) -> Error {
    Error::unavailable("The second backup folder could not be read.")
}
fn unwritten(error: io::Error) -> Error {
    Error::unavailable(match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "The second backup folder is full."
        }
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            "The second backup folder may not be written by this account."
        }
        _ => "The second backup folder could not be written.",
    })
}
