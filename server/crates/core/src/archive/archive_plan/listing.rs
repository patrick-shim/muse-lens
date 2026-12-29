//! What the NAS and the database say before they are compared.
use super::*;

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
    /// When there was first a reason to ask the owner about it. It waits for a Yes from then
    /// on, also when the reason is gone, and until its photo is found again.
    pub asked_since: Option<DateTime<Utc>>,
    /// When the file was first registered. A move keeps it, and an edited file takes it
    /// over from the place that it ended.
    pub registered_at: DateTime<Utc>,
    pub row_version: i64,
}
impl KnownPlace {
    /// Registered as a file outside the trash.
    pub(super) fn on_nas(&self) -> bool {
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
    pub(super) fn is_edited_copy_of(&self, original: &Self) -> bool {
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
/// System and working entries are not photos. A single part of the path is enough.
pub fn is_skipped(path: &str) -> bool {
    path.split('/').any(|part| {
        part.starts_with('.')
            || SYSTEM_FOLDERS
                .iter()
                .any(|name| part.eq_ignore_ascii_case(name))
    })
}
/// A quick run reads what changed. A full check reads everything.
pub fn must_read(place: Option<&KnownPlace>, stamp: Stamp, full_check: bool) -> bool {
    full_check
        || !place.is_some_and(|place| {
            place.on_nas() && place.stamp.is_some_and(|known| known.same_as(stamp))
        })
}
