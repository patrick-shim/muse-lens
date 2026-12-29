//! The archive writer: renames a photo, moves it to the trash, restores it or deletes it out of
//! the trash. SPECS.md, section "Changing files on the NAS".
//!
//! It never copies or replaces a photo, and deletes one only when the owner asked for exactly
//! that. Then the last step is not a new name but the end of the private one. The file is taken into a private folder,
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
mod ports;
mod step;
mod way_back;
mod working_folder;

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

pub use ports::*;
use step::*;
use way_back::*;

/// Holds files only while they move. Nothing cleans it by age.
pub const WORK_FOLDER: &str = ".muselens-work";
/// Longer than reading one photo several times. Every step extends it.
pub const LEASE: Duration = Duration::from_secs(5 * 60);
/// Steps of one run. Only an archive that changes all the time needs more.
const ROUNDS: usize = 60;
/// The code of the error when another program keeps a file where it is.
pub const IN_USE: &str = "file_in_use";
const PROBE: &str = ".probe";
const FOLDER: &str = ".folder";

/// Why a move stopped. The photo keeps its place, maybe under another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    FileMissing,
    /// The name holds something else than the photo. It was left or put back there.
    OtherBytes,
    /// The archive does not give the bytes of the file.
    Unreadable,
    /// Another program has the file and the archive does not let it move meanwhile.
    InUse,
    NameTaken,
    /// No other copy of the photo was found on the NAS.
    LastCopy,
    NotAllowed,
}
impl Problem {
    pub const ALL: [Self; 7] = [
        Self::FileMissing,
        Self::OtherBytes,
        Self::Unreadable,
        Self::InUse,
        Self::NameTaken,
        Self::LastCopy,
        Self::NotAllowed,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::FileMissing => "file_missing",
            Self::OtherBytes => "other_bytes",
            Self::Unreadable => "unreadable",
            Self::InUse => IN_USE,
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
    /// The file is gone for good, as the owner asked.
    Deleted(Uuid),
    Stopped(Uuid, Problem),
    /// Another claim owns the intent. Nothing was undone, it continues from here.
    Lost(Uuid),
}

/// What to do after one step.
enum Next {
    Step(Step),
    /// The intent can be closed. `at`: where the photo is.
    Close(Option<Problem>, Option<FilePath>),
}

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
                Step::Erase(inode) => self.erase(order, *inode)?,
            };
            step = match next {
                Next::Step(step) => step,
                Next::Close(problem, at) => {
                    let code = problem.map(Problem::code);
                    match self.journal.close(&order.claim, code, at.as_ref()).await {
                        Ok(true) => {
                            return Ok(match problem {
                                None if order.for_good => Outcome::Deleted(order.id),
                                None => Outcome::Done(order.id),
                                Some(problem) => Outcome::Stopped(order.id, problem),
                            });
                        }
                        Ok(false) => return Ok(Outcome::Lost(order.id)),
                        // The database gave the name to another place meanwhile. Two places
                        // cannot share it, so the photo goes on to a free one.
                        Err(error)
                            if error.kind == ErrorKind::Conflict
                                && at.is_some()
                                && !matches!(step, Step::Erase(_)) =>
                        {
                            Step::Take {
                                at: at.ok_or(error)?,
                                problem: problem.or(Some(Problem::NameTaken)),
                                photo: match &step {
                                    Step::Intent => None,
                                    Step::Take { photo, .. } => *photo,
                                    Step::Link(target) | Step::Drop(target) => Some(target.inode),
                                    Step::Erase(inode) => Some(*inode),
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
            None if order.from == order.to && !order.for_good => {
                Next::Close(None, Some(order.to.clone()))
            }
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
        // What is deleted needs no name.
        if order.from == order.to || order.for_good {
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
                // Waiting for one file would hold up every other one. It is asked again later.
                // Only while it still has the name that the database knows.
                Err(error) if error.code == IN_USE && problem.is_none() && *at == order.from => {
                    Some(Problem::InUse)
                }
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
        } else if order.for_good {
            return Ok(Next::Step(Step::Erase(held.inode)));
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
