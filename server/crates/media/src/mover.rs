//! The archive writer: renames a photo, moves it to the trash or restores it. SPECS.md,
//! section "Changing files on the NAS".
//!
//! It never copies, replaces or deletes a photo. The file is taken into a private folder,
//! checked there, given its new name beside the private one, and only then loses the
//! private one. Each step is recorded before it touches the archive, so that after a stop
//! at any point the next claim continues from the record and from what is there.
//!
//! What a name holds is compared by the number of its entry (inode), never by its bytes: two
//! files with equal bytes are two copies, and neither may disappear.
//!
//! Whatever was taken goes back, also a file of another account that cannot get a second
//! name: it goes back in a new folder beside its old name.
mod files;
mod journal;

#[cfg(feature = "decoders")]
pub(crate) use files::{Opened, open_folder};
pub use journal::DatabaseJournal;

use muselens_core::{
    Error, ErrorKind, Result,
    names::{Holder, NameUse, collision_key, numbered},
};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path, sync::Arc, sync::Mutex, time::Duration};
use uuid::Uuid;

/// Holds files only while they move. Nothing cleans it by age.
pub const WORK_FOLDER: &str = ".muselens-work";
/// Longer than reading one photo several times. Every step extends it.
pub const LEASE: Duration = Duration::from_secs(5 * 60);
/// Steps of one run. Only an archive that changes all the time needs more.
const ROUNDS: usize = 60;
const PROBE: &str = ".probe";
const FOLDER: &str = ".folder";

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
    fn new(operation: Uuid, fence: i64) -> Self {
        Self(format!("{operation}.{fence}"))
    }
    fn probe(operation: Uuid, fence: i64) -> Self {
        Self(format!("{operation}.{fence}{PROBE}"))
    }
    /// The operation of an entry, and whether it is a probe. Other names are not ours.
    fn parse(name: &str) -> Option<(Uuid, bool, Self)> {
        let probe = name.ends_with(PROBE);
        let (operation, fence) = name.strip_suffix(PROBE).unwrap_or(name).split_once('.')?;
        let operation = Uuid::parse_str(operation).ok()?;
        let slot = Self(name.to_owned());
        let fence = fence.parse().ok()?;
        let known = [Self::new(operation, fence), Self::probe(operation, fence)];
        known.contains(&slot).then_some((operation, probe, slot))
    }
    /// The folder in which the file leaves, see [`ArchiveFiles::set_aside`].
    fn folder(&self) -> String {
        format!("{}{FOLDER}", self.0)
    }
    pub fn name(&self) -> &str {
        &self.0
    }
    /// Names of the same operation that no claim uses.
    fn spares(&self) -> impl Iterator<Item = Self> {
        let operation = self.0.split('.').next().unwrap_or_default();
        (1..).map(move |number| Self(format!("{operation}.-{number}")))
    }
    fn path(&self) -> FilePath {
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

/// Why a move stopped. The photo keeps its place, maybe under another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    FileMissing,
    /// The name holds something else than the photo. It was left or put back there.
    OtherBytes,
    /// The archive does not give the bytes of the file.
    Unreadable,
    NameTaken,
    /// No other copy of the photo was found on the NAS.
    LastCopy,
    NotAllowed,
}
impl Problem {
    pub const ALL: [Self; 6] = [
        Self::FileMissing,
        Self::OtherBytes,
        Self::Unreadable,
        Self::NameTaken,
        Self::LastCopy,
        Self::NotAllowed,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::FileMissing => "file_missing",
            Self::OtherBytes => "other_bytes",
            Self::Unreadable => "unreadable",
            Self::NameTaken => "name_taken",
            Self::LastCopy => "last_copy",
            Self::NotAllowed => "not_allowed",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to do now.
    Idle,
    Done(Uuid),
    Stopped(Uuid, Problem),
    /// Another claim owns the intent. Nothing was undone, it continues from here.
    Lost(Uuid),
}

/// The recorded step. It is always written before the change of the archive it names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// No file was touched.
    Intent,
    /// `at` goes into the working folder.
    Take {
        at: FilePath,
        problem: Option<Problem>,
        /// The photo itself, once it was seen.
        photo: Option<u64>,
    },
    /// The file in the working folder gets the name `at`. `Drop` then removes the private
    /// name.
    Link(Target),
    Drop(Target),
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    at: FilePath,
    /// Where the file goes back to when `at` is taken.
    home: FilePath,
    problem: Option<Problem>,
    /// False for a file that turned out not to be the photo.
    photo: bool,
    /// The held file. A late claim can put another one beside it.
    inode: u64,
    /// `at` is in a new folder, see [`ArchiveFiles::set_aside`].
    aside: bool,
}
impl Step {
    fn write(&self) -> String {
        let path = |path: &FilePath| json!([path.folder, path.name]);
        let problem = |problem: &Option<Problem>| json!(problem.map(Problem::code));
        let target = |step: &str, t: &Target| {
            json!({"step": step, "at": path(&t.at), "home": path(&t.home),
                "problem": problem(&t.problem), "photo": t.photo, "inode": t.inode,
                "aside": t.aside})
        };
        match self {
            Self::Intent => return "intent".into(),
            Self::Take {
                at,
                problem: p,
                photo,
            } => {
                json!({"step": "take", "at": path(at), "problem": problem(p), "photo": photo})
            }
            Self::Link(t) => target("link", t),
            Self::Drop(t) => target("drop", t),
        }
        .to_string()
    }
    fn read(text: &str) -> Result<Self> {
        if text == "intent" {
            return Ok(Self::Intent);
        }
        let parse = || {
            let value: Value = serde_json::from_str(text).ok()?;
            let path = |key: &str| {
                Some(FilePath {
                    folder: value[key][0].as_str()?.to_owned(),
                    name: value[key][1].as_str()?.to_owned(),
                })
            };
            let problem = match &value["problem"] {
                Value::Null => None,
                code => Some(
                    Problem::ALL
                        .into_iter()
                        .find(|p| code.as_str() == Some(p.code()))?,
                ),
            };
            let target = || {
                Some(Target {
                    at: path("at")?,
                    home: path("home")?,
                    problem,
                    photo: value["photo"].as_bool()?,
                    inode: value["inode"].as_u64()?,
                    aside: value["aside"].as_bool()?,
                })
            };
            match value["step"].as_str()? {
                "take" => Some(Self::Take {
                    at: path("at")?,
                    problem,
                    photo: match &value["photo"] {
                        Value::Null => None,
                        inode => Some(inode.as_u64()?),
                    },
                }),
                "link" => Some(Self::Link(target()?)),
                "drop" => Some(Self::Drop(target()?)),
                _ => None,
            }
        };
        parse().ok_or_else(|| Error::conflict("The recorded step of a move is invalid."))
    }
}
/// What to do after one step.
enum Next {
    Step(Step),
    /// The intent can be closed. `at`: where the photo is.
    Close(Option<Problem>, Option<FilePath>),
}

