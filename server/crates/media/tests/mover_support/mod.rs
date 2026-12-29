//! Runs the archive writer against an archive on which the owner, crashes and lost answers
//! act between any two calls. Every file is followed by its entry number: the writer never
//! copies, so a file is lost when its number has no name outside the working folder.
use muselens_core::{Error, ErrorKind, Result, names::photo_names::collision_key};
use muselens_media::base::bytes::hash_bytes;
use muselens_media::mover::{
    ArchiveFiles, Checked, Closed, Entry, Expected, FilePath, Folder, IN_USE, Lease, Linked,
    MoveJournal, Mover, Order, Outcome, Slot, Source, WORK_FOLDER,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    future::Future,
    pin::pin,
    sync::LazyLock,
    task::{Context, Poll, Waker},
};
use uuid::Uuid;

pub const PHOTO: &str = "the photo";
pub const ARCHIVE: Uuid = Uuid::from_u128(1);
pub const OPERATION: Uuid = Uuid::from_u128(7);
const PLACE: i64 = 7;

pub fn path(text: &str) -> FilePath {
    let (folder, name) = text.rsplit_once('/').unwrap_or(("", text));
    FilePath {
        folder: folder.into(),
        name: name.into(),
    }
}
pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("Nothing here waits"),
    }
}

/// An archive that the owner can reach beside the writer.
pub trait Disk: ArchiveFiles {
    fn put(&self, at: &FilePath, content: &str) -> u64;
    /// Something that cannot get a second name: a file of another account, or a folder.
    fn put_foreign(&self, at: &FilePath, content: &str) -> u64;
    /// The file belongs to another account from now on.
    fn give_away(&self, at: &FilePath);
    /// From now on nobody can read the file.
    fn damage(&self, at: &FilePath);
    /// Whether something that [`Self::all`] does not list by this name is there.
    fn blocked(&self, at: &FilePath) -> bool;
    fn overwrite(&self, at: &FilePath, content: &str);
    fn delete(&self, at: &FilePath);
    fn rename(&self, from: &FilePath, to: &FilePath);
    /// Every name with its entry number and content.
    fn all(&self) -> Vec<(FilePath, u64, String)>;
}

