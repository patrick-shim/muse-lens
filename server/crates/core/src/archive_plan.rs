//! The difference between the NAS and the database, and what the scanner does about it.
//! It reads no file and changes nothing. The NAS is right.
//!
//! The scanner lists the files, reads those that [`must_read`] names, asks [`plan`], and
//! applies each group in one transaction after checking every [`Step`] once more.
use crate::{
    limits::{DISAPPEARED_PERCENT, DISAPPEARED_PHOTOS, SCANNER_GROUP, SETTLED_FOR},
    media::ByteIdentity,
    names::{collision_key, trash_path},
};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Made by Synology beside the photos. Names with a leading dot are skipped anyway.
const SYSTEM_FOLDERS: [&str; 3] = ["@eaDir", "#recycle", "#snapshot"];

/// Size and modification time of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified_ns: i64,
}
impl Stamp {
    /// Mounts differ in the precision of times, so whole seconds are compared.
    pub fn same_as(self, other: Self) -> bool {
        let second = |stamp: Self| stamp.modified_ns.div_euclid(1_000_000_000);
        self.size == other.size && second(self) == second(other)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// Not read, because size and time equal the ones of the place at this path.
    Unread,
    /// The bytes of this known photo, proven by size and all three hashes.
    Photo(i64),
    /// Bytes that belong to no known photo, and a complete decode.
    New(ByteIdentity),
    /// Not settled, or it changed while it was read. Look again in the next run.
    NotReady,
    /// Settled, but it cannot be read, decoded or is a link.
    Unusable,
}
#[derive(Clone, Debug)]
pub struct FoundFile {
    pub path: String,
    pub stamp: Stamp,
    pub content: Content,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceState {
    Present,
    /// On the NAS, but its name collides with another one there.
    Conflicting,
    Trashed,
    Gone,
}
/// A row of the database.
#[derive(Clone, Debug)]
pub struct KnownPlace {
    pub id: i64,
    pub photo: i64,
    pub photo_size: u64,
    pub path: String,
    pub state: PlaceState,
    pub stamp: Option<Stamp>,
    /// Set by [`Action::FirstAbsence`], empty while the file is there.
    pub absent_since: Option<DateTime<Utc>>,
    /// When the file was first registered. A move keeps it, and an edited file takes it
    /// over from the place that it ended.
    pub registered_at: DateTime<Utc>,
    pub row_version: i64,
}
impl KnownPlace {
    /// Registered as a file outside the trash.
    fn on_nas(&self) -> bool {
        matches!(self.state, PlaceState::Present | PlaceState::Conflicting)
    }
}
/// What tells an edited copy from any other photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhotoFacts {
    /// Added by the owner and not collected.
    pub by_owner: bool,
    pub has_post: bool,
    /// Already linked as edited from some photo.
    pub is_edit: bool,
    /// Empty for photos from before this was recorded.
    pub added_at: Option<DateTime<Utc>>,
}
impl PhotoFacts {
    /// For a known photo that took the path of another one. An empty arrival time is
    /// earlier than any recorded one, and equal or two empty times are not later.
    fn is_edited_copy_of(&self, original: &Self) -> bool {
        self.by_owner && !self.has_post && !self.is_edit && self.added_at > original.added_at
    }
}
#[derive(Clone, Debug, Default)]
pub struct Scan {
    /// The sentinel and the mount were proven for this listing.
    pub sentinel_found: bool,
    /// The start of the last complete listing before this one. For the very first one, the
    /// start of this one.
    pub previous_listing: DateTime<Utc>,
    /// Supported photo files outside the skipped folders. See [`is_skipped`].
    pub files: Vec<FoundFile>,
    /// Folders that could not be listed. What is in them is unknown.
    pub unread_folders: Vec<String>,
    /// IDs of the places whose file is in the trash. None when it could not be listed.
    pub trash: Option<HashSet<i64>>,
    pub places: Vec<KnownPlace>,
    /// Source and target paths of open intents of the archive writer.
    pub open_intents: Vec<String>,
    pub profile_folders: Vec<String>,
    /// Needed for every known photo that is at a path registered for another photo, and
    /// for that other photo. Without both, it is not taken for an edited copy.
    pub photos: HashMap<i64, PhotoFacts>,
    /// Places for which the owner answered Yes to the last question.
    pub approved: HashSet<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bytes {
    Known(i64),
    New(ByteIdentity),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A new place, and a new photo unless another step of the group already added it.
    /// `conflicting` records it without registering its name.
    Add {
        path: String,
        stamp: Stamp,
        bytes: Bytes,
        conflicting: bool,
    },
    /// The same photo at another path, back at its old one, or taken out of the trash.
    Move {
        place: i64,
        path: String,
        stamp: Stamp,
        conflicting: bool,
    },
    /// End the old place and add a new place with a new photo at the same path, linked as
    /// edited from the old one. A place never changes its photo, because posts refer to
    /// both together. If another step linked the same new photo before, that link stays.
    Edit {
        place: i64,
        path: String,
        stamp: Stamp,
        old_photo: i64,
        new: ByteIdentity,
        conflicting: bool,
    },
    /// A known photo took the path of this place, and another step of the group adds it or
    /// moves it there. End the old place and link that photo as edited from the old one.
    EditedCopy {
        place: i64,
        old_photo: i64,
        photo: i64,
    },
    /// Same photo and path. Record the stamp and clear an earlier absence.
    Confirm {
        place: i64,
        stamp: Stamp,
        /// The other file of a name collision is gone.
        collision_ended: bool,
    },
    /// Something is at its path or in the trash again, so clear the earlier absence.
    /// Nothing else is known in this run.
    SeenAgain { place: i64 },
    FirstAbsence {
        place: i64,
        /// The start of the last complete listing that still found it.
        since: DateTime<Utc>,
    },
    /// Absent in two complete listings. Without another place the photo is removed.
    Gone { place: i64 },
}
/// One change and what must still be true when it is applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub action: Action,
    /// Place ID and row version that the plan was made from.
    pub row: Option<(i64, i64)>,
    pub looks: Vec<Look>,
}
/// What a path must show when the step is applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub path: String,
    /// A file with this stamp, or nothing.
    pub stamp: Option<Stamp>,
    /// The place outside the trash that is registered at exactly this path. While two are,
    /// the one whose name is registered, and then the older one.
    pub place: Option<i64>,
}
/// The NAS and the database at the moment of applying.
pub trait Now {
    fn row_version(&self, place: i64) -> Option<i64>;
    fn stamp(&self, path: &str) -> Option<Stamp>;
    fn has_open_intent(&self, path: &str) -> bool;
    /// See [`Look::place`].
    fn place_at(&self, path: &str) -> Option<i64>;
    fn knows(&self, bytes: &ByteIdentity) -> bool;
    fn facts(&self, photo: i64) -> Option<PhotoFacts>;
}
impl Step {
    /// Ask for every step of a group before applying the first one. If one is false, leave
    /// the group for the next run, as when a unique index refuses it.
    pub fn still_true(&self, now: &impl Now) -> bool {
        let new = match &self.action {
            Action::Add {
                bytes: Bytes::New(new),
                ..
            }
            | Action::Edit { new, .. } => Some(new),
            _ => None,
        };
        self.row
            .is_none_or(|(place, version)| now.row_version(place) == Some(version))
            && self.looks.iter().all(|look| {
                !now.has_open_intent(&look.path)
                    && now.stamp(&look.path) == look.stamp
                    && now.place_at(&look.path) == look.place
            })
            && match self.action {
                Action::EditedCopy {
                    old_photo, photo, ..
                } => is_edited_copy(|photo| now.facts(photo), photo, old_photo),
                _ => true,
            }
            // A download can have added the same photo since the plan was made.
            && !new.is_some_and(|new| now.knows(new))
    }
}

fn is_edited_copy(facts: impl Fn(i64) -> Option<PhotoFacts>, photo: i64, original: i64) -> bool {
    facts(photo)
        .zip(facts(original))
        .is_some_and(|(photo, original)| photo.is_edited_copy_of(&original))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    SentinelMissing,
    ManyPhotos { missing: usize, of: usize },
    ProfileFolder(String),
}
/// Nothing in this list is applied before the owner says Yes to exactly this list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub reasons: Vec<Reason>,
    pub places: Vec<i64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Same size and time but unknown bytes. The place keeps its photo.
    PossiblyDamaged,
    /// macOS and Windows cannot hold both names.
    NameCollision,
    /// The file cannot be registered while a missing photo still has its name. That can
    /// last while a folder cannot be read or a question has no answer.
    NameInUse,
    Unusable,
    FolderNotReadable,
}
/// An entry of the list for the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub path: String,
    pub problem: Problem,
    /// The place that is already registered at this path.
    pub place: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Apply each group in one transaction.
    pub groups: Vec<Vec<Step>>,
    pub question: Option<Question>,
    pub notices: Vec<Notice>,
    /// Profile folders that were renamed, old and new. Offer the new one.
    pub renamed_folders: Vec<(String, String)>,
    /// Files that this run could not decide yet.
    pub later: usize,
    /// What the equation needs besides the rows. See [`Balance`].
    pub count: Count,
}

/// System and working entries are not photos. A single part of the path is enough.
pub fn is_skipped(path: &str) -> bool {
    path.split('/').any(|part| {
        part.starts_with('.')
            || SYSTEM_FOLDERS
                .iter()
                .any(|name| part.eq_ignore_ascii_case(name))
    })
}
/// Two looks at the same file at least a minute apart. A complete decode is needed too.
pub fn is_settled(first: (Stamp, DateTime<Utc>), again: (Stamp, DateTime<Utc>)) -> bool {
    first.0 == again.0
        && (again.1 - first.1)
            .to_std()
            .is_ok_and(|between| between >= SETTLED_FOR)
}
/// A quick run reads what changed. A full check reads everything.
pub fn must_read(place: Option<&KnownPlace>, stamp: Stamp, full_check: bool) -> bool {
    full_check
        || !place.is_some_and(|place| {
            place.on_nas() && place.stamp.is_some_and(|known| known.same_as(stamp))
        })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// Some folder could not be read, so the files were not all counted.
    pub incomplete: bool,
    /// Places whose file was not found and that this plan does not end.
    pub missing: usize,
    /// Files without a place that are on the list for the owner.
    pub listed: usize,
    /// Files without a place that the next run looks at again. Show the number beside the
    /// equation. It is what is left over, so it has to be zero once nothing changes.
    pub waiting: usize,
}
/// The equation on the scanner page, after the plan was applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Balance {
    pub files: usize,
    pub present_places: usize,
    /// Places recorded as conflicting. They are on the list for the owner too.
    pub conflicting_places: usize,
    pub count: Count,
}
impl Balance {
    pub fn new(files: usize, places: &[KnownPlace], count: Count) -> Self {
        let with = |state| places.iter().filter(|place| place.state == state).count();
        Self {
            files,
            present_places: with(PlaceState::Present),
            conflicting_places: with(PlaceState::Conflicting),
            count,
        }
    }
    /// None while the count is not complete.
    pub fn agrees(self) -> Option<bool> {
        let found = self.present_places + self.conflicting_places;
        let without_place = self.count.listed + self.count.waiting;
        (!self.count.incomplete).then_some(self.files + self.count.missing == found + without_place)
    }
}

/// Compare one listing with the database.
pub fn plan(scan: &Scan) -> Plan {
    if !scan.sentinel_found {
        return Plan {
            question: Some(Question {
                reasons: vec![Reason::SentinelMissing],
                places: Vec::new(),
            }),
            ..Plan::default()
        };
    }
    let mut planner = Planner::new(scan);
    planner.compare_registered_paths();
    planner.match_moves();
    planner.register_arrivals();
    planner.link_edited_copies();
    planner.judge_absences();
    planner.wait_for_taken_names();
    planner.finish()
}

/// Why a place on the NAS is not simply where it was.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Its file is there, or nothing can be said about it in this run.
    Stays,
    /// Another file is being written at its path.
    Unsettled,
    /// Its photo is not at its path any more.
    Lost,
    /// A step of this plan moves, edits or removes it.
    Leaves,
    /// Its photo was found, but the name there is still in use.
    Waits,
}
struct Planner<'a> {
    scan: &'a Scan,
    files: Vec<&'a FoundFile>,
    by_path: HashMap<&'a str, &'a FoundFile>,
    /// Files whose name, or the name of a folder above, collides with an earlier one.
    colliding: HashSet<&'a str>,
    /// Places without an open intent.
    places: Vec<&'a KnownPlace>,
    fates: HashMap<i64, Fate>,
    /// Files with known or new bytes that no place explains yet.
    arrivals: Vec<&'a FoundFile>,
    /// Which place is registered at a path outside the trash.
    registered: HashMap<&'a str, i64>,
    /// Sizes of files whose bytes this run cannot judge. Each may be a missing photo. An
    /// unusable file at its own path and with its own size is most likely still the photo
    /// registered there, which is given here, so it holds back no copy of that one.
    unsettled_sizes: HashMap<u64, HashSet<Option<i64>>>,
    steps: Vec<Draft<'a>>,
    out: Plan,
}
struct Draft<'a> {
    step: Step,
    /// Where the plan sorts it.
    path: &'a str,
    place: Option<&'a KnownPlace>,
}