/// A file in the working folder.
struct Held {
    inode: u64,
    photo: bool,
    /// Whether it has the bytes of the photo.
    same: bool,
    readable: bool,
}
/// A name for a file that goes back.
struct Way {
    at: FilePath,
    aside: bool,
}
impl Way {
    /// The folder that receives the name.
    fn parent(&self) -> &str {
        if self.aside {
            self.at.folder.rsplit_once('/').map_or("", |path| path.0)
        } else {
            &self.at.folder
        }
    }
}
/// Folders that refused the file on its way back, by name or in a new folder.
type Refusals = Vec<(String, bool)>;

pub struct Mover<F, J> {
    files: F,
    journal: J,
    /// Files without an intent, to report each of them once.
    unknown: Mutex<HashSet<Uuid>>,
}
impl<F: ArchiveFiles, J: MoveJournal> Mover<F, J> {
    pub fn new(files: F, journal: J) -> Self {
        Self {
            files,
            journal,
            unknown: Mutex::default(),
        }
    }

    /// Carries out one intent. After an error it stays open and the next call continues,
    /// wait [`muselens_core::limits::writer_retry`] before. Without an intent, files that a
    /// late claim left behind go back. File operations block the thread, see [`Self::run`].
    pub async fn run_once(&self) -> Result<Outcome> {
        let Some(order) = self.journal.claim().await? else {
            self.return_strays().await?;
            return Ok(Outcome::Idle);
        };
        let mut text = order.step.clone();
        let result = self.carry_out(&order, &mut text).await;
        if result.is_err() {
            // Without this the next attempt waits for the end of the lease.
            let _ = self.journal.step(&order.claim, &text, Lease::End).await;
        }
        result
    }

