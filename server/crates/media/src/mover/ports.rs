//! What the mover needs of the archive and of the database.
use super::*;

/// A path below the root of the archive.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FilePath {
    pub folder: String,
    pub name: String,
}
/// The bytes a file must have. Old records can lack SHA-512.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    pub byte_size: u64,
    pub sha256: String,
    pub sha512: Option<String>,
    pub blake3: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checked {
    pub inode: u64,
    pub same: bool,
    /// False when the archive is there but does not give the bytes, now or ever.
    pub readable: bool,
}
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linked {
    Done,
    /// The name exists. It was not touched.
    Taken,
    /// The source is not there, or the folder went away.
    Missing,
    /// The archive does not allow it, now and later.
    Refused,
}
/// A name in the working folder that belongs to one claim of one operation, so that an
/// earlier claim that wakes up late cannot meet a later one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot(String);
impl Slot {
    pub(super) fn new(operation: Uuid, fence: i64) -> Self {
        Self(format!("{operation}.{fence}"))
    }
    pub(super) fn probe(operation: Uuid, fence: i64) -> Self {
        Self(format!("{operation}.{fence}{PROBE}"))
    }
    /// The operation of an entry, and whether it is a probe. Other names are not ours.
    pub(super) fn parse(name: &str) -> Option<(Uuid, bool, Self)> {
        let probe = name.ends_with(PROBE);
        let (operation, fence) = name.strip_suffix(PROBE).unwrap_or(name).split_once('.')?;
        let operation = Uuid::parse_str(operation).ok()?;
        let slot = Self(name.to_owned());
        let fence = fence.parse().ok()?;
        let known = [Self::new(operation, fence), Self::probe(operation, fence)];
        known.contains(&slot).then_some((operation, probe, slot))
    }
    /// The folder in which the file leaves, see [`ArchiveFiles::set_aside`].
    pub(super) fn folder(&self) -> String {
        format!("{}{FOLDER}", self.0)
    }
    pub fn name(&self) -> &str {
        &self.0
    }
    /// Names of the same operation that no claim uses.
    pub(super) fn spares(&self) -> impl Iterator<Item = Self> {
        let operation = self.0.split('.').next().unwrap_or_default();
        (1..).map(move |number| Self(format!("{operation}.-{number}")))
    }
    pub(super) fn path(&self) -> FilePath {
        FilePath {
            folder: WORK_FOLDER.into(),
            name: self.0.clone(),
        }
    }
}
/// What the writer can do with files. Each call proves the mount and the sentinel. An
/// error says nothing about whether the change happened.
pub trait ArchiveFiles {
    fn archive(&self) -> Uuid;
    /// What the server lists now.
    fn names(&self, folder: &str) -> Result<Folder>;
    /// Reads the whole file. `None` when nothing has this name.
    fn check(&self, at: &FilePath, expected: &Expected) -> Result<Option<Checked>>;
    /// Moves whatever has this name into the unused slot. False when nothing has it.
    fn take(&self, from: &FilePath, slot: &Slot) -> Result<bool>;
    /// Gives the file a second name in a folder that is made when it is missing.
    fn link(&self, from: &FilePath, to: &FilePath) -> Result<Linked>;
    fn drop_slot(&self, slot: &Slot) -> Result<()>;
    /// For a file that cannot get a second name: puts it into a new folder and gives that
    /// folder the name `to.folder`. `Taken` when something has this name, except for an
    /// empty folder. The file has the name `to.name` inside.
    fn set_aside(&self, slot: &Slot, to: &FilePath) -> Result<Linked>;
    /// Back into the slot, after [`Self::set_aside`] stopped half way. When something else
    /// is in the folder or the slot is in use, the whole folder becomes another held file.
    fn unpack(&self, slot: &Slot) -> Result<()>;
}
/// One open intent that this program holds.
#[derive(Clone, Debug)]
pub struct Order<C> {
    pub id: Uuid,
    pub fence: i64,
    pub place: i64,
    pub archive: Uuid,
    pub root: String,
    /// The owner was told that another copy stays.
    pub needs_other_copy: bool,
    /// The owner wants the file gone for good. `to` says nothing then.
    pub for_good: bool,
    pub from: FilePath,
    pub to: FilePath,
    pub expected: Expected,
    pub step: String,
    pub claim: C,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lease {
    Keep,
    /// Let the next claim continue at once.
    End,
}
/// The intent of a file in the working folder that no claim holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Somebody else works in the archive or on this intent.
    Busy,
    /// The database does not know it, for example after a restore of a backup.
    Unknown,
    Closed(Box<Closed>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    pub root: String,
    pub place: i64,
    pub from: FilePath,
    /// Where the database has the photo now. `None` when it is not kept any more.
    pub now: Option<FilePath>,
    pub expected: Expected,
}
/// The recorded intents. `false` from a change: another claim owns the intent now.
#[allow(async_fn_in_trait)] // The futures stay on the thread of the writer.
pub trait MoveJournal {
    type Claim;
    async fn claim(&self) -> Result<Option<Order<Self::Claim>>>;
    async fn step(&self, claim: &Self::Claim, step: &str, lease: Lease) -> Result<bool>;
    /// `at` is where the photo is now, `None` when this program does not know. An error of
    /// kind `Conflict` means that this path belongs to another place.
    async fn close(
        &self,
        claim: &Self::Claim,
        problem: Option<&str>,
        at: Option<&FilePath>,
    ) -> Result<bool>;
    async fn name_taken(&self, root: &str, at: &FilePath, place: Option<i64>) -> Result<bool>;
    async fn other_copies(&self, claim: &Self::Claim) -> Result<Vec<FilePath>>;
    async fn source(&self, id: Uuid) -> Result<Source>;
}
