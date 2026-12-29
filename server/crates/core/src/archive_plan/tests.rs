mod absences;
mod arrivals;
mod listing;
mod random;
mod registered;
mod steps;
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
        asked_since: None,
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