impl<'a> Planner<'a> {
    fn new(scan: &'a Scan) -> Self {
        let intents: HashSet<_> = scan
            .open_intents
            .iter()
            .map(|path| collision_key(path))
            .collect();
        let quiet = |path: &str| intents.is_empty() || !intents.contains(&collision_key(path));
        let files: Vec<_> = scan.files.iter().filter(|file| quiet(&file.path)).collect();
        let places: Vec<_> = scan
            .places
            .iter()
            .filter(|place| quiet(&place.path) && quiet(&trash_path(place.id)))
            .collect();
        let mut planner = Self {
            scan,
            by_path: files
                .iter()
                .map(|file| (file.path.as_str(), *file))
                .collect(),
            colliding: HashSet::new(),
            fates: HashMap::new(),
            arrivals: Vec::new(),
            registered: first_at_each_path(&scan.places),
            unsettled_sizes: HashMap::new(),
            steps: Vec::new(),
            out: Plan {
                later: scan.files.len() - files.len(),
                ..Plan::default()
            },
            files,
            places,
        };
        planner.find_unsettled_sizes(quiet);
        planner.find_collisions();
        for folder in &scan.unread_folders {
            planner.notice(folder, Problem::FolderNotReadable, None);
        }
        planner
    }

    fn find_unsettled_sizes(&mut self, quiet: impl Fn(&str) -> bool) {
        let own: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| place.on_nas())
            .map(|place| ((place.path.as_str(), place.photo_size), place.photo))
            .collect();
        for file in &self.scan.files {
            let photo = match file.content {
                Content::Unusable if quiet(&file.path) => {
                    own.get(&(file.path.as_str(), file.stamp.size)).copied()
                }
                Content::Unusable | Content::NotReady => None,
                _ if quiet(&file.path) => continue,
                _ => None,
            };
            let photos = self.unsettled_sizes.entry(file.stamp.size).or_default();
            photos.insert(photo);
        }
    }
    /// A registered file keeps its name. After that the order of the paths decides.
    fn find_collisions(&mut self) {
        let registered: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| place.state == PlaceState::Present)
            .map(|place| (place.path.as_str(), place.id))
            .collect();
        let found = self.files.iter().map(|file| (file.path.as_str(), *file));
        let mut files: Vec<_> = found
            .filter(|(path, file)| {
                file.content != Content::Unusable || registered.contains_key(path)
            })
            .map(|(path, _)| (!registered.contains_key(path), path))
            // What is in an unread folder still has its name.
            .chain(
                registered
                    .keys()
                    .filter(|path| self.is_unread(path) && !self.by_path.contains_key(*path))
                    .map(|path| (false, *path)),
            )
            .collect();
        files.sort_unstable();
        let mut spellings: HashMap<String, &str> = HashMap::new();
        for (unregistered, path) in files {
            let key = collision_key(path);
            // The key of a path has as many parts as the path itself.
            let ends = |text: &str| -> Vec<usize> {
                let parts = text.match_indices('/').map(|(at, _)| at);
                parts.chain([text.len()]).collect()
            };
            let parts: Vec<_> = ends(&key).into_iter().zip(ends(path)).collect();
            let taken = parts.iter().any(|(key_end, end)| {
                spellings
                    .get(&key[..*key_end])
                    .is_some_and(|first| *first != &path[..*end])
            });
            if taken && unregistered {
                self.colliding.insert(path);
                continue;
            }
            if taken {
                self.notice(path, Problem::NameCollision, Some(registered[path]));
            }
            for (key_end, end) in parts {
                if !spellings.contains_key(&key[..key_end]) {
                    spellings.insert(key[..key_end].to_owned(), &path[..end]);
                }
            }
        }
    }

    fn compare_registered_paths(&mut self) {
        let mut explained = HashSet::new();
        for place in self
            .places
            .clone()
            .into_iter()
            .filter(|place| place.on_nas())
        {
            let path = place.path.as_str();
            let fate = match self.by_path.get(path).copied() {
                None if self.is_unread(path) => Fate::Stays,
                None => Fate::Lost,
                Some(file) => {
                    let fate = self.compare(place, file);
                    if fate != Fate::Lost {
                        explained.insert(path);
                    }
                    fate
                }
            };
            self.fates.insert(place.id, fate);
        }
        for file in self.files.clone() {
            if explained.contains(file.path.as_str()) {
                continue;
            }
            match file.content {
                Content::Photo(_) | Content::New(_) => self.arrivals.push(file),
                Content::Unusable => self.notice(&file.path, Problem::Unusable, None),
                Content::Unread | Content::NotReady => {
                    let photos = self.unsettled_sizes.entry(file.stamp.size).or_default();
                    photos.insert(None);
                    self.out.later += 1;
                }
            }
        }
        self.arrivals.sort_by(|a, b| a.path.cmp(&b.path));
    }
    /// A place and the file that is now at its path.
    fn compare(&mut self, place: &'a KnownPlace, file: &'a FoundFile) -> Fate {
        let same_stamp = place.stamp.is_some_and(|known| known.same_as(file.stamp));
        match &file.content {
            Content::NotReady => {
                self.out.later += 1;
                self.seen_again(place);
                return Fate::Unsettled;
            }
            Content::Unusable => {
                self.notice(&file.path, Problem::Unusable, Some(place.id));
                self.seen_again(place);
                return Fate::Stays;
            }
            Content::New(_) if same_stamp => {
                self.notice(&file.path, Problem::PossiblyDamaged, Some(place.id));
                self.seen_again(place);
                return Fate::Stays;
            }
            Content::Photo(photo) if *photo == place.photo => {}
            Content::Unread => {}
            Content::Photo(_) | Content::New(_) => return Fate::Lost,
        }
        let conflicting = place.state == PlaceState::Conflicting;
        let collides = self.colliding.contains(file.path.as_str());
        if conflicting && collides {
            self.notice(&file.path, Problem::NameCollision, Some(place.id));
        }
        let collision_ended = conflicting && !collides;
        if !same_stamp || place.absent_since.is_some() || collision_ended {
            let action = Action::Confirm {
                place: place.id,
                stamp: file.stamp,
                collision_ended,
            };
            self.step(action, &file.path, Some(place));
        }
        Fate::Stays
    }

    fn seen_again(&mut self, place: &'a KnownPlace) {
        if place.absent_since.is_some() {
            self.step(
                Action::SeenAgain { place: place.id },
                &place.path,
                Some(place),
            );
        }
    }

    /// Give a file with known bytes to a place of this photo that lost its file. A place
    /// with nothing at its path wins, because another file at the path can be an edit.
    /// Then the same path wins, then the same file name, then any.
    fn match_moves(&mut self) {
        let mut searching: HashMap<i64, Vec<(u8, &KnownPlace)>> = HashMap::new();
        let mut order: Vec<_> = self
            .places
            .iter()
            .filter_map(|place| self.search_rank(place).map(|rank| (rank, place.id, *place)))
            .collect();
        order.sort_by_key(|(rank, id, _)| (*rank, *id));
        for (rank, _, place) in order {
            searching
                .entry(place.photo)
                .or_default()
                .push((rank, place));
        }
        let closeness: [fn(&str, &str) -> bool; 3] = [
            |old, new| old == new,
            |old, new| file_name(old) == file_name(new),
            |_, _| true,
        ];
        for last_rank in [0, 1, 3] {
            for close in closeness {
                let arrivals = std::mem::take(&mut self.arrivals);
                for file in arrivals {
                    let place = known_photo(file)
                        .and_then(|photo| searching.get_mut(&photo))
                        .and_then(|places| {
                            let at = places.iter().position(|(rank, place)| {
                                *rank <= last_rank && close(&place.path, &file.path)
                            })?;
                            Some(places.remove(at).1)
                        });
                    match place {
                        Some(place) => self.move_to(place, file),
                        None => self.arrivals.push(file),
                    }
                }
            }
        }
    }
    /// Places that look for their file: lost ones, then taken out of the trash, then
    /// ones that were gone before.
    fn search_rank(&self, place: &KnownPlace) -> Option<u8> {
        match place.state {
            PlaceState::Present | PlaceState::Conflicting => {
                let occupied = self.by_path.contains_key(place.path.as_str());
                (self.fates[&place.id] == Fate::Lost).then_some(u8::from(occupied))
            }
            PlaceState::Trashed => self.left_the_trash(place).then_some(2),
            PlaceState::Gone => Some(3),
        }
    }
    fn left_the_trash(&self, place: &KnownPlace) -> bool {
        let trash = self.scan.trash.as_ref();
        place.state == PlaceState::Trashed && trash.is_some_and(|ids| !ids.contains(&place.id))
    }
    fn move_to(&mut self, place: &'a KnownPlace, file: &'a FoundFile) {
        self.fates.insert(place.id, Fate::Leaves);
        let action = Action::Move {
            place: place.id,
            path: file.path.clone(),
            stamp: file.stamp,
            conflicting: self.collision_notice(file),
        };
        self.step(action, &file.path, Some(place));
    }

    fn register_arrivals(&mut self) {
        let unsettled: HashSet<_> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Unsettled))
            .map(|place| place.photo)
            .collect();
        let lost: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Lost))
            .map(|place| (place.path.as_str(), *place))
            .collect();
        for file in std::mem::take(&mut self.arrivals) {
            let bytes = match &file.content {
                // The place of this photo may turn out to have lost it to this path.
                Content::Photo(photo) if unsettled.contains(photo) => {
                    self.out.later += 1;
                    continue;
                }
                Content::Photo(photo) => Bytes::Known(*photo),
                Content::New(identity) => match lost.get(file.path.as_str()) {
                    Some(place) if self.may_be_unsettled(place) => {
                        self.out.later += 1;
                        continue;
                    }
                    Some(place) => {
                        self.edit(place, file, identity);
                        continue;
                    }
                    None => Bytes::New(identity.clone()),
                },
                Content::Unread | Content::NotReady | Content::Unusable => continue,
            };
            let action = Action::Add {
                path: file.path.clone(),
                stamp: file.stamp,
                bytes,
                conflicting: self.collision_notice(file),
            };
            self.step(action, &file.path, None);
        }
    }
    fn edit(&mut self, place: &'a KnownPlace, file: &'a FoundFile, new: &ByteIdentity) {
        self.fates.insert(place.id, Fate::Leaves);
        let action = Action::Edit {
            place: place.id,
            path: file.path.clone(),
            stamp: file.stamp,
            old_photo: place.photo,
            new: new.clone(),
            conflicting: self.collision_notice(file),
        };
        self.step(action, &file.path, Some(place));
    }

    /// The owner saved an edited copy under another name first, which was registered, and
    /// then put it at the path of the original.
    fn link_edited_copies(&mut self) {
        let lost: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Lost))
            .filter(|place| !self.may_be_unsettled(place))
            .map(|place| (place.path.as_str(), *place))
            .collect();
        let facts = |photo| self.scan.photos.get(&photo).copied();
        let copies: Vec<_> = self
            .steps
            .iter()
            .filter_map(|draft| {
                let photo = match &draft.step.action {
                    Action::Add {
                        bytes: Bytes::Known(photo),
                        ..
                    } => *photo,
                    Action::Move { .. } => draft.place?.photo,
                    _ => return None,
                };
                let old = *lost.get(draft.path)?;
                is_edited_copy(facts, photo, old.photo).then_some((old, photo))
            })
            .collect();
        // A photo is an edited copy of only one other.
        let mut linked = HashSet::new();
        for (old, photo) in copies {
            if !linked.insert(photo) {
                continue;
            }
            self.fates.insert(old.id, Fate::Leaves);
            let action = Action::EditedCopy {
                place: old.id,
                old_photo: old.photo,
                photo,
            };
            self.step(action, &old.path, Some(old));
        }
    }

    /// Places without a file after every move was matched.
    fn judge_absences(&mut self) {
        // A photo can have been moved into a folder that could not be listed.
        if !self.scan.unread_folders.is_empty() {
            return;
        }
        let trash = self.scan.trash.as_ref();
        for place in self.places.clone() {
            let in_trash = trash.is_some_and(|ids| ids.contains(&place.id));
            if place.state == PlaceState::Trashed && in_trash {
                self.seen_again(place);
            }
        }
        let missing: Vec<_> = self
            .places
            .iter()
            .copied()
            .filter(|place| match self.fates.get(&place.id) {
                Some(fate) => *fate == Fate::Lost,
                None => self.left_the_trash(place),
            })
            .collect();
        let withheld = self.ask_about(&missing);
        for place in missing {
            if self.may_be_unsettled(place) {
                continue;
            }
            if place.absent_since.is_none() {
                self.step(
                    Action::FirstAbsence {
                        place: place.id,
                        since: self.scan.previous_listing,
                    },
                    &place.path,
                    Some(place),
                );
            } else if !withheld.contains(&place.id) {
                self.fates.insert(place.id, Fate::Leaves);
                self.step(Action::Gone { place: place.id }, &place.path, Some(place));
            }
        }
    }
    /// The places that wait for the owner. The question names everything that is missing
    /// now, also for the first time, because one deletion can fall into two listings. It
    /// is asked when a second listing confirmed some of it.
    fn ask_about(&mut self, missing: &[&KnownPlace]) -> HashSet<i64> {
        let missing: HashMap<_, _> = missing
            .iter()
            .filter(|place| place.on_nas())
            .map(|place| (place.id, *place))
            .collect();
        let asked: HashSet<_> = missing
            .values()
            .filter(|place| !self.scan.approved.contains(&place.id))
            .filter(|place| !self.may_be_unsettled(place))
            .map(|place| place.id)
            .collect();
        if !asked.iter().any(|id| missing[id].absent_since.is_some()) {
            return HashSet::new();
        }
        let registered = || self.scan.places.iter().filter(|place| place.on_nas());
        let before: HashSet<_> = registered().map(|place| place.photo).collect();
        let mut kept: HashSet<_> = registered()
            .filter(|place| !missing.contains_key(&place.id))
            .map(|place| place.photo)
            .collect();
        kept.extend(self.files.iter().filter_map(|file| known_photo(file)));
        let photos = asked
            .iter()
            .map(|id| missing[id].photo)
            .filter(|photo| !kept.contains(photo))
            .collect::<HashSet<_>>()
            .len();
        let mut reasons = Vec::new();
        if photos > DISAPPEARED_PHOTOS || photos * 100 > before.len() * DISAPPEARED_PERCENT {
            reasons.push(Reason::ManyPhotos {
                missing: photos,
                of: before.len(),
            });
        }
        reasons.extend(self.disappeared_folders(&asked, &missing));
        if reasons.is_empty() {
            return HashSet::new();
        }
        let mut places: Vec<_> = asked.iter().copied().collect();
        places.sort_unstable();
        self.out.question = Some(Question { reasons, places });
        asked
    }

    /// Folders with missing photos and without any that was there before they went missing.
    /// What came later does not count, however often this runs before the owner answers: a
    /// download can put a new file into a folder that was deleted by mistake.
    fn disappeared_folders(
        &self,
        asked: &HashSet<i64>,
        missing: &HashMap<i64, &KnownPlace>,
    ) -> Vec<Reason> {
        let folders = ProfileFolders::new(&self.scan.profile_folders);
        let mut since: HashMap<usize, DateTime<Utc>> = HashMap::new();
        for place in asked.iter().map(|id| missing[id]) {
            // Another file has this name, as after an edit was undone. That is no deletion
            // of the folder, but it says nothing about the other missing photos.
            if self.by_path.contains_key(place.path.as_str()) {
                continue;
            }
            let last_seen = place.absent_since.unwrap_or(self.scan.previous_listing);
            for folder in folders.containing(&place.path) {
                let first = since.entry(folder).or_insert(last_seen);
                *first = last_seen.min(*first);
            }
        }
        if since.is_empty() {
            return Vec::new();
        }
        let moved: HashMap<_, _> = self
            .steps
            .iter()
            .filter(|draft| matches!(draft.step.action, Action::Move { .. }))
            .filter_map(|draft| Some((draft.place?.id, draft.path)))
            .collect();
        for place in self.scan.places.iter().filter(|place| place.on_nas()) {
            if missing.contains_key(&place.id) {
                continue;
            }
            let path = moved.get(&place.id).copied().unwrap_or(&place.path);
            for folder in folders.containing(path) {
                if since
                    .get(&folder)
                    .is_some_and(|since| place.registered_at <= *since)
                {
                    since.remove(&folder);
                }
            }
        }
        let mut disappeared: Vec<_> = since.into_keys().collect();
        disappeared.sort_unstable();
        let name = |at: usize| self.scan.profile_folders[at].clone();
        let reasons = disappeared.into_iter().map(name);
        reasons.map(Reason::ProfileFolder).collect()
    }

    /// A name can be registered only when the place that has it leaves in this plan.
    /// Otherwise the step waits, and so does everything that waits for that step.
    fn wait_for_taken_names(&mut self) {
        if self.steps.iter().all(|draft| draft.registers().is_none()) {
            return;
        }
        let mut holders: HashMap<String, Vec<&KnownPlace>> = HashMap::new();
        for place in self.scan.places.iter().filter(|place| place.on_nas()) {
            let key = collision_key(&place.path);
            holders.entry(key).or_default().push(place);
        }
        loop {
            let fates = &self.fates;
            let taken: HashSet<_> = self
                .steps
                .iter()
                .filter_map(|draft| draft.registers().map(|(path, _)| path.to_owned()))
                .collect();
            let blocked = |draft: &Draft| {
                if matches!(draft.step.action, Action::EditedCopy { .. }) {
                    return !taken.contains(draft.path);
                }
                let Some((path, conflicting)) = draft.registers() else {
                    return false;
                };
                let same_name = holders.get(&collision_key(path));
                same_name.into_iter().flatten().any(|holder| {
                    draft.place.is_none_or(|place| place.id != holder.id)
                        && fates.get(&holder.id) != Some(&Fate::Leaves)
                        && (holder.path == path
                            || (!conflicting && holder.state == PlaceState::Present))
                })
            };
            let (waiting, steps): (Vec<_>, Vec<_>) = std::mem::take(&mut self.steps)
                .into_iter()
                .partition(blocked);
            self.steps = steps;
            if waiting.is_empty() {
                return;
            }
            for draft in waiting {
                if matches!(draft.step.action, Action::Confirm { .. }) {
                    continue;
                }
                if draft.registers().is_some() {
                    self.out.later += 1;
                    self.notice(draft.path, Problem::NameInUse, None);
                }
                if let Some(place) = draft.place {
                    self.fates.insert(place.id, Fate::Waits);
                }
            }
        }
    }

    fn finish(mut self) -> Plan {
        self.steps.sort_by(|a, b| a.path.cmp(b.path));
        self.find_renamed_folders();
        self.out.count = self.count();
        self.out.notices.sort_by(|a, b| a.path.cmp(&b.path));
        self.out.groups = groups(self.steps);
        self.out
    }
    fn count(&self) -> Count {
        let found: HashSet<_> = self.scan.files.iter().map(|file| &*file.path).collect();
        let places = self.scan.places.iter().filter(|place| place.on_nas());
        let (mut in_place, mut missing) = (0, 0);
        for place in places {
            match self.fates.get(&place.id) {
                Some(Fate::Leaves) => {}
                Some(Fate::Lost | Fate::Waits) => missing += 1,
                _ if found.contains(&*place.path) => in_place += 1,
                _ => missing += 1,
            }
        }
        let arrived = self.steps.iter().filter(|draft| {
            use Action::{Add, Edit, Move};
            matches!(draft.step.action, Add { .. } | Move { .. } | Edit { .. })
        });
        // Two rows at one path would make this negative. The equation shows it then.
        let without_place = found.len().saturating_sub(in_place + arrived.count());
        let listed = self
            .out
            .notices
            .iter()
            .filter(|notice| match notice.problem {
                Problem::Unusable => notice.place.is_none(),
                problem => problem == Problem::NameInUse,
            })
            .count();
        Count {
            incomplete: !self.scan.unread_folders.is_empty(),
            missing,
            listed,
            waiting: without_place.saturating_sub(listed),
        }
    }
    /// Every file left the folder, and those that moved kept their path below one other.
    fn find_renamed_folders(&mut self) {
        let folders = ProfileFolders::new(&self.scan.profile_folders);
        let mut targets: BTreeMap<usize, HashSet<Option<&str>>> = BTreeMap::new();
        for draft in &self.steps {
            if let (Action::Move { .. }, Some(place)) = (&draft.step.action, draft.place)
                && place.on_nas()
            {
                for folder in folders.containing(&place.path) {
                    let rest = folders.below(folder, &place.path);
                    let target = draft.path.strip_suffix(rest);
                    targets.entry(folder).or_default().insert(target);
                }
            }
        }
        targets.retain(|_, targets| targets.len() == 1);
        if targets.is_empty() {
            return;
        }
        for file in &self.scan.files {
            for folder in folders.containing(&file.path) {
                targets.remove(&folder);
            }
        }
        for unread in &self.scan.unread_folders {
            for folder in folders.containing(&format!("{unread}/")) {
                targets.remove(&folder);
            }
        }
        for (folder, target) in targets {
            let folder = &self.scan.profile_folders[folder];
            if let Some(Some(target)) = target.into_iter().next()
                && !self.is_unread(folder)
            {
                let renamed = (folder.clone(), target.to_owned());
                self.out.renamed_folders.push(renamed);
            }
        }
    }

    fn is_unread(&self, path: &str) -> bool {
        self.scan.unread_folders.iter().any(|folder| {
            folder.is_empty()
                || path == folder
                || path
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
    /// A move keeps the size, so only a file of the same size can be the missing one.
    fn may_be_unsettled(&self, place: &KnownPlace) -> bool {
        self.unsettled_sizes
            .get(&place.photo_size)
            .is_some_and(|photos| photos.iter().any(|photo| *photo != Some(place.photo)))
    }
    fn collision_notice(&mut self, file: &FoundFile) -> bool {
        let collides = self.colliding.contains(file.path.as_str());
        if collides {
            self.notice(&file.path, Problem::NameCollision, None);
        }
        collides
    }
    fn notice(&mut self, path: &str, problem: Problem, place: Option<i64>) {
        self.out.notices.push(Notice {
            path: path.to_owned(),
            problem,
            place,
        });
    }
    fn step(&mut self, action: Action, path: &'a str, place: Option<&'a KnownPlace>) {
        let mut paths = Vec::new();
        match place {
            // The file may still be changing, and clearing an absence does no harm.
            Some(_) if matches!(action, Action::SeenAgain { .. }) => {}
            Some(place) if place.on_nas() => paths.push(place.path.clone()),
            Some(place) if place.state == PlaceState::Trashed => paths.push(trash_path(place.id)),
            _ => {}
        }
        if let Action::Add { path, .. } | Action::Move { path, .. } = &action
            && !paths.contains(path)
        {
            paths.push(path.clone());
        }
        let looks = paths
            .into_iter()
            .map(|path| Look {
                stamp: self.by_path.get(path.as_str()).map(|file| file.stamp),
                place: self.registered.get(path.as_str()).copied(),
                path,
            })
            .collect();
        self.steps.push(Draft {
            step: Step {
                action,
                row: place.map(|place| (place.id, place.row_version)),
                looks,
            },
            path,
            place,
        });
    }
}
impl Draft<'_> {
    /// The path that this step newly registers, and whether only as conflicting.
    fn registers(&self) -> Option<(&str, bool)> {
        match &self.step.action {
            Action::Add {
                path, conflicting, ..
            }
            | Action::Move {
                path, conflicting, ..
            }
            | Action::Edit {
                path, conflicting, ..
            } => Some((path, *conflicting)),
            Action::Confirm {
                collision_ended: true,
                ..
            } => Some((self.path, false)),
            _ => None,
        }
    }
    /// Steps that share one of these belong together.
    fn relations(&self) -> Vec<String> {
        let mut all = vec![format!("path {}", collision_key(self.path))];
        if let Some(place) = self.place {
            all.push(format!("path {}", collision_key(&place.path)));
            all.push(format!("photo {}", place.photo));
        }
        match &self.step.action {
            Action::Add {
                bytes: Bytes::Known(photo),
                ..
            } => all.push(format!("photo {photo}")),
            Action::Add {
                bytes: Bytes::New(new),
                ..
            }
            | Action::Edit { new, .. } => all.push(format!("bytes {}", new.sha256)),
            _ => {}
        }
        all
    }
}

/// Two places can be registered at one path while a replaced one has not ended yet. The
/// present one counts, then the older one. See [`Now::place_at`].
fn first_at_each_path(places: &[KnownPlace]) -> HashMap<&str, i64> {
    let rank = |place: &KnownPlace| (place.state != PlaceState::Present, place.id);
    let mut first: HashMap<&str, &KnownPlace> = HashMap::new();
    for place in places.iter().filter(|place| place.on_nas()) {
        let known = first.entry(&place.path).or_insert(place);
        if rank(place) < rank(known) {
            *known = place;
        }
    }
    let ids = first.into_iter().map(|(path, place)| (path, place.id));
    ids.collect()
}
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn known_photo(file: &FoundFile) -> Option<i64> {
    match file.content {
        Content::Photo(photo) => Some(photo),
        _ => None,
    }
}
/// Finds the profile folders above a path, in either Unicode form and in any case.
struct ProfileFolders {
    by_key: HashMap<String, usize>,
    depths: Vec<usize>,
}
impl ProfileFolders {
    fn new(folders: &[String]) -> Self {
        let depth = |folder: &String| folder.split('/').count();
        Self {
            by_key: folders
                .iter()
                .enumerate()
                .map(|(at, folder)| (collision_key(folder), at))
                .collect(),
            depths: folders.iter().map(depth).collect(),
        }
    }
    fn containing(&self, path: &str) -> Vec<usize> {
        if self.by_key.is_empty() {
            return Vec::new();
        }
        let key = collision_key(path);
        key.match_indices('/')
            .filter_map(|(end, _)| self.by_key.get(&key[..end]))
            .copied()
            .collect()
    }
    /// The rest of a path inside this folder, with its first slash.
    fn below<'a>(&self, folder: usize, path: &'a str) -> &'a str {
        path.match_indices('/')
            .nth(self.depths[folder] - 1)
            .map_or("", |(end, _)| &path[end..])
    }
}