/// Behaves like an NFS mount at its worst: what a name led to once is remembered until the
/// folder was listed five times, moves along when the name moves, and is used for reading
/// and for new names.
#[derive(Default)]
pub struct Memory(RefCell<MemoryState>);
#[derive(Default)]
struct MemoryState {
    names: BTreeMap<(String, String), u64>,
    content: HashMap<u64, String>,
    folders: BTreeSet<String>,
    /// The file and how many listings it is still remembered.
    remembered: HashMap<(String, String), (u64, u8)>,
    created: u64,
    refuse_links_to: Option<String>,
    foreign: HashSet<u64>,
    damaged: HashSet<u64>,
    in_use: HashSet<u64>,
}
impl MemoryState {
    fn lookup(&mut self, at: &FilePath) -> Option<u64> {
        let key = (at.folder.clone(), at.name.clone());
        if let Some((old, _)) = self.remembered.get(&key)
            && self.names.values().any(|inode| inode == old)
        {
            return Some(*old);
        }
        let found = self.names.get(&key).copied()?;
        self.remembered.insert(key, (found, 5));
        Some(found)
    }
}
impl Memory {
    /// The NAS lets nobody move the file while another program has it.
    pub fn use_file(&self, at: &FilePath, in_use: bool) {
        let mut disk = self.0.borrow_mut();
        let inode = disk.names[&key(at)];
        if in_use {
            disk.in_use.insert(inode);
        } else {
            disk.in_use.remove(&inode);
        }
    }
    pub fn refuse_links_to(&self, folder: &str) {
        self.0.borrow_mut().refuse_links_to = Some(folder.into());
    }
}
fn key(at: &FilePath) -> (String, String) {
    (at.folder.clone(), at.name.clone())
}
impl Disk for Memory {
    fn put(&self, at: &FilePath, content: &str) -> u64 {
        let mut disk = self.0.borrow_mut();
        disk.created += 1;
        let inode = disk.created;
        disk.folders.insert(at.folder.clone());
        disk.names.insert(key(at), inode);
        disk.content.insert(inode, content.into());
        inode
    }
    fn put_foreign(&self, at: &FilePath, content: &str) -> u64 {
        let inode = self.put(at, content);
        self.0.borrow_mut().foreign.insert(inode);
        inode
    }
    fn give_away(&self, at: &FilePath) {
        let mut disk = self.0.borrow_mut();
        let inode = disk.names[&key(at)];
        disk.foreign.insert(inode);
    }
    fn damage(&self, at: &FilePath) {
        let mut disk = self.0.borrow_mut();
        let inode = disk.names[&key(at)];
        disk.damaged.insert(inode);
    }
    fn blocked(&self, _: &FilePath) -> bool {
        false
    }
    fn overwrite(&self, at: &FilePath, content: &str) {
        let mut disk = self.0.borrow_mut();
        let inode = disk.names[&key(at)];
        disk.content.insert(inode, content.into());
    }
    fn delete(&self, at: &FilePath) {
        self.0.borrow_mut().names.remove(&key(at));
    }
    fn rename(&self, from: &FilePath, to: &FilePath) {
        let mut disk = self.0.borrow_mut();
        let inode = disk.names.remove(&key(from)).unwrap();
        disk.folders.insert(to.folder.clone());
        disk.names.insert(key(to), inode);
    }
    fn all(&self) -> Vec<(FilePath, u64, String)> {
        let disk = self.0.borrow();
        disk.names
            .iter()
            .map(|((folder, name), inode)| {
                let at = FilePath {
                    folder: folder.clone(),
                    name: name.clone(),
                };
                (at, *inode, disk.content[inode].clone())
            })
            .collect()
    }
}
impl ArchiveFiles for Memory {
    fn archive(&self) -> Uuid {
        ARCHIVE
    }
    fn names(&self, folder: &str) -> Result<Folder> {
        let mut disk = self.0.borrow_mut();
        disk.remembered.retain(|(parent, _), (_, listings)| {
            *listings -= u8::from(parent == folder);
            *listings > 0
        });
        if !folder.is_empty() && !disk.folders.contains(folder) {
            return Ok(Folder::Missing);
        }
        let entries = disk
            .names
            .iter()
            .filter(|((parent, _), _)| parent == folder);
        let below = |path: &String| {
            let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
            (above == folder && !name.is_empty()).then(|| Entry {
                name: name.to_owned(),
                inode: 0,
            })
        };
        Ok(Folder::Open {
            folder: folder.into(),
            entries: entries
                .map(|((_, name), inode)| Entry {
                    name: name.clone(),
                    inode: *inode,
                })
                .chain(disk.folders.iter().filter_map(below))
                .collect(),
        })
    }
    fn check(&self, at: &FilePath, expected: &Expected) -> Result<Option<Checked>> {
        let mut disk = self.0.borrow_mut();
        Ok(disk.lookup(at).map(|inode| {
            let readable = !disk.damaged.contains(&inode);
            let same = expected.byte_size == PHOTO.len() as u64 && disk.content[&inode] == PHOTO;
            Checked {
                inode,
                same: same && readable,
                readable,
            }
        }))
    }
    fn take(&self, from: &FilePath, slot: &Slot) -> Result<bool> {
        let mut disk = self.0.borrow_mut();
        let to = (WORK_FOLDER.to_owned(), slot.name().to_owned());
        assert!(
            !disk.names.contains_key(&to),
            "A held file would be replaced"
        );
        if disk
            .names
            .get(&key(from))
            .is_some_and(|inode| disk.in_use.contains(inode))
        {
            return Err(Error::new(
                ErrorKind::Unavailable,
                IN_USE,
                "Synthetic: the file is in use",
            ));
        }
        let Some(inode) = disk.names.remove(&key(from)) else {
            return Ok(false);
        };
        let seen = disk
            .remembered
            .remove(&key(from))
            .map_or(inode, |seen| seen.0);
        disk.remembered.insert(to.clone(), (seen, 5));
        disk.folders.insert(WORK_FOLDER.into());
        disk.names.insert(to, inode);
        Ok(true)
    }
    fn link(&self, from: &FilePath, to: &FilePath) -> Result<Linked> {
        let mut disk = self.0.borrow_mut();
        let Some(inode) = disk.lookup(from) else {
            return Ok(Linked::Missing);
        };
        if disk.refuse_links_to.as_ref() == Some(&to.folder) || disk.foreign.contains(&inode) {
            return Ok(Linked::Refused);
        }
        if disk.names.contains_key(&key(to)) {
            return Ok(Linked::Taken);
        }
        disk.folders.insert(to.folder.clone());
        disk.names.insert(key(to), inode);
        disk.remembered.insert(key(to), (inode, 5));
        Ok(Linked::Done)
    }
    fn drop_slot(&self, slot: &Slot) -> Result<()> {
        let name = (WORK_FOLDER.to_owned(), slot.name().to_owned());
        let mut disk = self.0.borrow_mut();
        disk.names.remove(&name);
        disk.remembered.remove(&name);
        Ok(())
    }
    fn set_aside(&self, slot: &Slot, to: &FilePath) -> Result<Linked> {
        let mut disk = self.0.borrow_mut();
        let name = (WORK_FOLDER.to_owned(), slot.name().to_owned());
        let above = to.folder.rsplit_once('/').unwrap_or(("", &to.folder));
        let taken = disk
            .names
            .contains_key(&(above.0.to_owned(), above.1.to_owned()))
            || disk.names.keys().any(|(folder, _)| *folder == to.folder);
        if !disk.names.contains_key(&name) {
            return Ok(Linked::Missing);
        }
        if taken {
            return Ok(Linked::Taken);
        }
        let inode = disk.names.remove(&name).unwrap();
        disk.remembered.remove(&name);
        disk.folders.insert(to.folder.clone());
        disk.names.insert(key(to), inode);
        Ok(Linked::Done)
    }
    fn unpack(&self, _: &Slot) -> Result<()> {
        unreachable!("A move of a folder is one step here")
    }
}