    async fn carry_out(&self, order: &Order<J::Claim>, text: &mut String) -> Result<Outcome> {
        if order.archive != self.files.archive() {
            return Err(Error::conflict("The intent belongs to another archive."));
        }
        let mut step = Step::read(text)?;
        let mut refused = Refusals::new();
        let mut examined = false;
        for _ in 0..ROUNDS {
            let next = match &step {
                Step::Intent => Self::begin(order),
                // After a restart it is examined again, the owner can have acted.
                Step::Take {
                    at,
                    problem: None,
                    photo,
                } if !examined && self.held(order.id)?.is_empty() => {
                    examined = true;
                    self.examine_first(order, at, *photo).await?
                }
                Step::Take { at, problem, photo } => {
                    self.take(order, at, *problem, *photo, &refused).await?
                }
                Step::Link(target) => self.link(order, target, &mut refused).await?,
                Step::Drop(target) => self.drop_slot(order, target)?,
            };
            step = match next {
                Next::Step(step) => step,
                Next::Close(problem, at) => {
                    let code = problem.map(Problem::code);
                    match self.journal.close(&order.claim, code, at.as_ref()).await {
                        Ok(true) => {
                            return Ok(match problem {
                                None => Outcome::Done(order.id),
                                Some(problem) => Outcome::Stopped(order.id, problem),
                            });
                        }
                        Ok(false) => return Ok(Outcome::Lost(order.id)),
                        // The database gave the name to another place meanwhile. Two places
                        // cannot share it, so the photo goes on to a free one.
                        Err(error) if error.kind == ErrorKind::Conflict && at.is_some() => {
                            Step::Take {
                                at: at.ok_or(error)?,
                                problem: problem.or(Some(Problem::NameTaken)),
                                photo: match &step {
                                    Step::Intent => None,
                                    Step::Take { photo, .. } => *photo,
                                    Step::Link(target) | Step::Drop(target) => Some(target.inode),
                                },
                            }
                        }
                        Err(error) => return Err(error),
                    }
                }
            };
            *text = step.write();
            if !self.journal.step(&order.claim, text, Lease::Keep).await? {
                return Ok(Outcome::Lost(order.id));
            }
        }
        Err(Error::unavailable(
            "The archive changes too often for this move.",
        ))
    }

    fn begin(order: &Order<J::Claim>) -> Next {
        let valid = |path: &FilePath| {
            let first = path.folder.split('/').next().unwrap_or_default();
            collision_key(first) != WORK_FOLDER && !path.name.is_empty()
        };
        if valid(&order.from) && valid(&order.to) {
            Next::Step(Step::Take {
                at: order.from.clone(),
                problem: None,
                photo: None,
            })
        } else {
            Next::Close(Some(Problem::NotAllowed), None)
        }
    }
    /// The last step before the file is taken. Nothing moved yet, so what the archive
    /// refuses only ends this intent.
    async fn examine_first(
        &self,
        order: &Order<J::Claim>,
        at: &FilePath,
        photo: Option<u64>,
    ) -> Result<Next> {
        let mut seen = photo;
        let problem = match self.examine(order, &mut seen).await {
            Err(error) if lasting(&error) => Some(Problem::NotAllowed),
            problem => problem?,
        };
        Ok(match problem {
            // An earlier claim can have taken it meanwhile.
            Some(_) if !self.held(order.id)?.is_empty() => Next::Step(Step::Take {
                at: at.clone(),
                problem: None,
                photo,
            }),
            Some(problem) => Next::Close(Some(problem), None),
            None if order.from == order.to => Next::Close(None, Some(order.to.clone())),
            None => Next::Step(Step::Take {
                at: at.clone(),
                problem: None,
                photo: seen,
            }),
        })
    }
    /// Everything that can be known before the file is touched. `None`: take it.
    async fn examine(
        &self,
        order: &Order<J::Claim>,
        photo: &mut Option<u64>,
    ) -> Result<Option<Problem>> {
        match self.files.check(&order.from, &order.expected)? {
            None => return Ok(Some(Problem::FileMissing)),
            Some(Checked {
                readable: false, ..
            }) => return Ok(Some(Problem::Unreadable)),
            Some(Checked { same: false, .. }) => return Ok(Some(Problem::OtherBytes)),
            Some(seen) => *photo = Some(seen.inode),
        }
        if order.from == order.to {
            return Ok(None);
        }
        if self.free(order, Some(&order.from)).await?.is_none() {
            return Ok(Some(Problem::NameTaken));
        }
        if order.needs_other_copy && !self.has_other_copy(order).await? {
            return Ok(Some(Problem::LastCopy));
        }
        self.probe(order)
    }
    async fn has_other_copy(&self, order: &Order<J::Claim>) -> Result<bool> {
        for copy in self.journal.other_copies(&order.claim).await? {
            match self.files.check(&copy, &order.expected) {
                Ok(Some(Checked { same: true, .. })) => return Ok(true),
                Err(error) if !lasting(&error) => return Err(error),
                // Also a copy that cannot be read is none.
                _ => (),
            }
        }
        Ok(false)
    }
    /// The way back needs a second name for the file. Some systems refuse that for files
    /// of another account, so try it while the file still has its own name.
    fn probe(&self, order: &Order<J::Claim>) -> Result<Option<Problem>> {
        for (operation, probe, slot, _) in self.slots()? {
            if probe && operation == order.id {
                self.files.drop_slot(&slot)?;
            }
        }
        let slot = Slot::probe(order.id, order.fence);
        let problem = match self.files.link(&order.from, &slot.path())? {
            Linked::Done => {
                let seen = self.files.check(&slot.path(), &order.expected)?;
                let listed = self.inode(&slot.path())?;
                // Without lasting entry numbers no later step could recognize the file.
                (seen.map(|seen| seen.inode) != listed).then_some(Problem::NotAllowed)
            }
            Linked::Missing => Some(Problem::FileMissing),
            Linked::Taken | Linked::Refused => Some(Problem::NotAllowed),
        };
        self.files.drop_slot(&slot)?;
        Ok(problem)
    }

