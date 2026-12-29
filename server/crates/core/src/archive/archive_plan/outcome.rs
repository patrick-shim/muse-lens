//! What a comparison ends with: changes, notices, a question and the count.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    SentinelMissing,
    ManyPhotos { missing: usize, of: usize },
    ProfileFolder(String),
}
/// Nothing in this list is applied before the owner says Yes to exactly this list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Empty when only places are left that were part of an earlier question.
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
    /// Places that wait for the owner from now on, also before the question is asked. Record
    /// it, so that they still wait when the reason is gone.
    pub asked: Vec<i64>,
    pub notices: Vec<Notice>,
    /// Profile folders that were renamed, old and new. Offer the new one.
    pub renamed_folders: Vec<(String, String)>,
    /// Files that this run could not decide yet.
    pub later: usize,
    /// What the equation needs besides the rows. See [`Balance`].
    pub count: Count,
}
impl Plan {
    /// Registered files that are no longer the photo that they were.
    pub fn damaged(&self) -> Vec<String> {
        let broken = self.notices.iter().filter(|notice| {
            notice.place.is_some()
                && matches!(notice.problem, Problem::Unusable | Problem::PossiblyDamaged)
        });
        broken.map(|notice| notice.path.clone()).collect()
    }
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
