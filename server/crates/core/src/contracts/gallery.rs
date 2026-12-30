//! Wire types of the gallery under `/web/v1/photos`, open at home only. The rules of
//! `web` for these types hold here too.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::Timestamp;

/// Which photos a list shows. The days are those of the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GalleryView {
    /// Came to the archive today.
    Today,
    /// Today and the six days before.
    Week,
    /// Today and the 29 days before.
    Month,
    #[default]
    All,
    /// Still waits for its first caption.
    WithoutCaption,
    /// Its caption was written by the owner.
    Corrected,
    /// Put into the archive by the owner and not collected.
    Added,
    /// No longer in the archive.
    Removed,
}

/// Who wrote a caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionAuthor {
    Owner,
    Model,
    /// It came with the photo from an earlier program.
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GalleryPhoto {
    pub id: i64,
    /// The size as it is looked at, turned upright. Absent when nobody has read it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    pub folder: String,
    /// The profile whose post it is from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The day of the post, as in the name of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GalleryPage {
    pub photos: Vec<GalleryPhoto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// How many photos each view holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GalleryCounts {
    /// The day that is today for the server.
    pub day: String,
    pub today: u64,
    pub week: u64,
    pub month: u64,
    pub all: u64,
    pub without_caption: u64,
    pub corrected: u64,
    pub added: u64,
    pub removed: u64,
}

/// The photos in the archive that have no caption, by why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionsMissing {
    pub photos: u64,
    /// The most photos first.
    pub reasons: Vec<CaptionsMissingReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionsMissingReason {
    /// As in [`CaptionUnwritten`], or `waiting`.
    pub reason: String,
    pub photos: u64,
}

/// A folder of the archive, which is a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GalleryFolder {
    pub folder: String,
    pub photos: u64,
    /// The profiles that are saved there.
    pub usernames: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GalleryFolders {
    pub folders: Vec<GalleryFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoPlace {
    /// The number of this file.
    pub place: i64,
    pub folder: String,
    pub name: String,
    /// On its way to the trash.
    pub moving: bool,
    /// Why it could not go to the trash the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// A post that shows the photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoPost {
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted_on: Option<String>,
    /// Counted from 1.
    pub slide: u32,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoCaption {
    pub id: i64,
    pub text: String,
    pub by: CaptionAuthor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub at: Timestamp,
}

/// A caption that the owner asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionRequest {
    /// No computer has begun, so it can be called off.
    Waiting,
    Writing,
}

/// Why no caption came so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionUnwritten {
    /// A name in `situations::Unwritten`. A newer app may give another one.
    pub reason: String,
    /// How many times it was tried. 0: it waits for the owner to ask.
    pub tries: u32,
}

/// The same photo before or after somebody edited it. Both are in the archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditedPhoto {
    pub id: i64,
    /// The photo on the page was edited from it. Otherwise it was edited from that one.
    pub original: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PhotoDetail {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    pub bytes: u64,
    /// Where it lies now. Empty for a photo that is no longer in the archive.
    pub places: Vec<PhotoPlace>,
    /// A file of it is in the trash.
    pub in_trash: bool,
    pub posts: Vec<PhotoPost>,
    /// The caption that counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<PhotoCaption>,
    /// One that was written since and that the owner has not answered yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<PhotoCaption>,
    /// Every other one, newest first.
    pub earlier: Vec<PhotoCaption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<CaptionRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unwritten: Option<CaptionUnwritten>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<EditedPhoto>,
    /// Absent for photos from before this was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at: Option<Timestamp>,
}

/// A text of the owner. `shown` is the caption that the page showed, absent for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionSave {
    pub request_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<i64>,
    pub text: String,
}

/// Take another caption of the photo. The one that is shown already means to keep it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionChoose {
    pub request_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<i64>,
    pub caption: i64,
}

/// Ask for a new caption, or call that off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionAsk {
    pub request_id: Uuid,
}

/// How long is this text for training? Nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionMeasure {
    pub request_id: Uuid,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionLength {
    /// Absent for a text with other letters than English ones, which cannot be counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u32>,
    /// With more than this a part of it may not count in training.
    pub most: u32,
}

/// Another caption counts now than the page showed, so nothing was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionChanged {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub photo: PhotoDetail,
}