    async fn take(
        &self,
        order: &Order<J::Claim>,
        at: &FilePath,
        problem: Option<Problem>,
        known: Option<u64>,
        refused: &Refusals,
    ) -> Result<Next> {
        // On its way back from a name that another place got, the photo is still there. Only
        // the photo itself counts then, not what an earlier claim took meanwhile.
        let held = if problem.is_some() && known.is_some() {
            self.slot_of(order.id, known)?.is_some()
        } else {
            !self.held(order.id)?.is_empty()
        };
        if !held {
            // Taking needs more rights in the folder than the probe.
            let taken = self.files.take(at, &Slot::new(order.id, order.fence));
            let stop = match taken {
                Err(error) if lasting(&error) => Some(Problem::NotAllowed),
                taken => taken.map(|_| None)?,
            };
            // The list decides and not the answer: it can be the answer to a repeated
            // request whose first one did the work, or an earlier claim took the file.
            if self.held(order.id)?.is_empty() {
                let problem = problem.or(stop).unwrap_or(Problem::FileMissing);
                return Ok(Next::Close(Some(problem), None));
            }
        }
        let Some(held) = self.choose_held(order, known)? else {
            return Err(changed());
        };
        let photo = held.photo;
        let home = if photo { &order.from } else { at };
        let target = |way: Way, problem| {
            Next::Step(Step::Link(Target {
                at: way.at,
                home: home.clone(),
                problem,
                photo,
                inode: held.inode,
                aside: way.aside,
            }))
        };
        let problem = if !held.same {
            problem.or(Some(if held.readable {
                Problem::OtherBytes
            } else {
                Problem::Unreadable
            }))
        } else if problem.is_some() {
            problem
        } else {
            // The name can hold a file or a place that came after the first look.
            match self.free(order, None).await {
                Ok(Some(at)) => return Ok(target(Way { at, aside: false }, None)),
                Ok(None) => Some(Problem::NameTaken),
                Err(error) if lasting(&error) => Some(Problem::NotAllowed),
                Err(error) => return Err(error),
            }
        };
        let way = self
            .way_back(&order.root, order.place, home, held.inode, refused)
            .await?;
        Ok(target(way, problem))
    }