#[derive(Clone, Debug)]
pub enum Act {
    Delete(FilePath),
    /// A new file under this name. What had it before is gone, by the owner's hand.
    Put(FilePath),
    PutForeign(FilePath),
    GiveAway(FilePath),
    Damage(FilePath),
    /// Other bytes in the same file.
    Overwrite(FilePath),
    Move(FilePath, FilePath),
    /// The database gives the name to another place.
    Register(FilePath),
    /// The lease ended and another program claimed the intent.
    Claimed,
}
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    /// The call fails and changed nothing.
    Fail,
    /// It did its work, but the answer was lost.
    Lost,
    CrashBefore,
    CrashAfter,
    /// The program is given up, but the call reaches the archive this many calls later.
    Late(usize),
}
#[derive(Clone, Debug)]
pub enum Event {
    Owner(Act),
    Fault(Fault),
}
enum Change {
    Take(FilePath, Slot),
    Link(FilePath, FilePath),
    Drop(Slot),
    Aside(Slot, FilePath),
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub from: &'static str,
    pub to: &'static str,
    pub files: Vec<(&'static str, &'static str)>,
    pub needs_other_copy: bool,
    pub for_good: bool,
}

#[derive(Default)]
struct State {
    calls: usize,
    events: Vec<(usize, Event)>,
    late: Vec<(usize, Change)>,
    crashed: bool,
    created: usize,
    /// Files that must have a name at the end, with their content.
    kept: HashMap<u64, String>,
    acted: bool,
    claimed: bool,
    overwritten: bool,
    photo: u64,
    /// The owner changed, moved or deleted the photo itself.
    photo_touched: bool,
    /// A call that came after the end of the intent took the photo from its place.
    photo_taken_late: bool,
    photo_given_away: bool,
    /// A call that came late gave a file a name, maybe a second one for good.
    linked_late: bool,
    /// Database.
    open: bool,
    fence: i64,
    step: String,
    place: String,
    other_places: Vec<FilePath>,
    problem: Option<String>,
}
pub struct Rig<D> {
    pub disk: D,
    scenario: Scenario,
    state: RefCell<State>,
}
fn text(at: &FilePath) -> String {
    if at.folder.is_empty() {
        at.name.clone()
    } else {
        format!("{}/{}", at.folder, at.name)
    }
}
fn away() -> Error {
    Error::unavailable("away")
}
impl<D: Disk> Rig<D> {
    pub fn new(disk: D, scenario: &Scenario, events: Vec<(usize, Event)>) -> Self {
        let mut kept = HashMap::new();
        let photo = disk.put(&path(scenario.from), PHOTO);
        kept.insert(photo, PHOTO.to_owned());
        for (at, content) in &scenario.files {
            kept.insert(disk.put(&path(at), content), (*content).to_owned());
        }
        Self {
            disk,
            scenario: scenario.clone(),
            state: RefCell::new(State {
                events,
                photo,
                kept,
                open: true,
                step: "intent".into(),
                place: scenario.from.into(),
                ..State::default()
            }),
        }
    }
    fn holds(&self, at: &FilePath) -> Option<u64> {
        self.disk
            .all()
            .into_iter()
            .find(|(found, _, _)| found == at)
            .map(|(_, inode, _)| inode)
    }
    fn act(&self, act: &Act) {
        let mut state = self.state.borrow_mut();
        state.created += 1;
        if matches!(act, Act::Claimed) {
            state.fence += 1;
            state.claimed = true;
            return;
        }
        let content = format!("owner {}", state.created);
        if let Act::Delete(at) | Act::Put(at) | Act::PutForeign(at) | Act::Move(at, _) = act
            && self.holds(at) == Some(state.photo)
        {
            state.photo_touched = true;
        }
        match act {
            Act::Delete(at) => {
                let Some(inode) = self.holds(at) else { return };
                state.kept.remove(&inode);
                self.disk.delete(at);
            }
            Act::Put(at) | Act::PutForeign(at) => {
                if self.disk.blocked(at) {
                    return;
                }
                if let Some(inode) = self.holds(at) {
                    state.kept.remove(&inode);
                    self.disk.delete(at);
                }
                let inode = if matches!(act, Act::Put(_)) {
                    self.disk.put(at, &content)
                } else {
                    self.disk.put_foreign(at, &content)
                };
                state.kept.insert(inode, content);
            }
            Act::GiveAway(at) => {
                if let Some(inode) = self.holds(at) {
                    self.disk.give_away(at);
                    state.photo_given_away |= inode == state.photo;
                }
            }
            Act::Damage(at) => {
                if self.holds(at).is_none() {
                    return;
                }
                self.disk.damage(at);
            }
            Act::Overwrite(at) => {
                let Some(inode) = self.holds(at) else { return };
                self.disk.overwrite(at, &content);
                state.kept.insert(inode, content);
                state.overwritten = true;
            }
            Act::Move(from, to) => {
                let (Some(_), None) = (self.holds(from), self.holds(to)) else {
                    return;
                };
                if self.disk.blocked(to) {
                    return;
                }
                self.disk.rename(from, to);
            }
            Act::Register(at) => {
                if text(at) != state.place && state.open {
                    state.other_places.push(at.clone());
                }
                return;
            }
            Act::Claimed => unreachable!(),
        }
        state.acted = true;
    }
    fn change(&self, change: Change) {
        let _ = match change {
            Change::Take(from, slot) => {
                let mut state = self.state.borrow_mut();
                state.photo_taken_late |= !state.open && self.holds(&from) == Some(state.photo);
                self.disk.take(&from, &slot).map(|_| ())
            }
            Change::Link(from, to) => {
                self.state.borrow_mut().linked_late = true;
                self.disk.link(&from, &to).map(|_| ())
            }
            Change::Drop(slot) => self.drop_slot(&slot),
            Change::Aside(slot, to) => self.disk.set_aside(&slot, &to).map(|_| ()),
        };
    }
    /// The last name of a file goes only when the owner wants just that, and only of the photo.
    fn drop_slot(&self, slot: &Slot) -> Result<()> {
        let all = self.disk.all();
        let held = all
            .iter()
            .find(|(at, ..)| at.folder == WORK_FOLDER && at.name == slot.name());
        if let Some((_, inode, content)) = held
            && self.scenario.for_good
            && content == PHOTO
            && all.iter().filter(|(_, other, _)| other == inode).count() == 1
        {
            let mut state = self.state.borrow_mut();
            assert!(state.open, "Deleted after the end");
            state.kept.remove(inode);
        }
        self.disk.drop_slot(slot)
    }
    /// One call of the writer. What is planned for this moment happens first.
    fn call<T>(&self, change: Option<Change>, run: impl FnOnce() -> Result<T>) -> Result<T> {
        if self.state.borrow().crashed {
            return Err(away());
        }
        let (now, due, late) = {
            let mut state = self.state.borrow_mut();
            state.calls += 1;
            let now = state.calls;
            let split = |at: &usize| *at <= now;
            let (due, events) = std::mem::take(&mut state.events)
                .into_iter()
                .partition(|(at, _)| split(at));
            state.events = events;
            let (ready, late): (Vec<_>, Vec<_>) = std::mem::take(&mut state.late)
                .into_iter()
                .partition(|(at, _)| split(at));
            state.late = late;
            let due: Vec<(usize, Event)> = due;
            (now, due, ready)
        };
        for (_, change) in late {
            self.change(change);
        }
        let mut fault = None;
        for (_, event) in due {
            match event {
                Event::Owner(act) => self.act(&act),
                Event::Fault(planned) => fault = Some(planned),
            }
        }
        let Some(fault) = fault else { return run() };
        match fault {
            Fault::Fail => (),
            Fault::Lost => drop(run()),
            Fault::CrashBefore => self.state.borrow_mut().crashed = true,
            Fault::CrashAfter => {
                drop(run());
                self.state.borrow_mut().crashed = true;
            }
            Fault::Late(after) => {
                let mut state = self.state.borrow_mut();
                state.crashed = true;
                state
                    .late
                    .extend(change.map(|change| (now + after, change)));
            }
        }
        Err(away())
    }
    pub fn continue_from(&self, step: &str) {
        self.state.borrow_mut().step = step.into();
    }
    pub fn owner_changed_something(&self) -> bool {
        let state = self.state.borrow();
        state.acted || state.claimed || !state.other_places.is_empty()
    }
    pub fn photo_taken_late(&self) -> bool {
        self.state.borrow().photo_taken_late
    }
    pub fn calls(&self) -> usize {
        self.state.borrow().calls
    }
    pub fn place(&self) -> String {
        self.state.borrow().place.clone()
    }
    pub fn problem(&self) -> Option<String> {
        self.state.borrow().problem.clone()
    }
    pub fn listing(&self) -> Vec<(String, String)> {
        let mut all: Vec<_> = self
            .disk
            .all()
            .into_iter()
            .map(|(at, _, content)| (text(&at), content))
            .collect();
        all.sort();
        all
    }
    pub fn run_once(&self) -> Result<Outcome> {
        block_on(Mover::new(Files(self), Journal(self)).run_once())
    }
    /// Restarts the program after every stop until nothing is left to do.
    pub fn settle(&self) -> std::result::Result<Vec<Outcome>, String> {
        let mut outcomes = Vec::new();
        let mut quiet = 0;
        for _ in 0..40 {
            let outcome = self.run_once();
            self.state.borrow_mut().crashed = false;
            quiet = if matches!(outcome, Ok(Outcome::Idle)) {
                quiet + 1
            } else {
                0
            };
            if let Ok(outcome) = outcome {
                outcomes.push(outcome);
            }
            if quiet >= 2 && self.state.borrow().events.is_empty() {
                let late = std::mem::take(&mut self.state.borrow_mut().late);
                if late.is_empty() {
                    return Ok(outcomes);
                }
                for (_, change) in late {
                    self.change(change);
                }
                quiet = 0;
            }
            if quiet >= 2 {
                // An event is planned for a call that no longer comes.
                self.state.borrow_mut().events.clear();
            }
        }
        Err("The writer does not come to rest".into())
    }
    /// What must be true after any history.
    pub fn verify(&self) -> std::result::Result<(), String> {
        let state = self.state.borrow();
        let all = self.disk.all();
        if let Some((at, _, _)) = all.iter().find(|(at, _, _)| at.folder == WORK_FOLDER) {
            return Err(format!("{} stays in the working folder", at.name));
        }
        for (inode, content) in &state.kept {
            let names: Vec<_> = all.iter().filter(|(_, i, _)| i == inode).collect();
            if names.is_empty() {
                return Err(format!("Lost: {content}"));
            }
            if names.iter().any(|(_, _, found)| found != content) {
                return Err(format!("Changed: {content}"));
            }
            if !state.acted && names.len() != 1 {
                return Err(format!("{content} has {} names", names.len()));
            }
        }
        if state.open {
            return Err("The intent is open".into());
        }
        if self.scenario.for_good && state.problem.is_none() {
            // Also when the owner put something else there meanwhile.
            let left = all.iter().any(|(_, inode, _)| *inode == state.photo);
            return if left {
                Err("Recorded as deleted, but there".into())
            } else {
                Ok(())
            };
        }
        if !state.photo_touched {
            let names = all.iter().filter(|(_, inode, _)| *inode == state.photo);
            let names: Vec<_> = names.map(|(at, _, _)| text(at)).collect();
            // Something else can have taken the name before the photo came back, or it can
            // only come back in a new folder. The scanner finds it there.
            let replaced = state.photo_taken_late
                && (state.photo_given_away
                    || self.holds(&path(&state.place)).is_some()
                    || self.disk.blocked(&path(&state.place)));
            let found = names.contains(&state.place) && (names.len() == 1 || state.linked_late);
            if !found && !replaced {
                return Err(format!(
                    "The photo is at {names:?}, but recorded at {}",
                    state.place
                ));
            }
        }
        if !state.acted {
            let at = path(&state.place);
            if !all.iter().any(|(p, _, c)| *p == at && c == PHOTO) {
                return Err(format!("The photo is not at {}", state.place));
            }
            if state.problem.is_none() && state.place != self.scenario.to {
                return Err(format!("Done, but at {}", state.place));
            }
        }
        Ok(())
    }
}