/// Groups of at most [`SCANNER_GROUP`] steps. Related steps, such as exchanged names, stay
/// in one group even if that makes it larger.
fn groups(steps: Vec<Draft<'_>>) -> Vec<Vec<Step>> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let mut parents: Vec<_> = (0..steps.len()).collect();
    let mut seen = HashMap::new();
    for (at, draft) in steps.iter().enumerate() {
        for relation in draft.relations() {
            let other = *seen.entry(relation).or_insert(at);
            let (a, b) = (root(&mut parents, at), root(&mut parents, other));
            // The earliest step leads, so the order of the paths is kept.
            parents[a.max(b)] = a.min(b);
        }
    }
    let mut related: BTreeMap<usize, Vec<Step>> = BTreeMap::new();
    for (at, draft) in steps.into_iter().enumerate() {
        related
            .entry(root(&mut parents, at))
            .or_default()
            .push(draft.step);
    }
    let mut groups: Vec<Vec<Step>> = Vec::new();
    for steps in related.into_values() {
        match groups.last_mut() {
            Some(group) if group.len() + steps.len() <= SCANNER_GROUP => group.extend(steps),
            _ => groups.push(steps),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{PlaceState::*, *};
    use unicode_normalization::UnicodeNormalization;

    fn stamp(size: u64, second: i64) -> Stamp {
        Stamp {
            size,
            modified_ns: second * 1_000_000_000,
        }
    }
    fn identity(n: u64) -> ByteIdentity {
        ByteIdentity {
            byte_size: 1000 + n,
            sha256: format!("{n:064x}"),
            sha512: format!("{n:0128x}"),
            blake3: format!("{n:064x}"),
        }
    }
    /// Photo n is 1000 + n bytes long and was saved at second n.
    fn place(id: i64, path: &str) -> KnownPlace {
        KnownPlace {
            id,
            photo: id,
            photo_size: 1000 + id as u64,
            path: path.into(),
            state: Present,
            stamp: Some(stamp(1000 + id as u64, id)),
            absent_since: None,
            registered_at: DateTime::UNIX_EPOCH,
            row_version: 1,
        }
    }
    fn absent(id: i64, path: &str) -> KnownPlace {
        KnownPlace {
            absent_since: Some(DateTime::UNIX_EPOCH),
            ..place(id, path)
        }
    }
    fn file(path: &str, content: Content) -> FoundFile {
        let stamp = match &content {
            Content::Photo(id) => stamp(1000 + *id as u64, *id),
            Content::New(identity) => stamp(identity.byte_size, 5_000),
            _ => stamp(7, 7),
        };
        FoundFile {
            path: path.into(),
            stamp,
            content,
        }
    }
    fn photo(path: &str, id: i64) -> FoundFile {
        file(path, Content::Photo(id))
    }
    fn new(path: &str, n: u64) -> FoundFile {
        file(path, Content::New(identity(n)))
    }
    fn scan(places: Vec<KnownPlace>, files: Vec<FoundFile>) -> Scan {
        Scan {
            sentinel_found: true,
            files,
            places,
            trash: Some(HashSet::new()),
            ..Scan::default()
        }
    }
    /// Enough other photos that a few missing ones are below one percent.
    fn large(mut places: Vec<KnownPlace>, mut files: Vec<FoundFile>) -> Scan {
        for id in 10_000..12_000 {
            places.push(place(id, &format!("library/{id}.jpg")));
            files.push(photo(&format!("library/{id}.jpg"), id));
        }
        scan(places, files)
    }
    fn actions(plan: &Plan) -> Vec<Action> {
        plan.groups
            .iter()
            .flatten()
            .map(|step| step.action.clone())
            .collect()
    }
    fn first_absence(place: i64) -> Action {
        Action::FirstAbsence {
            place,
            since: DateTime::UNIX_EPOCH,
        }
    }
    fn moved(id: i64, path: &str) -> Action {
        Action::Move {
            place: id,
            path: path.into(),
            stamp: photo(path, id).stamp,
            conflicting: false,
        }
    }
    fn added(path: &str, id: i64, conflicting: bool) -> Action {
        Action::Add {
            path: path.into(),
            stamp: photo(path, id).stamp,
            bytes: Bytes::Known(id),
            conflicting,
        }
    }
    fn notice(path: &str, problem: Problem, place: Option<i64>) -> Notice {
        Notice {
            path: path.into(),
            problem,
            place,
        }
    }

    #[test]
    fn times_are_compared_by_the_second() {
        let a = Stamp {
            size: 1,
            modified_ns: 1_999_999_999,
        };
        assert!(a.same_as(stamp(1, 1)));
        assert!(!a.same_as(stamp(1, 2)) && !a.same_as(stamp(2, 1)));
    }
    #[test]
    fn a_file_is_settled_after_a_quiet_minute() {
        let at = |second| DateTime::from_timestamp(second, 0).unwrap();
        let first = (stamp(1, 1), at(0));
        for (again, expected) in [
            ((stamp(1, 1), at(60)), true),
            ((stamp(1, 1), at(59)), false),
            ((stamp(2, 1), at(600)), false),
            ((stamp(1, 2), at(600)), false),
            ((stamp(1, 1), at(-600)), false),
        ] {
            assert_eq!(is_settled(first, again), expected);
        }
    }
    #[test]
    fn system_and_working_entries_are_skipped_at_any_depth() {
        for path in [
            "@eaDir/a.jpg",
            "사람/@eaDir/a.jpg/THUMB.jpg",
            "#recycle/사람/a.jpg",
            "#snapshot/a.jpg",
            "사람/._a.jpg",
            ".hidden/a.jpg",
            "사람/.a.jpg",
            ".instagram-tmp/a.jpg",
            ".instagram-archive-id",
            ".muselens-trash/12",
            ".muselens-work/a.jpg",
            "@EADIR/a.jpg",
        ] {
            assert!(is_skipped(path), "{path}");
        }
        for path in ["사람/a.jpg", "eaDir/a.jpg", "a.b/#1.jpg", "@home/a.jpg"] {
            assert!(!is_skipped(path), "{path}");
        }
    }
    #[test]
    fn a_quick_run_reads_what_changed_and_a_full_check_reads_all() {
        let known = place(1, "a.jpg");
        let same = stamp(1001, 1);
        let without = KnownPlace {
            stamp: None,
            ..known.clone()
        };
        let gone = KnownPlace {
            state: Gone,
            ..known.clone()
        };
        for (place, stamp, expected) in [
            (Some(&known), same, false),
            (Some(&known), stamp(1001, 2), true),
            (Some(&known), stamp(1002, 1), true),
            (Some(&without), same, true),
            (Some(&gone), same, true),
            (None, same, true),
        ] {
            assert_eq!(must_read(place, stamp, false), expected);
            assert!(must_read(place, stamp, true));
        }
    }

    #[test]
    fn an_equal_library_needs_nothing() {
        let same = scan(
            vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
            vec![
                photo("a/1.jpg", 1),
                FoundFile {
                    content: Content::Unread,
                    ..photo("a/2.jpg", 2)
                },
            ],
        );
        assert_eq!(plan(&same), Plan::default());
    }
    #[test]
    fn a_new_file_is_registered_as_a_photo_or_as_another_place() {
        let result = plan(&scan(
            vec![place(1, "a/1.jpg")],
            vec![
                photo("a/1.jpg", 1),
                photo("b/copy.jpg", 1),
                new("b/n.jpg", 9),
            ],
        ));
        assert_eq!(
            actions(&result),
            [
                added("b/copy.jpg", 1, false),
                Action::Add {
                    path: "b/n.jpg".into(),
                    stamp: stamp(1009, 5_000),
                    bytes: Bytes::New(identity(9)),
                    conflicting: false,
                }
            ]
        );
    }
    #[test]
    fn a_moved_file_keeps_its_place() {
        for path in ["b/1.jpg", "a/other.jpg", "a/1.JPG"] {
            let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![photo(path, 1)]));
            assert_eq!(actions(&result), [moved(1, path)]);
        }
    }
    #[test]
    fn the_same_file_name_decides_which_copy_moved() {
        let copy = |id, path| KnownPlace {
            photo: 1,
            ..place(id, path)
        };
        let result = plan(&scan(
            vec![copy(1, "a/x.jpg"), copy(2, "a/y.jpg")],
            vec![photo("b/y.jpg", 1), photo("c/x.jpg", 1)],
        ));
        let targets: Vec<_> = actions(&result)
            .into_iter()
            .map(|action| match action {
                Action::Move { place, path, .. } => (place, path),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(targets, [(2, "b/y.jpg".into()), (1, "c/x.jpg".into())]);
    }
    #[test]
    fn deleted_needs_two_complete_listings() {
        let first = plan(&large(
            vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
            vec![photo("a/2.jpg", 2)],
        ));
        assert_eq!(actions(&first), [first_absence(1)]);
        let second = plan(&large(
            vec![absent(1, "a/1.jpg"), place(2, "a/2.jpg")],
            vec![photo("a/2.jpg", 2)],
        ));
        assert_eq!(actions(&second), [Action::Gone { place: 1 }]);
        assert_eq!(second.question, None);
    }
    #[test]
    fn a_file_that_is_seen_again_clears_the_absence() {
        let result = plan(&scan(vec![absent(1, "a/1.jpg")], vec![photo("a/1.jpg", 1)]));
        let confirm = Action::Confirm {
            place: 1,
            stamp: stamp(1001, 1),
            collision_ended: false,
        };
        assert_eq!(actions(&result), [confirm]);
    }
    #[test]
    fn a_touched_file_only_gets_a_new_stamp() {
        let touched = FoundFile {
            stamp: stamp(1001, 99),
            ..photo("a/1.jpg", 1)
        };
        let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![touched]));
        let confirm = Action::Confirm {
            place: 1,
            stamp: stamp(1001, 99),
            collision_ended: false,
        };
        assert_eq!(actions(&result), [confirm]);
    }
    #[test]
    fn an_unreadable_folder_is_unknown_and_not_empty() {
        let mut one = large(
            vec![
                absent(1, "a/1.jpg"),
                absent(2, "a/b/2.jpg"),
                place(3, "c/3.jpg"),
            ],
            vec![photo("d/3.jpg", 3), new("d/n.jpg", 9)],
        );
        one.unread_folders = vec!["a".into()];
        let result = plan(&one);
        // Other changes continue.
        assert_eq!(actions(&result).len(), 2);
        assert_eq!(actions(&result)[0], moved(3, "d/3.jpg"));
        assert_eq!(
            result.notices,
            [notice("a", Problem::FolderNotReadable, None)]
        );
        // A photo missing elsewhere may have been moved into that folder.
        one.places.push(absent(4, "c/4.jpg"));
        assert_eq!(actions(&plan(&one)).len(), 2);
        // A folder with a longer name is another folder.
        one.places.push(place(5, "ab/5.jpg"));
        one.files.push(photo("d/5.jpg", 5));
        assert_eq!(actions(&plan(&one)).len(), 3);
    }
    #[test]
    fn an_edited_file_is_a_new_photo_that_replaces_the_old_one() {
        let edit = Action::Edit {
            place: 1,
            path: "a/1.jpg".into(),
            stamp: stamp(1009, 5_000),
            old_photo: 1,
            new: identity(9),
            conflicting: false,
        };
        let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![new("a/1.jpg", 9)]));
        assert_eq!(actions(&result), std::slice::from_ref(&edit));
        // A copy elsewhere makes no difference.
        let copy = KnownPlace {
            photo: 1,
            stamp: Some(stamp(1001, 1)),
            ..place(2, "b/1.jpg")
        };
        let result = plan(&scan(
            vec![place(1, "a/1.jpg"), copy],
            vec![new("a/1.jpg", 9), photo("b/1.jpg", 1)],
        ));
        assert_eq!(actions(&result), [edit]);
    }
    #[test]
    fn an_edited_file_registers_its_name_only_when_that_is_free() {
        let other = KnownPlace {
            state: Conflicting,
            ..place(2, "a/A.jpg")
        };
        for (first, conflicting) in [(true, true), (false, false)] {
            let mut one = scan(vec![other.clone()], vec![new("a/A.jpg", 9)]);
            if first {
                one.places.push(place(1, "a/a.jpg"));
                one.files.push(photo("a/a.jpg", 1));
            }
            let edit = Action::Edit {
                place: 2,
                path: "a/A.jpg".into(),
                stamp: stamp(1009, 5_000),
                old_photo: 2,
                new: identity(9),
                conflicting,
            };
            assert_eq!(actions(&plan(&one)), [edit]);
        }
    }
    #[test]
    fn an_original_put_aside_before_editing_is_a_move_and_a_new_photo() {
        let result = plan(&scan(
            vec![place(1, "a/1.jpg")],
            vec![new("a/1.jpg", 9), photo("a/original.jpg", 1)],
        ));
        let add = Action::Add {
            path: "a/1.jpg".into(),
            stamp: stamp(1009, 5_000),
            bytes: Bytes::New(identity(9)),
            conflicting: false,
        };
        assert_eq!(actions(&result), [add, moved(1, "a/original.jpg")]);
        assert_eq!(result.groups.len(), 1);
    }
    #[test]
    fn exchanged_names_are_moves_in_one_group() {
        let result = plan(&scan(
            vec![place(1, "a.jpg"), place(2, "b.jpg"), place(3, "c.jpg")],
            vec![photo("a.jpg", 2), photo("b.jpg", 3), photo("c.jpg", 1)],
        ));
        assert_eq!(
            actions(&result),
            [moved(2, "a.jpg"), moved(3, "b.jpg"), moved(1, "c.jpg")]
        );
        assert_eq!(result.groups.len(), 1);
    }
    #[test]
    fn same_size_and_time_with_unknown_bytes_is_damage_and_never_an_edit() {
        let damaged = FoundFile {
            stamp: stamp(1001, 1),
            ..new("a/1.jpg", 9)
        };
        let one = scan(vec![place(1, "a/1.jpg")], vec![damaged]);
        let result = plan(&one);
        assert_eq!(actions(&result), []);
        assert_eq!(
            result.notices,
            [notice("a/1.jpg", Problem::PossiblyDamaged, Some(1))]
        );
        assert_eq!(
            Balance::new(1, &one.places, result.count).agrees(),
            Some(true)
        );
    }
    #[test]
    fn a_file_replaced_by_a_known_photo_waits_until_the_old_one_is_surely_gone() {
        let files = vec![photo("a/1.jpg", 2), photo("a/2.jpg", 2)];
        let first = plan(&large(
            vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
            files.clone(),
        ));
        assert_eq!(actions(&first), [first_absence(1)]);
        assert_eq!(first.later, 1);
        let second = plan(&large(
            vec![absent(1, "a/1.jpg"), place(2, "a/2.jpg")],
            files,
        ));
        assert_eq!(second.later, 0);
        assert_eq!(second.groups.len(), 1);
        assert_eq!(actions(&second).len(), 2);
        assert!(actions(&second).contains(&added("a/1.jpg", 2, false)));
        assert!(actions(&second).contains(&Action::Gone { place: 1 }));
    }
    #[test]
    fn a_missing_photo_may_be_the_file_that_is_not_ready_yet() {
        let growing = |size| FoundFile {
            stamp: stamp(size, 5_000),
            ..file("b/1.jpg", Content::NotReady)
        };
        for (size, expected) in [(1001, vec![]), (500, vec![Action::Gone { place: 1 }])] {
            let result = plan(&large(vec![absent(1, "a/1.jpg")], vec![growing(size)]));
            assert_eq!(actions(&result), expected);
            assert_eq!(result.later, 1);
        }
    }
    #[test]
    fn a_file_that_is_being_written_leaves_its_place_alone() {
        let result = plan(&scan(
            vec![place(1, "a/1.jpg")],
            vec![file("a/1.jpg", Content::NotReady), photo("b/1.jpg", 1)],
        ));
        assert_eq!(actions(&result), []);
        assert_eq!(result.later, 2);
    }
    #[test]
    fn one_unusable_file_is_listed_and_stops_nothing() {
        let one = scan(
            vec![place(1, "a/1.jpg")],
            vec![
                file("a/1.jpg", Content::Unusable),
                file("a/broken.jpg", Content::Unusable),
                new("a/n.jpg", 9),
            ],
        );
        let result = plan(&one);
        assert_eq!(actions(&result).len(), 1);
        assert_eq!(
            result.notices,
            [
                notice("a/1.jpg", Problem::Unusable, Some(1)),
                notice("a/broken.jpg", Problem::Unusable, None),
            ]
        );
    }
    #[test]
    fn colliding_names_register_the_first_and_record_the_other() {
        let composed = "사람/Café.jpg";
        let decomposed: String = composed.nfd().collect();
        for (first, second) in [
            ("a/A.jpg", "a/a.JPG"),
            (decomposed.as_str(), composed),
            // Folders collide too, whatever is in them.
            ("Kim/1.jpg", "kim/2.jpg"),
        ] {
            let mut order = [first, second];
            order.sort();
            let result = plan(&scan(vec![], vec![new(first, 1), new(second, 2)]));
            let marks: Vec<_> = actions(&result)
                .into_iter()
                .map(|action| match action {
                    Action::Add {
                        path, conflicting, ..
                    } => (path, conflicting),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(marks, [(order[0].into(), false), (order[1].into(), true)]);
            assert_eq!(
                result.notices,
                [notice(order[1], Problem::NameCollision, None)]
            );
        }
        // The registered one stays the first, whatever its spelling.
        let result = plan(&scan(
            vec![place(1, "a/z.jpg")],
            vec![photo("a/z.jpg", 1), photo("A/b.jpg", 1)],
        ));
        assert_eq!(actions(&result), [added("A/b.jpg", 1, true)]);
    }
    #[test]
    fn a_collision_ends_when_one_name_is_gone() {
        let other = KnownPlace {
            state: Conflicting,
            ..place(2, "a/A.jpg")
        };
        let both = scan(
            vec![place(1, "a/a.jpg"), other.clone()],
            vec![photo("a/a.jpg", 1), photo("a/A.jpg", 2)],
        );
        let result = plan(&both);
        assert_eq!(actions(&result), []);
        assert_eq!(
            result.notices,
            [notice("a/A.jpg", Problem::NameCollision, Some(2))]
        );
        assert_eq!(
            Balance::new(2, &both.places, result.count).agrees(),
            Some(true)
        );
        let one = large(vec![absent(1, "a/a.jpg"), other], vec![photo("a/A.jpg", 2)]);
        let result = plan(&one);
        assert_eq!(result.groups.len(), 1);
        assert!(actions(&result).contains(&Action::Confirm {
            place: 2,
            stamp: stamp(1002, 2),
            collision_ended: true,
        }));
    }
    #[test]
    fn a_photo_moved_onto_a_colliding_name_is_not_called_deleted() {
        let result = plan(&scan(
            vec![absent(1, "a/1.jpg"), place(2, "b/x.jpg")],
            vec![photo("b/x.jpg", 2), photo("b/X.jpg", 1)],
        ));
        assert_eq!(
            actions(&result),
            [Action::Move {
                place: 1,
                path: "b/X.jpg".into(),
                stamp: stamp(1001, 1),
                conflicting: true,
            }]
        );
    }
    #[test]
    fn paths_of_open_intents_are_left_alone() {
        let mut one = large(
            vec![absent(1, "a/1.jpg"), absent(2, "a/2.jpg")],
            vec![photo("a/standard.jpg", 1)],
        );
        one.open_intents = vec!["a/1.jpg".into(), "A/STANDARD.jpg".into()];
        let result = plan(&one);
        assert_eq!(actions(&result), [Action::Gone { place: 2 }]);
        assert_eq!(result.later, 1);
    }
    #[test]
    fn a_photo_that_comes_back_gets_its_place_again() {
        let gone = |id, path| KnownPlace {
            state: Gone,
            ..place(id, path)
        };
        for path in ["a/1.jpg", "b/other.jpg"] {
            let result = plan(&scan(vec![gone(1, "a/1.jpg")], vec![photo(path, 1)]));
            assert_eq!(actions(&result), [moved(1, path)]);
        }
        assert_eq!(
            plan(&scan(vec![gone(1, "a/1.jpg")], vec![])),
            Plan::default()
        );
    }
    #[test]
    fn the_trash_is_followed_too() {
        let trashed = |absent: bool| KnownPlace {
            state: Trashed,
            absent_since: absent.then_some(DateTime::UNIX_EPOCH),
            ..place(1, ".muselens-trash/1")
        };
        let mut one = scan(vec![trashed(false)], vec![]);
        one.trash = Some(HashSet::from([1]));
        assert_eq!(actions(&plan(&one)), []);
        // A copy from the backup is another place. The one in the trash stays.
        one.files = vec![photo("a/1.jpg", 1)];
        assert_eq!(actions(&plan(&one)), [added("a/1.jpg", 1, false)]);
        // Taken out by hand.
        one.trash = Some(HashSet::new());
        assert_eq!(actions(&plan(&one)), [moved(1, "a/1.jpg")]);
        // Emptied by hand. The photo was removed before, so there is no question.
        one.files.clear();
        assert_eq!(actions(&plan(&one)), [first_absence(1)]);
        one.places = vec![trashed(true)];
        assert_eq!(actions(&plan(&one)), [Action::Gone { place: 1 }]);
        assert_eq!(plan(&one).question, None);
        one.trash = None;
        assert_eq!(actions(&plan(&one)), []);
    }

    #[test]
    fn a_missing_sentinel_changes_nothing() {
        let mut one = large(vec![absent(1, "a/1.jpg")], vec![new("b/n.jpg", 9)]);
        one.sentinel_found = false;
        let result = plan(&one);
        assert_eq!(result.groups, Vec::<Vec<Step>>::new());
        assert_eq!(result.question.unwrap().reasons, [Reason::SentinelMissing]);
    }
    /// `missing` of `of` photos are absent for the second time.
    fn losing(missing: i64, of: i64) -> Scan {
        let path = |id| format!("many/{id}.jpg");
        scan(
            (0..of)
                .map(|id| {
                    if id < missing {
                        absent(id, &path(id))
                    } else {
                        place(id, &path(id))
                    }
                })
                .collect(),
            (missing..of).map(|id| photo(&path(id), id)).collect(),
        )
    }
    #[test]
    fn more_than_one_hundred_or_one_percent_is_a_question() {
        for (missing, of, asks) in [
            (100, 20_000, false),
            (101, 20_000, true),
            (10, 1_000, false),
            (11, 1_000, true),
            (1, 100, false),
            (1, 99, true),
        ] {
            let mut one = losing(missing, of);
            one.files.push(new("other/n.jpg", 99_999));
            let result = plan(&one);
            assert_eq!(result.question.is_some(), asks, "{missing} of {of}");
            // The new file is registered either way.
            let gone = if asks { 0 } else { missing as usize };
            assert_eq!(actions(&result).len(), gone + 1);
            if let Some(question) = result.question {
                assert_eq!(question.places, (0..missing).collect::<Vec<_>>());
                let (missing, of) = (missing as usize, of as usize);
                assert_eq!(question.reasons, [Reason::ManyPhotos { missing, of }]);
            }
        }
    }
    #[test]
    fn yes_applies_only_the_listed_photos() {
        let mut one = losing(150, 20_000);
        one.approved = (0..149).collect();
        let result = plan(&one);
        assert_eq!(result.question, None);
        assert_eq!(actions(&result).len(), 150);
        let mut one = losing(300, 20_000);
        one.approved = (0..150).collect();
        let result = plan(&one);
        assert_eq!(actions(&result).len(), 150);
        assert_eq!(
            result.question.unwrap().places,
            (150..300).collect::<Vec<_>>()
        );
        // Approved, but the file is back.
        let mut one = losing(0, 10);
        one.approved = (0..10).collect();
        assert_eq!(actions(&plan(&one)), []);
    }
    #[test]
    fn moves_and_copies_are_not_disappearances() {
        let mut one = losing(150, 200);
        for id in 0..150 {
            let path = format!("new/{id}.jpg");
            one.files.push(photo(&path, id));
        }
        let result = plan(&one);
        assert_eq!(result.question, None);
        assert_eq!(actions(&result).len(), 150);
        // 150 copies are deleted and every photo is still at another place.
        let mut one = losing(150, 200);
        for id in 0..150 {
            let path = format!("copies/{id}.jpg");
            one.places.push(KnownPlace {
                id: 1_000 + id,
                photo: id,
                stamp: Some(photo("", id).stamp),
                ..place(id, &path)
            });
            one.files.push(photo(&path, id));
        }
        assert_eq!(plan(&one).question, None);
    }
    #[test]
    fn a_whole_profile_folder_is_a_question() {
        let mut one = large(
            vec![absent(1, "소나무/1.jpg"), absent(2, "소나무/하위/2.jpg")],
            vec![],
        );
        one.profile_folders = vec!["소나무".into(), "비어 있음".into()];
        let result = plan(&one);
        assert_eq!(actions(&result), []);
        let question = result.question.unwrap();
        assert_eq!(question.reasons, [Reason::ProfileFolder("소나무".into())]);
        assert_eq!(question.places, [1, 2]);
        one.approved = HashSet::from([1, 2]);
        assert_eq!(actions(&plan(&one)).len(), 2);
        // One photo is left, so the folder did not disappear.
        one.approved.clear();
        one.places.push(place(3, "소나무/3.jpg"));
        one.files.push(photo("소나무/3.jpg", 3));
        assert_eq!(plan(&one).question, None);
    }
    #[test]
    fn a_renamed_profile_folder_is_a_move_and_an_offer() {
        let mut one = scan(
            vec![
                place(1, "old/1.jpg"),
                place(2, "old/x/2.jpg"),
                place(3, "other/3.jpg"),
            ],
            vec![
                photo("new/1.jpg", 1),
                photo("new/x/2.jpg", 2),
                photo("new/3.jpg", 3),
            ],
        );
        one.profile_folders = vec!["old".into(), "other".into()];
        let result = plan(&one);
        assert_eq!(result.question, None);
        assert_eq!(actions(&result).len(), 3);
        let offers = [("old", "new"), ("other", "new")].map(|(a, b)| (a.into(), b.into()));
        assert_eq!(result.renamed_folders, offers);
        // Not renamed while something is left in it, or when photos went to two folders.
        one.files.push(new("old/n.jpg", 9));
        one.files.retain(|file| file.path != "new/3.jpg");
        one.files.push(photo("elsewhere/renamed.jpg", 3));
        assert_eq!(plan(&one).renamed_folders, []);
    }
    #[test]
    fn groups_are_small_and_keep_related_steps_together() {
        let files = (0..1_100).map(|n| new(&format!("a/{n}.jpg"), n)).collect();
        let result = plan(&scan(vec![], files));
        let sizes: Vec<_> = result.groups.iter().map(Vec::len).collect();
        assert_eq!(sizes, [500, 500, 100]);

        // Exchanged names would fall on both sides of the limit.
        let mut files: Vec<_> = (0..499).map(|n| new(&format!("a/{n}.jpg"), n)).collect();
        files.extend([photo("b.jpg", 2_002), photo("z.jpg", 2_001)]);
        let places = vec![place(2_001, "b.jpg"), place(2_002, "z.jpg")];
        let result = plan(&scan(places, files));
        let sizes: Vec<_> = result.groups.iter().map(Vec::len).collect();
        assert_eq!(sizes, [499, 2]);
    }
    #[test]
    fn a_step_is_left_out_when_anything_changed_before_applying() {
        let result = plan(&scan(
            vec![place(1, "a.jpg"), place(2, "b.jpg")],
            vec![photo("a.jpg", 2), photo("b.jpg", 1)],
        ));
        let step = &result.groups[0][0];
        assert_eq!(step.action, moved(2, "a.jpg"));
        let now = Moment {
            versions: [(1, 1), (2, 1)].into(),
            files: [("a.jpg", stamp(1002, 2)), ("b.jpg", stamp(1001, 1))].into(),
            places: [("a.jpg", 1), ("b.jpg", 2)].into(),
            ..Moment::default()
        };
        assert!(step.still_true(&now));
        let changes: [fn(&mut Moment); 7] = [
            |now| _ = now.versions.insert(2, 2),
            |now| _ = now.versions.remove(&2),
            |now| _ = now.files.remove("a.jpg"),
            |now| _ = now.files.insert("b.jpg", stamp(1001, 2)),
            |now| _ = now.places.remove("a.jpg"),
            |now| _ = now.places.insert("a.jpg", 3),
            |now| now.intent = "b.jpg",
        ];
        for change in changes {
            let mut later = now.clone();
            change(&mut later);
            assert!(!step.still_true(&later), "{later:?}");
        }

        let result = plan(&large(vec![absent(1, "a.jpg")], vec![]));
        let gone = &result.groups[0][0];
        let mut now = Moment {
            versions: [(1, 1)].into(),
            places: [("a.jpg", 1)].into(),
            ..Moment::default()
        };
        assert!(gone.still_true(&now));
        now.files.insert("a.jpg", stamp(1001, 1));
        assert!(!gone.still_true(&now));
    }
    #[test]
    fn a_file_that_a_download_registered_meanwhile_is_not_added_twice() {
        let result = plan(&scan(vec![], vec![new("a/n.jpg", 9)]));
        let add = &result.groups[0][0];
        let now = Moment {
            files: [("a/n.jpg", stamp(1009, 5_000))].into(),
            ..Moment::default()
        };
        assert!(add.still_true(&now));
        let registered = Moment {
            places: [("a/n.jpg", 7)].into(),
            ..now.clone()
        };
        assert!(!add.still_true(&registered));
        let same_photo_elsewhere = Moment {
            known: Some(identity(9)),
            ..now
        };
        assert!(!add.still_true(&same_photo_elsewhere));
    }
    #[test]
    fn two_places_at_one_path_are_told_apart() {
        // A worker found other bytes at the path of 1, registered them as 2 and could not
        // end the old place. The first name of a path is always the present place.
        let newer = KnownPlace {
            state: Conflicting,
            ..place(2, "a.jpg")
        };
        for places in [
            vec![place(1, "a.jpg"), newer.clone()],
            vec![newer.clone(), place(1, "a.jpg")],
        ] {
            let result = plan(&large(places, vec![photo("a.jpg", 2)]));
            assert_eq!(actions(&result), [first_absence(1)]);
            assert_eq!(result.groups[0][0].looks[0].place, Some(1));
        }
        // Once the old one is surely gone, the newer one gets the name in the same group.
        let result = plan(&large(
            vec![newer, absent(1, "a.jpg")],
            vec![photo("a.jpg", 2)],
        ));
        let confirmed = Action::Confirm {
            place: 2,
            stamp: stamp(1002, 2),
            collision_ended: true,
        };
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].len(), 2);
        assert!(actions(&result).contains(&confirmed));
        assert!(actions(&result).contains(&Action::Gone { place: 1 }));
    }
    #[derive(Clone, Debug, Default)]
    struct Moment {
        versions: HashMap<i64, i64>,
        files: HashMap<&'static str, Stamp>,
        places: HashMap<&'static str, i64>,
        facts: HashMap<i64, PhotoFacts>,
        intent: &'static str,
        known: Option<ByteIdentity>,
    }
    impl Now for Moment {
        fn row_version(&self, place: i64) -> Option<i64> {
            self.versions.get(&place).copied()
        }
        fn stamp(&self, path: &str) -> Option<Stamp> {
            self.files.get(path).copied()
        }
        fn has_open_intent(&self, path: &str) -> bool {
            path == self.intent
        }
        fn place_at(&self, path: &str) -> Option<i64> {
            self.places.get(path).copied()
        }
        fn knows(&self, bytes: &ByteIdentity) -> bool {
            self.known.as_ref() == Some(bytes)
        }
        fn facts(&self, photo: i64) -> Option<PhotoFacts> {
            self.facts.get(&photo).copied()
        }
    }
    #[test]
    fn a_missing_photo_may_be_any_file_that_cannot_be_judged() {
        let unsure = |path: &str, content| FoundFile {
            stamp: stamp(1001, 5_000),
            ..file(path, content)
        };
        for content in [Content::NotReady, Content::Unusable] {
            for places in [
                vec![absent(1, "a/1.jpg")],
                vec![absent(1, "a/1.jpg"), place(2, "b.jpg")],
            ] {
                let result = plan(&large(places, vec![unsure("b.jpg", content.clone())]));
                assert_eq!(actions(&result), [], "{content:?}");
            }
        }
        // The writer works at the path that the photo was moved to.
        let mut one = large(vec![absent(1, "a/1.jpg")], vec![photo("b.jpg", 1)]);
        one.open_intents = vec!["b.jpg".into()];
        assert_eq!(actions(&plan(&one)), []);
        // A file of another size is not the missing photo.
        let other = file("b.jpg", Content::Unusable);
        let result = plan(&large(vec![absent(1, "a/1.jpg")], vec![other]));
        assert_eq!(actions(&result), [Action::Gone { place: 1 }]);
        // A place without a recorded time is still known by the size of its photo.
        let legacy = KnownPlace {
            stamp: None,
            ..absent(1, "a/1.jpg")
        };
        for (size, expected) in [(1001, vec![]), (500, vec![Action::Gone { place: 1 }])] {
            let mut broken = file("b.jpg", Content::Unusable);
            broken.stamp.size = size;
            let result = plan(&large(vec![legacy.clone()], vec![broken]));
            assert_eq!(actions(&result), expected);
        }
    }
    #[test]
    fn a_deletion_seen_in_two_listings_is_one_question() {
        // Half of a profile folder was missing in the last listing and all of it is now.
        let mut places: Vec<_> = (1..=5)
            .map(|id| absent(id, &format!("P/{id}.jpg")))
            .collect();
        places.extend((6..=10).map(|id| place(id, &format!("P/{id}.jpg"))));
        let mut one = large(places, vec![]);
        one.profile_folders = vec!["P".into()];
        let first: Vec<_> = (6..=10).map(first_absence).collect();
        let result = plan(&one);
        assert_eq!(
            result.question.clone().unwrap().places,
            (1..=10).collect::<Vec<_>>()
        );
        let mut sorted = actions(&result);
        sorted.sort_by_key(|action| match action {
            Action::FirstAbsence { place, .. } => *place,
            other => panic!("{other:?}"),
        });
        assert_eq!(sorted, first);

        // 100 were missing before and 900 are missing for the first time.
        let mut one = losing(1_000, 21_000);
        for row in &mut one.places[100..1_000] {
            row.absent_since = None;
        }
        let result = plan(&one);
        assert_eq!(
            result.question.unwrap().reasons,
            [Reason::ManyPhotos {
                missing: 1_000,
                of: 21_000
            }]
        );
        let gone = |action: &Action| matches!(action, Action::Gone { .. });
        assert!(
            !result
                .groups
                .iter()
                .flatten()
                .any(|step| gone(&step.action))
        );
        // Nothing is asked before a second listing confirms the first ones.
        for row in &mut one.places {
            row.absent_since = None;
        }
        assert_eq!(plan(&one).question, None);
    }
    #[test]
    fn a_folder_disappeared_also_when_some_of_it_moved_or_is_not_judged() {
        let not_ready = FoundFile {
            content: Content::NotReady,
            ..photo("Q/x.jpg", 3)
        };
        let mut one = large(
            vec![
                absent(1, "P/1.jpg"),
                absent(2, "P/2.jpg"),
                absent(3, "P/3.jpg"),
            ],
            vec![photo("Q/2.jpg", 2), not_ready],
        );
        one.profile_folders = vec!["P".into()];
        let result = plan(&one);
        assert_eq!(actions(&result), [moved(2, "Q/2.jpg")]);
        let question = result.question.unwrap();
        assert_eq!(question.reasons, [Reason::ProfileFolder("P".into())]);
        assert_eq!(question.places, [1]);
    }
    #[test]
    fn an_edited_copy_that_was_registered_first_is_linked_at_the_old_path() {
        let at = |second| DateTime::from_timestamp(second, 0);
        let facts = |by_owner, has_post, is_edit, added_at| PhotoFacts {
            by_owner,
            has_post,
            is_edit,
            added_at,
        };
        let original = facts(false, true, false, at(10));
        let copy = facts(true, false, false, at(20));
        let ends = Action::EditedCopy {
            place: 1,
            old_photo: 1,
            photo: 2,
        };
        // The copy was copied to the path, or moved there.
        for copied in [true, false] {
            let mut files = vec![photo("a/1.jpg", 2)];
            files.extend(copied.then(|| photo("b/new.jpg", 2)));
            let places = vec![place(1, "a/1.jpg"), place(2, "b/new.jpg")];
            let mut one = large(places, files);
            one.photos = [(1, original), (2, copy)].into();
            let result = plan(&one);
            let arrives = if copied {
                added("a/1.jpg", 2, false)
            } else {
                moved(2, "a/1.jpg")
            };
            assert_eq!(result.groups.len(), 1);
            assert_eq!(actions(&result).len(), 2);
            assert!(actions(&result).contains(&ends) && actions(&result).contains(&arrives));

            let deleted = [first_absence(1)];
            for (why, original, copy) in [
                ("collected", original, facts(false, false, false, at(20))),
                ("has a post", original, facts(true, true, false, at(20))),
                ("is an edit", original, facts(true, false, true, at(20))),
                ("same time", original, facts(true, false, false, at(10))),
                ("earlier", original, facts(true, false, false, at(9))),
                ("no time", original, facts(true, false, false, None)),
                (
                    "two empty times",
                    facts(false, true, false, None),
                    facts(true, false, false, None),
                ),
            ] {
                one.photos = [(1, original), (2, copy)].into();
                assert_eq!(actions(&plan(&one)), deleted, "{why}");
            }
            // An empty time is earlier than any other.
            one.photos = [(1, facts(false, true, false, None)), (2, copy)].into();
            assert_eq!(actions(&plan(&one)).len(), 2);
            one.photos.clear();
            assert_eq!(actions(&plan(&one)), deleted);
            // The original was put aside, so it moved.
            one.photos = [(1, original), (2, copy)].into();
            one.files.push(photo("c/1.jpg", 1));
            assert!(actions(&plan(&one)).contains(&moved(1, "c/1.jpg")));
            assert!(!actions(&plan(&one)).contains(&ends));
        }
    }
    #[test]
    fn a_photo_is_the_edited_copy_of_one_other_and_that_is_checked_again() {
        let facts = |second| PhotoFacts {
            by_owner: true,
            has_post: false,
            is_edit: false,
            added_at: DateTime::from_timestamp(second, 0),
        };
        let mut one = large(
            vec![place(1, "a/1.jpg"), place(3, "a/3.jpg"), place(2, "b.jpg")],
            ["a/1.jpg", "a/3.jpg", "b.jpg"]
                .map(|path| photo(path, 2))
                .into(),
        );
        one.photos = [(1, facts(1)), (3, facts(1)), (2, facts(5))].into();
        let result = plan(&one);
        let steps: Vec<_> = result.groups.iter().flatten().collect();
        let links: Vec<_> = steps
            .iter()
            .filter(|step| matches!(step.action, Action::EditedCopy { .. }))
            .collect();
        assert_eq!(links.len(), 1);
        let now = Moment {
            versions: [(1, 1)].into(),
            files: [("a/1.jpg", stamp(1002, 2))].into(),
            places: [("a/1.jpg", 1)].into(),
            facts: one.photos.clone(),
            ..Moment::default()
        };
        assert!(links[0].still_true(&now));
        // Meanwhile a post was linked to the copy.
        let mut later = now;
        later.facts.get_mut(&2).unwrap().has_post = true;
        assert!(!links[0].still_true(&later));
    }
    #[test]
    fn the_old_place_stays_while_its_edited_copy_waits_for_the_name() {
        let original = KnownPlace {
            state: Conflicting,
            ..place(1, "a/A.jpg")
        };
        let mut one = large(
            vec![original, place(3, "a/a.jpg"), place(2, "b.jpg")],
            vec![photo("a/A.jpg", 2), photo("b.jpg", 2)],
        );
        let facts = |second| PhotoFacts {
            by_owner: true,
            has_post: false,
            is_edit: false,
            added_at: DateTime::from_timestamp(second, 0),
        };
        one.photos = [(1, facts(1)), (2, facts(5))].into();
        assert_eq!(actions(&plan(&one)), [first_absence(3)]);
        one.places[1].absent_since = Some(DateTime::UNIX_EPOCH);
        assert_eq!(actions(&plan(&one)).len(), 3);
    }
    /// Runs `one` and applies the removals and additions, as the next run finds them.
    fn next_run(one: &mut Scan, at: i64) -> Plan {
        let result = plan(one);
        for action in actions(&result) {
            match action {
                Action::FirstAbsence { place, since } => {
                    let row = one.places.iter_mut().find(|row| row.id == place).unwrap();
                    row.absent_since = Some(since);
                }
                Action::Gone { place } => one.places.retain(|row| row.id != place),
                Action::Add { path, stamp, .. } => {
                    let id = 50_000 + one.places.len() as i64;
                    let file = one.files.iter_mut().find(|file| file.path == path);
                    file.unwrap().content = Content::Photo(id);
                    one.places.push(KnownPlace {
                        stamp: Some(stamp),
                        photo_size: stamp.size,
                        registered_at: DateTime::from_timestamp(at, 0).unwrap(),
                        ..place(id, &path)
                    });
                }
                other => panic!("{other:?}"),
            }
        }
        one.previous_listing = DateTime::from_timestamp(at, 0).unwrap();
        result
    }
    #[test]
    fn a_deleted_folder_is_asked_about_until_the_owner_answers() {
        // A new file arrives before run `arrives`, saved by the owner or by a download.
        for arrives in 1..=5 {
            for downloaded in [true, false] {
                let deleted = (1..=20).map(|id| place(id, &format!("P/{id}.jpg")));
                let mut one = large(deleted.collect(), vec![]);
                one.profile_folders = vec!["P".into()];
                one.previous_listing = DateTime::from_timestamp(1, 0).unwrap();
                for run in 1..=6 {
                    if run == arrives {
                        one.files.push(new("P/n.jpg", 900));
                        if downloaded {
                            one.files.last_mut().unwrap().content = Content::Photo(900);
                            one.places.push(KnownPlace {
                                registered_at: DateTime::from_timestamp(run * 10 - 5, 0).unwrap(),
                                stamp: Some(stamp(1900, 5_000)),
                                ..place(900, "P/n.jpg")
                            });
                        }
                    }
                    let result = next_run(&mut one, run * 10);
                    let why = format!("file before run {arrives}, now {run}, {downloaded}");
                    if run == 1 {
                        assert_eq!(result.question, None, "{why}");
                        continue;
                    }
                    let question = result.question.expect(&why);
                    assert_eq!(question.places, (1..=20).collect::<Vec<_>>(), "{why}");
                }
                one.approved = (1..=20).collect();
                assert_eq!(next_run(&mut one, 70).question, None);
                assert_eq!(one.places.len(), 2_001);
            }
        }
    }
    #[test]
    fn a_folder_with_an_older_photo_left_did_not_disappear() {
        let mut one = large(vec![absent(1, "P/1.jpg"), place(2, "P/2.jpg")], vec![]);
        one.files.push(photo("P/2.jpg", 2));
        one.profile_folders = vec!["P".into()];
        assert_eq!(plan(&one).question, None);
        assert_eq!(actions(&plan(&one)), [Action::Gone { place: 1 }]);
    }
    #[test]
    fn a_later_deletion_does_not_make_new_files_count_as_old() {
        let at = |second| DateTime::from_timestamp(second, 0).unwrap();
        let later = |id, path: &str| KnownPlace {
            registered_at: at(20),
            ..place(id, path)
        };
        // Photo 1 went missing at 10. Two downloads came at 20 and one is missing since 30.
        let mut one = large(
            vec![
                KnownPlace {
                    absent_since: Some(at(10)),
                    ..place(1, "P/1.jpg")
                },
                KnownPlace {
                    absent_since: Some(at(30)),
                    ..later(2, "P/2.jpg")
                },
                later(3, "P/3.jpg"),
            ],
            vec![photo("P/3.jpg", 3)],
        );
        one.profile_folders = vec!["P".into()];
        assert_eq!(plan(&one).question.unwrap().places, [1, 2]);
    }
    #[test]
    fn a_file_at_one_old_path_excuses_only_that_photo() {
        let missing = (1..=5).map(|id| absent(id, &format!("P/{id}.jpg")));
        let mut one = large(missing.collect(), vec![photo("P/1.jpg", 9_000)]);
        one.profile_folders = vec!["P".into()];
        let question = plan(&one).question.unwrap();
        assert_eq!(question.reasons, [Reason::ProfileFolder("P".into())]);
        one.places.retain(|place| !(2..=5).contains(&place.id));
        let result = plan(&one);
        assert_eq!(result.question, None);
        assert_eq!(actions(&result).len(), 2);
    }
    #[test]
    fn two_rows_at_one_path_do_not_stop_the_scanner() {
        let twin = KnownPlace {
            photo: 1,
            state: Conflicting,
            ..place(2, "a.jpg")
        };
        let one = scan(vec![place(1, "a.jpg"), twin], vec![photo("a.jpg", 1)]);
        let count = plan(&one).count;
        assert_eq!(count.waiting, 0);
        assert_eq!(Balance::new(1, &one.places, count).agrees(), Some(false));
    }
    #[test]
    fn a_file_that_waits_for_a_name_is_on_the_list_and_in_the_equation() {
        for (places, files, path) in [
            (
                vec![place(1, "a/1.jpg"), place(2, "b/2.jpg")],
                vec![photo("a/1.jpg", 2), photo("b/2.jpg", 2)],
                "a/1.jpg",
            ),
            (
                vec![place(1, "a/A.jpg")],
                vec![new("a/a.jpg", 9)],
                "a/a.jpg",
            ),
        ] {
            let mut one = large(places, files);
            let balance = |one: &Scan, plan: &Plan| {
                Balance::new(one.files.len(), &one.places, plan.count).agrees()
            };
            let result = plan(&one);
            assert_eq!(actions(&result), [first_absence(1)]);
            assert_eq!(result.notices, [notice(path, Problem::NameInUse, None)]);
            assert_eq!((result.count.missing, result.count.listed), (1, 1));
            assert_eq!(balance(&one, &result), Some(true));
            one.unread_folders = vec!["x".into()];
            let result = plan(&one);
            assert_eq!(actions(&result), []);
            assert!(
                result
                    .notices
                    .contains(&notice(path, Problem::NameInUse, None))
            );
            assert_eq!(balance(&one, &result), None);
        }
    }
    #[test]
    fn a_damaged_copy_does_not_hold_back_the_other_one() {
        let copy = KnownPlace {
            photo: 1,
            photo_size: 1001,
            ..place(2, "b.jpg")
        };
        let damaged = FoundFile {
            stamp: stamp(1001, 5_000),
            ..file("b.jpg", Content::Unusable)
        };
        let result = plan(&large(vec![absent(1, "a.jpg"), copy], vec![damaged]));
        assert_eq!(actions(&result), [Action::Gone { place: 1 }]);
    }
    #[test]
    fn a_new_name_beside_an_unusable_one_is_recorded_as_colliding() {
        let one = scan(
            vec![place(1, "a/A.jpg")],
            vec![file("a/A.jpg", Content::Unusable), photo("a/a.jpg", 2)],
        );
        let result = plan(&one);
        assert_eq!(actions(&result), [added("a/a.jpg", 2, true)]);
        assert_eq!(
            result.notices,
            [
                notice("a/A.jpg", Problem::Unusable, Some(1)),
                notice("a/a.jpg", Problem::NameCollision, None),
            ]
        );
    }
    #[test]
    fn a_name_beside_an_unread_folder_is_recorded_as_colliding() {
        let mut one = scan(vec![place(1, "Kim/1.jpg")], vec![photo("kim/1.jpg", 2)]);
        one.unread_folders = vec!["Kim".into()];
        assert_eq!(actions(&plan(&one)), [added("kim/1.jpg", 2, true)]);
    }
    #[test]
    fn two_registered_names_that_collide_are_shown() {
        let one = scan(
            vec![place(1, "Kim/1.jpg"), place(2, "kim/2.jpg")],
            vec![photo("Kim/1.jpg", 1), photo("kim/2.jpg", 2)],
        );
        let result = plan(&one);
        assert_eq!(actions(&result), []);
        assert_eq!(
            result.notices,
            [notice("kim/2.jpg", Problem::NameCollision, Some(2))]
        );
        assert_eq!(
            Balance::new(2, &one.places, result.count).agrees(),
            Some(true)
        );
    }
    #[test]
    fn an_edited_copy_stays_an_edit_when_the_other_copy_moved() {
        for target in ["c/z.jpg", "c/x.jpg"] {
            let copy = KnownPlace {
                photo: 1,
                ..place(2, "b/y.jpg")
            };
            let result = plan(&scan(
                vec![place(1, "a/x.jpg"), copy],
                vec![new("a/x.jpg", 9), photo(target, 1)],
            ));
            let found = actions(&result);
            assert_eq!(found.len(), 2, "{found:?}");
            assert!(
                matches!(found[0], Action::Edit { place: 1, .. }),
                "{found:?}"
            );
            assert!(
                matches!(found[1], Action::Move { place: 2, .. }),
                "{found:?}"
            );
        }
    }
    #[test]
    fn anything_at_the_path_ends_an_absence() {
        let damaged = FoundFile {
            stamp: stamp(1001, 1),
            ..new("a/1.jpg", 9)
        };
        for found in [
            file("a/1.jpg", Content::Unusable),
            file("a/1.jpg", Content::NotReady),
            damaged,
        ] {
            let result = plan(&scan(vec![absent(1, "a/1.jpg")], vec![found]));
            assert_eq!(actions(&result), [Action::SeenAgain { place: 1 }]);
        }
        let mut one = scan(
            vec![KnownPlace {
                state: Trashed,
                ..absent(1, ".muselens-trash/1")
            }],
            vec![],
        );
        one.trash = Some(HashSet::from([1]));
        let result = plan(&one);
        assert_eq!(actions(&result), [Action::SeenAgain { place: 1 }]);
        assert_eq!(result.groups[0][0].looks, []);
    }

    struct Random(u64);
    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % limit
        }
    }
    /// An invented NAS, an invented database, and an owner who works on the NAS while
    /// the scanner lists it and before it applies its plan.
    #[derive(Default)]
    struct World {
        /// Path to bytes and time.
        nas: BTreeMap<String, (u64, i64)>,
        places: Vec<KnownPlace>,
        photos: HashMap<u64, i64>,
        facts: HashMap<i64, PhotoFacts>,
        /// Place to bytes and time.
        trash: HashMap<i64, (u64, i64)>,
        intents: Vec<String>,
        clock: i64,
        next: i64,
    }
    impl World {
        fn path(random: &mut Random) -> String {
            let folder = ["가", "나", "Kim", "kim"][random.below(4)];
            let name = ["1", "2", "3", "x", "X", "Café", "Cafe\u{301}"][random.below(7)];
            format!("{folder}/{name}.jpg")
        }
        fn stamp((bytes, time): (u64, i64)) -> Stamp {
            stamp(1000 + bytes, time)
        }
        fn owner_acts(&mut self, random: &mut Random) {
            self.clock += 1;
            let (one, other) = (Self::path(random), Self::path(random));
            match random.below(6) {
                // Few different bytes, so known photos return and copies appear.
                0 | 1 => {
                    let bytes = random.below(12) as u64;
                    self.nas.insert(one, (bytes, self.clock));
                }
                2 => {
                    self.nas.remove(&one);
                }
                3 => {
                    if let Some(file) = self.nas.remove(&one) {
                        self.nas.insert(other, file);
                    }
                }
                4 => {
                    let (a, b) = (self.nas.remove(&one), self.nas.remove(&other));
                    self.nas.extend(a.map(|file| (other, file)));
                    self.nas.extend(b.map(|file| (one, file)));
                }
                _ => {
                    if let Some(file) = self.nas.get_mut(&one) {
                        file.1 = self.clock;
                    }
                }
            }
        }
        /// The app moves a photo to the trash, or the owner takes one out by hand.
        fn trash_acts(&mut self, random: &mut Random) {
            self.clock += 1;
            let path = Self::path(random);
            let row = self
                .places
                .iter_mut()
                .find(|row| row.path == path && row.state == Present);
            if random.below(2) == 0
                && let Some(row) = row
                && self
                    .nas
                    .get(&path)
                    .is_some_and(|(bytes, _)| self.photos.get(bytes) == Some(&row.photo))
            {
                self.trash.insert(row.id, self.nas.remove(&path).unwrap());
                row.path = trash_path(row.id);
                row.state = Trashed;
                row.absent_since = None;
                row.row_version += 1;
            } else if let Some(id) = self.trash.keys().min().copied()
                && !self.nas.contains_key(&path)
            {
                self.nas
                    .extend(self.trash.remove(&id).map(|file| (path, file)));
            }
        }
        /// A download puts a file under a free name and registers it.
        fn publisher_acts(&mut self, random: &mut Random) {
            self.clock += 1;
            let path = Self::path(random);
            let key = collision_key(&path);
            if self.nas.keys().any(|other| collision_key(other) == key)
                || self
                    .places
                    .iter()
                    .any(|row| row.on_nas() && collision_key(&row.path) == key)
            {
                return;
            }
            let file = (random.below(12) as u64, self.clock);
            self.nas.insert(path.clone(), file);
            self.apply(&Action::Add {
                path,
                stamp: Self::stamp(file),
                bytes: Bytes::New(identity(file.0)),
                conflicting: false,
            });
        }
        fn run(&mut self, random: &mut Random, busy: bool) -> Plan {
            // The owner is active in half of the runs only, so that wrong decisions in
            // the others cannot be excused by what changed meanwhile.
            let active = busy && random.below(2) == 0;
            // The list is read path by path, not at one moment.
            let places = self.places.clone();
            let mut files = Vec::new();
            let mut after = String::new();
            while let Some((path, file)) = self.nas.range(after.clone()..).next() {
                let (path, file) = (path.clone(), *file);
                after = format!("{path}\0");
                let place = places
                    .iter()
                    .find(|place| place.path == path && place.on_nas());
                let content = if !must_read(place, Self::stamp(file), random.below(4) == 0) {
                    Content::Unread
                } else {
                    match random.below(if busy { 12 } else { 1 }) {
                        1 | 2 => Content::NotReady,
                        3 => Content::Unusable,
                        _ => self.photos.get(&file.0).map_or_else(
                            || Content::New(identity(file.0)),
                            |id| Content::Photo(*id),
                        ),
                    }
                };
                files.push(FoundFile {
                    path,
                    stamp: Self::stamp(file),
                    content,
                });
                if active && random.below(10) == 0 {
                    self.owner_acts(random);
                }
            }
            let mut one = scan(places, files);
            one.photos.clone_from(&self.facts);
            one.trash = Some(self.trash.keys().copied().collect());
            self.intents.clear();
            if busy && random.below(4) == 0 {
                self.intents.push(Self::path(random));
            }
            one.open_intents.clone_from(&self.intents);
            if busy && random.below(6) == 0 {
                let folder = ["가", "나", "Kim", "kim"][random.below(4)];
                one.files
                    .retain(|file| !file.path.starts_with(&format!("{folder}/")));
                one.unread_folders = vec![folder.into()];
            }
            let first = plan(&one);
            if let Some(question) = &first.question {
                one.approved.extend(&question.places);
            }
            let result = plan(&one);
            assert_eq!(result.question, None);
            if active {
                match random.below(4) {
                    0 => self.owner_acts(random),
                    1 => self.trash_acts(random),
                    _ => self.publisher_acts(random),
                }
            }
            let shown = self.photos_with_a_place();
            for group in &result.groups {
                // A group applies as a whole or waits for the next run.
                if group.iter().all(|step| step.still_true(self)) {
                    for step in group {
                        self.apply(&step.action);
                    }
                }
            }
            self.check_rows();
            if !active {
                let balance = Balance::new(one.files.len(), &self.places, result.count);
                // Every group applied, except what the writer works at.
                if one.open_intents.is_empty() {
                    let complete = one.unread_folders.is_empty();
                    assert_eq!(balance.agrees(), complete.then_some(true));
                }
                let mut still = self.photos_with_a_place();
                // An edit ends its place also while a folder is unread. It is no removal.
                if !one.unread_folders.is_empty() {
                    let steps = result.groups.iter().flatten();
                    still.extend(steps.filter_map(|step| match step.action {
                        Action::Edit { old_photo, .. } | Action::EditedCopy { old_photo, .. } => {
                            Some(old_photo)
                        }
                        _ => None,
                    }));
                }
                for (path, (bytes, _)) in &self.nas {
                    if let Some(photo) = self.photos.get(bytes) {
                        assert!(
                            still.contains(photo) || !shown.contains(photo),
                            "photo {photo} is at {path} and was called removed"
                        );
                    }
                }
            }
            result
        }
        fn photos_with_a_place(&self) -> HashSet<i64> {
            let rows = self.places.iter().filter(|row| row.on_nas());
            rows.map(|row| row.photo).collect()
        }
        fn photo(&mut self, bytes: &Bytes) -> i64 {
            match bytes {
                Bytes::Known(id) => *id,
                Bytes::New(identity) => {
                    self.next += 1;
                    let photo = *self
                        .photos
                        .entry(identity.byte_size - 1000)
                        .or_insert(self.next);
                    self.facts.entry(photo).or_insert(PhotoFacts {
                        by_owner: true,
                        has_post: photo % 4 == 0,
                        is_edit: false,
                        added_at: (photo % 5 != 0)
                            .then(|| DateTime::from_timestamp(self.clock, 0).unwrap()),
                    });
                    photo
                }
            }
        }
        fn apply(&mut self, action: &Action) {
            let state = |conflicting: bool| if conflicting { Conflicting } else { Present };
            // An edit ends the old place. The new one is another row.
            let added = match action {
                Action::Add {
                    path,
                    stamp,
                    bytes,
                    conflicting,
                } => Some((path, stamp, bytes.clone(), conflicting)),
                Action::Edit {
                    path,
                    stamp,
                    new,
                    conflicting,
                    ..
                } => Some((path, stamp, Bytes::New(new.clone()), conflicting)),
                _ => None,
            };
            if let Some((path, stamp, bytes, conflicting)) = added {
                let photo = self.photo(&bytes);
                self.next += 1;
                let registered_at = match action {
                    Action::Edit { place, .. } => {
                        let old = self.places.iter().find(|row| row.id == *place);
                        old.unwrap().registered_at
                    }
                    _ => DateTime::from_timestamp(self.clock, 0).unwrap(),
                };
                self.places.push(KnownPlace {
                    id: self.next,
                    photo,
                    photo_size: stamp.size,
                    path: path.clone(),
                    state: state(*conflicting),
                    stamp: Some(*stamp),
                    absent_since: None,
                    registered_at,
                    row_version: 1,
                });
            }
            if let Action::EditedCopy {
                old_photo, photo, ..
            } = action
            {
                let arrived = self.facts[old_photo].added_at;
                let copy = self.facts.get_mut(photo).unwrap();
                assert!(copy.by_owner && !copy.is_edit && !copy.has_post);
                copy.is_edit = true;
                copy.added_at = arrived;
            }
            let (Action::Move { place: id, .. }
            | Action::EditedCopy { place: id, .. }
            | Action::Edit { place: id, .. }
            | Action::Confirm { place: id, .. }
            | Action::SeenAgain { place: id }
            | Action::FirstAbsence { place: id, .. }
            | Action::Gone { place: id }) = action
            else {
                return;
            };
            let row = self.places.iter_mut().find(|row| row.id == *id).unwrap();
            row.row_version += 1;
            row.absent_since = None;
            match action {
                Action::Move {
                    path,
                    stamp,
                    conflicting,
                    ..
                } => {
                    row.path.clone_from(path);
                    row.stamp = Some(*stamp);
                    row.state = state(*conflicting);
                }
                Action::Confirm {
                    stamp,
                    collision_ended,
                    ..
                } => {
                    row.stamp = Some(*stamp);
                    if *collision_ended {
                        row.state = Present;
                    }
                }
                Action::FirstAbsence { since, .. } => row.absent_since = Some(*since),
                Action::Gone { .. } | Action::Edit { .. } | Action::EditedCopy { .. } => {
                    row.state = Gone;
                }
                Action::Add { .. } | Action::SeenAgain { .. } => {}
            }
        }
        /// What unique indexes would refuse, after every group.
        fn check_rows(&self) {
            let mut paths = HashSet::new();
            let mut keys = HashSet::new();
            for row in &self.places {
                if matches!(row.state, Present | Conflicting) {
                    assert!(paths.insert(&row.path), "two rows at {}", row.path);
                }
                if row.state == Present {
                    assert!(keys.insert(collision_key(&row.path)), "{}", row.path);
                }
            }
        }
    }
    impl Now for World {
        fn row_version(&self, place: i64) -> Option<i64> {
            let row = self.places.iter().find(|row| row.id == place);
            row.map(|row| row.row_version)
        }
        fn stamp(&self, path: &str) -> Option<Stamp> {
            let trashed = path.strip_prefix(".muselens-trash/");
            let file = match trashed {
                Some(id) => self.trash.get(&id.parse().unwrap()),
                None => self.nas.get(path),
            };
            file.copied().map(Self::stamp)
        }
        fn has_open_intent(&self, path: &str) -> bool {
            let same = |intent: &String| collision_key(intent) == collision_key(path);
            self.intents.iter().any(same)
        }
        fn place_at(&self, path: &str) -> Option<i64> {
            let mut rows = self.places.iter().filter(|row| row.on_nas());
            rows.find(|row| row.path == path).map(|row| row.id)
        }
        fn knows(&self, bytes: &ByteIdentity) -> bool {
            self.photos.contains_key(&(bytes.byte_size - 1000))
        }
        fn facts(&self, photo: i64) -> Option<PhotoFacts> {
            self.facts.get(&photo).copied()
        }
    }
    #[test]
    fn after_random_changes_two_quiet_runs_make_the_database_equal() {
        for seed in 1..=1_500_u64 {
            let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut world = World::default();
            for _ in 0..10 {
                for _ in 0..random.below(6) {
                    world.owner_acts(&mut random);
                }
                if random.below(3) == 0 {
                    world.trash_acts(&mut random);
                }
                world.run(&mut random, true);
            }
            world.run(&mut random, false);
            let last = world.run(&mut random, false);
            let on_nas: BTreeMap<_, _> = world
                .nas
                .iter()
                .map(|(path, (bytes, _))| (path.clone(), world.photos[bytes]))
                .collect();
            let recorded: BTreeMap<_, _> = world
                .places
                .iter()
                .filter(|place| matches!(place.state, Present | Conflicting))
                .map(|place| (place.path.clone(), place.photo))
                .collect();
            assert_eq!(recorded, on_nas, "seed {seed}");
            assert_eq!(last.count, Count::default(), "seed {seed}");
            assert_eq!(
                world.run(&mut random, false).groups,
                Vec::<Vec<Step>>::new()
            );
        }
    }

    /// Run with `cargo test --release -p muselens-core whole_library -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures time on 330,000 invented files"]
    fn whole_library_is_compared_in_seconds() {
        let path = |id: i64| format!("사람 {}/2026-01-01_account_Code{id}_01.jpg", id % 900);
        let mut one = scan(
            (0..330_000).map(|id| absent(id, &path(id))).collect(),
            (3_000..330_000).map(|id| photo(&path(id), id)).collect(),
        );
        one.files
            .extend((0..2_000).map(|id| photo(&format!("새/{id}.jpg"), id)));
        one.profile_folders = (0..900).map(|n| format!("사람 {n}")).collect();
        let start = std::time::Instant::now();
        let result = plan(&one);
        println!("{} groups in {:?}", result.groups.len(), start.elapsed());
        assert!(start.elapsed().as_secs() < 20);
    }
}