    async fn link(
        &self,
        order: &Order<J::Claim>,
        target: &Target,
        refused: &mut Refusals,
    ) -> Result<Next> {
        let Some(slot) = self.slot_of(order.id, Some(target.inode))? else {
            // The work was done before a restart, or someone emptied the working folder.
            let arrived = match self.inode(&target.at) {
                Err(error) if lasting(&error) => false,
                there => there? == Some(target.inode),
            };
            return Ok(if target.photo && arrived {
                Next::Close(target.problem, Some(target.at.clone()))
            } else {
                Next::Close(Some(target.problem.unwrap_or(Problem::FileMissing)), None)
            });
        };
        let mut target = target.clone();
        let way = Way {
            at: target.at.clone(),
            aside: target.aside,
        };
        match self.place(&slot, target.inode, &way)? {
            Linked::Done => return Ok(Next::Step(Step::Drop(target))),
            Linked::Missing => return Ok(Next::Step(Step::Link(target))),
            Linked::Taken => {
                target.problem.get_or_insert(Problem::NameTaken);
            }
            Linked::Refused => {
                if target.problem.is_some() {
                    refused.push((way.parent().to_owned(), way.aside));
                }
                target.problem.get_or_insert(Problem::NotAllowed);
            }
        }
        let way = self
            .way_back(
                &order.root,
                order.place,
                &target.home,
                target.inode,
                refused,
            )
            .await?;
        target.at = way.at;
        target.aside = way.aside;
        Ok(Next::Step(Step::Link(target)))
    }
    /// Gives the held file its name.
    fn place(&self, slot: &Slot, inode: u64, way: &Way) -> Result<Linked> {
        if way.aside {
            return self.files.set_aside(slot, &way.at);
        }
        let linked = self.files.link(&slot.path(), &way.at)?;
        // The answer to a repeated request, or the work of an earlier claim.
        Ok(
            if linked == Linked::Taken && self.inode(&way.at)? == Some(inode) {
                Linked::Done
            } else {
                linked
            },
        )
    }

    /// The private name goes only while the new one holds the same file.
    fn drop_slot(&self, order: &Order<J::Claim>, target: &Target) -> Result<Next> {
        if let Some(slot) = self.slot_of(order.id, Some(target.inode))? {
            if self.inode(&target.at)? != Some(target.inode) {
                return Ok(Next::Step(Step::Link(target.clone())));
            }
            self.files.drop_slot(&slot)?;
        }
        Ok(Next::Close(
            target.problem,
            target.photo.then(|| target.at.clone()),
        ))
    }

    /// Everything of ours in the working folder. The last value: packed in a folder.
    fn slots(&self) -> Result<Vec<(Uuid, bool, Slot, bool)>> {
        let entries = match self.files.names(WORK_FOLDER)? {
            Folder::Open { entries, .. } => entries,
            Folder::Missing => Vec::new(),
            Folder::Blocked => return Err(Error::unavailable("The working folder is no folder.")),
        };
        let slots = entries.iter().filter_map(|entry| {
            let packed = entry.name.strip_suffix(FOLDER);
            let (id, probe, slot) = Slot::parse(packed.unwrap_or(&entry.name))?;
            Some((id, probe, slot, packed.is_some()))
        });
        Ok(slots.collect())
    }
    fn held(&self, operation: Uuid) -> Result<Vec<Slot>> {
        loop {
            let mut slots = self.slots()?;
            slots.retain(|(id, probe, _, _)| *id == operation && !probe);
            let packed: Vec<_> = slots.iter().filter(|slot| slot.3).collect();
            if packed.is_empty() {
                let mut held: Vec<Slot> = slots.into_iter().map(|slot| slot.2).collect();
                held.sort_by(|a, b| a.0.cmp(&b.0));
                return Ok(held);
            }
            for (_, _, slot, _) in packed {
                self.files.unpack(slot)?;
            }
        }
    }
    /// The held file that is the photo, or the first one. More than one exists only after
    /// a late claim. The rest goes back when the intent is closed.
    fn choose_held(&self, order: &Order<J::Claim>, known: Option<u64>) -> Result<Option<Held>> {
        let (mut photo, mut other) = (None, None);
        for slot in self.held(order.id)? {
            let Some(seen) = self.look(&slot, &order.expected)? else {
                continue;
            };
            let held = Held {
                inode: seen.inode,
                photo: seen.same || known == Some(seen.inode),
                same: seen.same,
                readable: seen.readable,
            };
            if known == Some(held.inode) {
                return Ok(Some(held));
            }
            if held.photo {
                photo.get_or_insert(held);
            } else {
                other.get_or_insert(held);
            }
        }
        Ok(photo.or(other))
    }
    /// The slot of the file that a step was written for. Others go back as strays.
    fn slot_of(&self, operation: Uuid, inode: Option<u64>) -> Result<Option<Slot>> {
        for slot in self.held(operation)? {
            let seen = self.look(&slot, &nothing())?;
            if seen.is_some_and(|seen| Some(seen.inode) == inode) {
                return Ok(Some(slot));
            }
        }
        Ok(None)
    }
    /// Reads a held file. NFS can remember which file had the old name and show that one
    /// after the move, although the server moved another. Listing the folder corrects it.
    fn look(&self, slot: &Slot, expected: &Expected) -> Result<Option<Checked>> {
        for _ in 0..3 {
            let listed = self.inode(&slot.path())?;
            let seen = self.files.check(&slot.path(), expected)?;
            if seen.map(|seen| seen.inode) == listed {
                return Ok(seen);
            }
        }
        Err(changed())
    }
    fn inode(&self, at: &FilePath) -> Result<Option<u64>> {
        Ok(match self.files.names(&at.folder)? {
            Folder::Open { entries, .. } => entries
                .iter()
                .find(|entry| entry.name == at.name)
                .map(|entry| entry.inode),
            _ => None,
        })
    }

