//! Wire types of the cleanup under `/web/v1/duplicates` and `/web/v1/trash`, open at home
//! only. A file goes for good only out of the trash. The rules of `web` for these types hold
//! here too.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::Timestamp;

/// One file of a photo that is in the archive more than once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoCopy {
    pub place: i64,
    pub folder: String,
    pub name: String,
    /// It has the name that this program gives.
    pub standard_name: bool,
    /// The profiles that are saved into its folder.
    pub usernames: Vec<String>,
    /// On its way to the trash.
    pub moving: bool,
    /// Why it could not go to the trash the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// One photo with every file of the same bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SamePhoto {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The one to keep comes first: a standard name, the folder of a profile, the oldest.
    pub copies: Vec<PhotoCopy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SamePage {
    pub photos: Vec<SamePhoto>,
    /// Of the whole list.
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SimilarPhoto {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    pub bytes: u64,
    pub folder: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// Photos that look alike and have other bytes. The one with the most pixels comes first,
/// which suggests nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SimilarGroup {
    pub photos: Vec<SimilarPhoto>,
    /// So many more look like these.
    pub more: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SimilarPage {
    pub groups: Vec<SimilarGroup>,
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// Why the plan leaves a photo to the owner.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LeftToOwner {
    /// Its files are in different folders, and each may be wanted there.
    SeveralFolders,
    /// A file of it is on its way already.
    Moving,
    /// A file of it could not go to the trash the last time.
    Refused,
    /// Two records name one file.
    OneFile,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeftOut {
    pub reason: LeftToOwner,
    pub photos: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedPhoto {
    pub id: i64,
    /// Of one file.
    pub bytes: u64,
    pub keep: PhotoCopy,
    pub trash: Vec<PhotoCopy>,
}
/// What would go to the trash if one file of every photo stayed. It is only shown: nothing
/// carries it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SamePlan {
    pub photos: Vec<PlannedPhoto>,
    /// Photos, files and bytes of the whole plan.
    pub total: u64,
    pub files: u64,
    pub bytes: u64,
    pub left_out: Vec<LeftOut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// Keep one file and send the others to the trash. A file that the page did not show stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepOne {
    pub request_id: Uuid,
    pub photo: i64,
    pub keep: i64,
    pub trash: Vec<i64>,
}

/// Keep all of these files, and do not ask again until there is another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepAll {
    pub request_id: Uuid,
    pub photo: i64,
    pub places: Vec<i64>,
}

/// These photos are not the same one, whatever they look like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotSimilar {
    pub request_id: Uuid,
    pub photos: Vec<i64>,
}

/// A file in the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrashedPhoto {
    pub place: i64,
    pub photo: i64,
    /// Where it was, and where it goes back to.
    pub folder: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<Timestamp>,
    /// The archive holds no other file of this photo.
    pub only_here: bool,
    /// The photo belongs to a saved post, so the next collection of it can bring it again.
    pub comes_back: bool,
    /// On its way back.
    pub moving: bool,
    /// It is being deleted for good.
    pub deleting: bool,
    /// Why it could not go back, or could not be deleted, the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrashPage {
    pub photos: Vec<TrashedPhoto>,
    pub total: u64,
    /// The bytes of all of them.
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// Send one file of a photo to the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToTrash {
    pub request_id: Uuid,
    pub photo: i64,
    pub place: i64,
    /// The owner was told that the archive holds no other file of it.
    pub last: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FromTrash {
    pub request_id: Uuid,
    pub place: i64,
}

/// Delete these files out of the trash for good. Nothing brings them back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteForGood {
    pub request_id: Uuid,
    /// 500 at most, each once.
    pub places: Vec<i64>,
    /// How many files and bytes the owner was told before saying yes.
    pub files: u64,
    pub bytes: u64,
}

/// The archive does it a little later. The lists say when, and why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CleanupAnswer {
    /// Files that are on their way now.
    pub moving: u64,
}
