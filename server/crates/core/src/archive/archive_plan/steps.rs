//! The changes, and what must still be true when each is applied.
use super::*;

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
pub(super) fn is_edited_copy(
    facts: impl Fn(i64) -> Option<PhotoFacts>,
    photo: i64,
    original: i64,
) -> bool {
    facts(photo)
        .zip(facts(original))
        .is_some_and(|(photo, original)| photo.is_edited_copy_of(&original))
}