struct Files<'a, D>(&'a Rig<D>);
impl<D: Disk> ArchiveFiles for Files<'_, D> {
    fn archive(&self) -> Uuid {
        ARCHIVE
    }
    fn names(&self, folder: &str) -> Result<Folder> {
        self.0.call(None, || self.0.disk.names(folder))
    }
    fn check(&self, at: &FilePath, expected: &Expected) -> Result<Option<Checked>> {
        self.0.call(None, || self.0.disk.check(at, expected))
    }
    fn take(&self, from: &FilePath, slot: &Slot) -> Result<bool> {
        self.0
            .call(Some(Change::Take(from.clone(), slot.clone())), || {
                self.0.disk.take(from, slot)
            })
    }
    fn link(&self, from: &FilePath, to: &FilePath) -> Result<Linked> {
        self.0
            .call(Some(Change::Link(from.clone(), to.clone())), || {
                let linked = self.0.disk.link(from, to)?;
                // What is deleted gets no name. Another file that was there goes back.
                let named = !self.0.scenario.for_good && *to == path(self.0.scenario.to);
                if linked == Linked::Done && named {
                    let all = self.0.disk.all();
                    let placed = all.iter().find(|(at, _, _)| at == to);
                    let photo = placed.is_some_and(|(_, _, content)| content == PHOTO);
                    assert!(
                        photo || self.0.state.borrow().overwritten,
                        "Another file got the name of the photo"
                    );
                }
                Ok(linked)
            })
    }
    fn drop_slot(&self, slot: &Slot) -> Result<()> {
        self.0
            .call(Some(Change::Drop(slot.clone())), || self.0.drop_slot(slot))
    }
    fn set_aside(&self, slot: &Slot, to: &FilePath) -> Result<Linked> {
        self.0
            .call(Some(Change::Aside(slot.clone(), to.clone())), || {
                self.0.disk.set_aside(slot, to)
            })
    }
    fn unpack(&self, slot: &Slot) -> Result<()> {
        self.0.call(None, || self.0.disk.unpack(slot))
    }
}
/// Follows `sql/compact/moves.sql`.
struct Journal<'a, D>(&'a Rig<D>);
impl<D: Disk> MoveJournal for Journal<'_, D> {
    type Claim = i64;
    async fn claim(&self) -> Result<Option<Order<i64>>> {
        self.0.call(None, || {
            let mut state = self.0.state.borrow_mut();
            if !state.open {
                return Ok(None);
            }
            state.fence += 1;
            Ok(Some(Order {
                id: OPERATION,
                fence: state.fence,
                place: PLACE,
                archive: ARCHIVE,
                root: "nas".into(),
                needs_other_copy: self.0.scenario.needs_other_copy,
                for_good: self.0.scenario.for_good,
                from: path(self.0.scenario.from),
                to: path(self.0.scenario.to),
                expected: expected(),
                step: state.step.clone(),
                claim: state.fence,
            }))
        })
    }
    async fn step(&self, claim: &i64, step: &str, _: Lease) -> Result<bool> {
        self.0.call(None, || {
            let mut state = self.0.state.borrow_mut();
            let own = state.open && state.fence == *claim;
            if own {
                state.step = step.into();
            }
            Ok(own)
        })
    }
    async fn close(
        &self,
        claim: &i64,
        problem: Option<&str>,
        at: Option<&FilePath>,
    ) -> Result<bool> {
        self.0.call(None, || {
            let mut state = self.0.state.borrow_mut();
            if !state.open || state.fence != *claim {
                return Ok(false);
            }
            if let Some(at) = at {
                let same = |p: &FilePath| collision_key(&text(p)) == collision_key(&text(at));
                if state.other_places.iter().any(same) {
                    return Err(Error::conflict("taken"));
                }
                state.place = text(at);
            }
            state.open = false;
            state.problem = problem.map(str::to_owned);
            Ok(true)
        })
    }
    async fn name_taken(&self, _: &str, at: &FilePath, place: Option<i64>) -> Result<bool> {
        self.0.call(None, || {
            let state = self.0.state.borrow();
            let same = |other: &str| collision_key(other) == collision_key(&text(at));
            let own = !state.place.starts_with(".muselens-trash") && same(&state.place);
            let own = own
                || state.open && [self.0.scenario.from, self.0.scenario.to].map(same) != [false; 2];
            Ok(own && place != Some(PLACE)
                || state.other_places.iter().any(|other| same(&text(other))))
        })
    }
    async fn other_copies(&self, _: &i64) -> Result<Vec<FilePath>> {
        self.0.call(None, || Ok(vec![path("b/copy.jpg")]))
    }
    async fn source(&self, id: Uuid) -> Result<Source> {
        self.0.call(None, || {
            assert_eq!(id, OPERATION);
            let state = self.0.state.borrow();
            if state.open {
                return Ok(Source::Busy);
            }
            Ok(Source::Closed(Box::new(Closed {
                root: "nas".into(),
                place: PLACE,
                from: path(self.0.scenario.from),
                now: Some(path(&state.place)),
                expected: expected(),
            })))
        })
    }
}
static BYTES: LazyLock<Expected> = LazyLock::new(|| {
    let bytes = hash_bytes(PHOTO.as_bytes()).unwrap();
    Expected {
        byte_size: bytes.byte_size,
        sha256: bytes.sha256,
        sha512: Some(bytes.sha512),
        blake3: bytes.blake3,
    }
});
pub fn expected() -> Expected {
    BYTES.clone()
}