    /// The target in the spelling of its folder, when nothing holds the name.
    /// `moving` is the file itself, while it still has its old name.
    async fn free(
        &self,
        order: &Order<J::Claim>,
        moving: Option<&FilePath>,
    ) -> Result<Option<FilePath>> {
        let wanted = &order.to;
        let (folder, entries) = match self.files.names(&wanted.folder)? {
            Folder::Open { folder, entries } => (folder, entries),
            Folder::Missing => (wanted.folder.clone(), Vec::new()),
            Folder::Blocked => return Ok(None),
        };
        let key = collision_key(&wanted.name);
        let own = moving.filter(|path| path.folder == folder);
        let at = FilePath {
            folder,
            name: wanted.name.clone(),
        };
        let held = NameUse {
            other_file: entries.iter().any(|entry| {
                collision_key(&entry.name) == key && own.is_none_or(|own| own.name != entry.name)
            }),
            other_place: self
                .journal
                .name_taken(&order.root, &at, Some(order.place))
                .await?,
            ..NameUse::default()
        };
        Ok((held.holder() == Holder::Nobody).then_some(at))
    }
    /// The old name, or the first free one beside it. When that folder cannot take a file
    /// any more, the top of the archive. When neither gives the file a second name, a new
    /// folder in one of them.
    async fn way_back(
        &self,
        root: &str,
        place: i64,
        home: &FilePath,
        inode: u64,
        refused: &Refusals,
    ) -> Result<Way> {
        let folders = [home.folder.as_str(), ""];
        for (folder, aside) in folders
            .map(|folder| (folder, false))
            .into_iter()
            .chain(folders.map(|folder| (folder, true)))
        {
            let (folder, entries) = match self.files.names(folder) {
                Ok(Folder::Open { folder, entries }) => (folder, entries),
                Ok(Folder::Missing) => (folder.to_owned(), Vec::new()),
                Ok(Folder::Blocked) => continue,
                Err(error) if lasting(&error) => continue,
                Err(error) => return Err(error),
            };
            if refused.contains(&(folder.clone(), aside)) {
                continue;
            }
            let taken: HashSet<String> = entries.iter().map(|e| collision_key(&e.name)).collect();
            let stem = Path::new(&home.name).file_stem();
            let stem = stem.and_then(|stem| stem.to_str()).unwrap_or(&home.name);
            for number in 1 + u32::from(aside).. {
                let (name, at) = if aside {
                    let name = numbered(stem, number);
                    let parent = if folder.is_empty() { "" } else { "/" };
                    let at = FilePath {
                        folder: format!("{folder}{parent}{name}"),
                        name: home.name.clone(),
                    };
                    (name, at)
                } else {
                    let name = numbered(&home.name, number);
                    let at = FilePath {
                        folder: folder.clone(),
                        name: name.clone(),
                    };
                    (name, at)
                };
                // An earlier attempt can have given it this name already.
                let own = entries.iter().any(|e| e.name == name && e.inode == inode);
                let held = NameUse {
                    other_file: !own && taken.contains(&collision_key(&name)),
                    other_place: self.journal.name_taken(root, &at, Some(place)).await?,
                    ..NameUse::default()
                };
                if held.holder() == Holder::Nobody {
                    return Ok(Way { at, aside });
                }
            }
        }
        Err(Error::unavailable(
            "No folder takes the file back. It waits in the working folder.",
        ))
    }

    /// Files that no claim holds. They exist only when a claim lost its lease and still
    /// moved a file afterwards. One that cannot go back does not keep the others.
    async fn return_strays(&self) -> Result<()> {
        let mut result = Ok(());
        // First what is packed in a folder, then everything.
        for unpack in [true, false] {
            for (operation, probe, slot, packed) in self.slots()? {
                if packed == unpack {
                    let done = self.finish_stray(operation, probe, &slot, packed).await;
                    result = result.and(done);
                }
            }
        }
        result
    }
    async fn finish_stray(
        &self,
        operation: Uuid,
        probe: bool,
        slot: &Slot,
        packed: bool,
    ) -> Result<()> {
        match self.journal.source(operation).await? {
            Source::Closed(_) if packed => self.files.unpack(slot),
            Source::Closed(_) if probe => self.files.drop_slot(slot),
            Source::Closed(source) => self.return_stray(slot, &source).await,
            Source::Busy => Ok(()),
            Source::Unknown => {
                let mut unknown = self.unknown.lock().unwrap_or_else(|e| e.into_inner());
                if unknown.insert(operation) {
                    tracing::warn!(%operation, "A file in the working folder has no intent.");
                }
                Ok(())
            }
        }
    }
    async fn return_stray(&self, slot: &Slot, source: &Closed) -> Result<()> {
        let Some(seen) = self.look(slot, &source.expected)? else {
            return Ok(());
        };
        // The photo belongs where the database has it, unless something is there, and
        // everything else where it was. A name beside that differs only in case was there
        // before.
        let mut exact = source.now.as_ref().filter(|_| seen.same);
        exact = exact.or(Some(&source.from));
        if let Some(at) = exact {
            match self.inode(at) {
                Ok(None) => (),
                Ok(Some(_)) => exact = None,
                // The folder does not let us in any more, see `way_back`.
                Err(error) if lasting(&error) => exact = None,
                Err(error) => return Err(error),
            }
        }
        let home = exact.unwrap_or(&source.from);
        let mut refused = Refusals::new();
        for _ in 0..ROUNDS {
            let way = if let Some(at) = exact.take().cloned() {
                Way { at, aside: false }
            } else {
                self.way_back(&source.root, source.place, home, seen.inode, &refused)
                    .await?
            };
            match self.place(slot, seen.inode, &way)? {
                Linked::Done => {
                    if !way.aside {
                        if self.inode(&way.at)? != Some(seen.inode) {
                            continue;
                        }
                        self.files.drop_slot(slot)?;
                    }
                    tracing::warn!("A file left by a late move was put back.");
                    return Ok(());
                }
                Linked::Taken => (),
                Linked::Missing => return Ok(()),
                Linked::Refused => refused.push((way.parent().to_owned(), way.aside)),
            }
        }
        Err(changed())
    }
}
impl<F, J> Mover<F, J>
where
    F: ArchiveFiles + Send + Sync + 'static,
    J: MoveJournal + Send + Sync + 'static,
{
    /// [`Self::run_once`] on a thread of its own. A caller that goes away does not end a
    /// move between two steps.
    pub async fn run(self: Arc<Self>) -> Result<Outcome> {
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || runtime.block_on(self.run_once()))
            .await
            .map_err(|_| Error::unavailable("The archive writer stopped unexpectedly."))?
    }
}
/// No file has these bytes, so a check for them reads nothing.
fn nothing() -> Expected {
    Expected {
        byte_size: u64::MAX,
        sha256: String::new(),
        sha512: None,
        blake3: String::new(),
    }
}
/// The archive refuses this, and asking again does not help.
fn lasting(error: &Error) -> bool {
    matches!(error.kind, ErrorKind::Conflict | ErrorKind::Invalid)
}
fn changed() -> Error {
    Error::unavailable("The working folder changed while it was read.")
}
