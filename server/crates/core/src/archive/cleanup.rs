//! What the owner does with photos that the archive holds more than once, and the trash.
//! Nothing here decides for the owner.
use crate::{
    Error, ErrorKind, Result,
    contracts::cleanup::{
        DeleteForGood, LeftOut, LeftToOwner, PhotoCopy, PlannedPhoto, SamePage, SamePhoto,
        SamePlan, SimilarPage, TrashPage,
    },
    names::photo_names::collision_key,
};
use async_trait::async_trait;
use std::collections::{BTreeMap, HashSet};

/// Photos of one group that are shown side by side.
pub const SIDE_BY_SIDE: usize = 24;
pub const LARGEST_PAGE: u16 = 100;

/// The file to keep comes first: with a standard name, in the folder of a profile, the
/// oldest.
pub fn best_first(copies: &mut [PhotoCopy]) {
    copies.sort_by_key(|copy| {
        (
            copy.moving,
            !copy.standard_name,
            copy.usernames.is_empty(),
            copy.place,
        )
    });
}

/// Why nobody but the owner can say which file of a photo stays.
fn for_the_owner(copies: &[PhotoCopy]) -> Option<LeftToOwner> {
    let mut paths = HashSet::new();
    let path = |copy: &PhotoCopy| collision_key(&format!("{}/{}", copy.folder, copy.name));
    if copies.iter().any(|copy| copy.moving) {
        Some(LeftToOwner::Moving)
    } else if !copies.iter().all(|copy| paths.insert(path(copy))) {
        Some(LeftToOwner::OneFile)
    } else if copies.iter().any(|copy| copy.folder != copies[0].folder) {
        Some(LeftToOwner::SeveralFolders)
    } else if copies.iter().any(|copy| copy.problem.is_some()) {
        Some(LeftToOwner::Refused)
    } else {
        None
    }
}

/// One file of every photo stays, the first one of [`best_first`], where the files are in one
/// folder. `photos`: all of them, newest first, with the files as `best_first` left them.
/// `before`: the photo that the last page ended with.
pub fn plan(photos: Vec<SamePhoto>, before: Option<i64>, limit: u16) -> SamePlan {
    let mut left: BTreeMap<LeftToOwner, u64> = BTreeMap::new();
    let mut planned = Vec::new();
    for photo in photos {
        if let Some(reason) = for_the_owner(&photo.copies) {
            *left.entry(reason).or_default() += 1;
            continue;
        }
        let mut copies = photo.copies.into_iter();
        // A file that left the archive since it was counted leaves nothing to choose.
        if let Some(keep) = copies.next().filter(|_| copies.len() > 0) {
            planned.push(PlannedPhoto {
                id: photo.id,
                bytes: photo.bytes,
                keep,
                trash: copies.collect(),
            });
        }
    }
    let total = planned.len() as u64;
    let files = planned.iter().map(|photo| photo.trash.len() as u64).sum();
    let bytes = planned
        .iter()
        .map(|photo| photo.bytes * photo.trash.len() as u64)
        .sum();
    planned.retain(|photo| before.is_none_or(|before| photo.id < before));
    let more = planned.len() > usize::from(limit);
    planned.truncate(limit.into());
    SamePlan {
        next_cursor: planned
            .last()
            .filter(|_| more)
            .map(|photo| photo.id.to_string()),
        photos: planned,
        total,
        files,
        bytes,
        left_out: left
            .into_iter()
            .map(|(reason, photos)| LeftOut { reason, photos })
            .collect(),
    }
}

/// The files are not those that the page showed.
pub fn copies_changed() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "copies_changed",
        "The files of this photo changed meanwhile.",
    )
}
/// No other file of the photo would stay, as far as the archive is known.
pub fn last_place() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "last_place",
        "The archive holds no other file of this photo.",
    )
}

#[async_trait]
pub trait Cleanup: Send + Sync {
    /// Newest first. `before`: the photo that the last page ended with.
    async fn same(&self, before: Option<i64>, limit: u16) -> Result<SamePage>;
    /// What [`plan`] makes of all of them. Nothing moves.
    async fn same_plan(&self, before: Option<i64>, limit: u16) -> Result<SamePlan>;
    async fn similar(&self, before: Option<i64>, limit: u16) -> Result<SimilarPage>;
    /// Asks for the moves, all of them or none. Returns how many.
    async fn keep_one(&self, photo: i64, keep: i64, trash: &[i64], who: &str) -> Result<u64>;
    async fn keep_all(&self, photo: i64, places: &[i64], who: &str) -> Result<()>;
    async fn not_similar(&self, photos: &[i64]) -> Result<()>;
    /// Last thrown away first. `after`: how many were read before.
    async fn trash(&self, after: u32, limit: u16) -> Result<TrashPage>;
    async fn to_trash(&self, photo: i64, place: i64, last: bool, who: &str) -> Result<()>;
    /// Back to where it was, beside what took its name meanwhile.
    async fn restore(&self, place: i64, who: &str) -> Result<()>;
    /// Asks for all of these files or none: only out of the trash, and only when they are what
    /// the owner was shown. Returns how many are on their way.
    async fn delete_for_good(&self, wanted: &DeleteForGood, who: &str) -> Result<u64>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(place: i64, standard_name: bool, user: &str, moving: bool) -> PhotoCopy {
        PhotoCopy {
            place,
            folder: String::new(),
            name: format!("{place}.jpg"),
            standard_name,
            usernames: user.split_whitespace().map(str::to_owned).collect(),
            moving,
            problem: None,
        }
    }

    #[test]
    fn the_plan_takes_only_what_leaves_no_question() {
        let photo = |id, copies| SamePhoto {
            id,
            width: None,
            height: None,
            bytes: 10,
            caption: None,
            copies,
        };
        let plain = |place| copy(place, false, "", false);
        let elsewhere = PhotoCopy {
            folder: "Friends".into(),
            ..plain(2)
        };
        let again = PhotoCopy {
            name: "1.JPG".into(),
            ..plain(2)
        };
        let refused = PhotoCopy {
            problem: Some("last_copy".into()),
            ..plain(2)
        };
        let photos = vec![
            photo(9, vec![plain(1), plain(2), plain(3)]),
            photo(8, vec![plain(1), elsewhere]),
            photo(7, vec![plain(1), copy(2, false, "", true)]),
            photo(6, vec![plain(1), again]),
            photo(5, vec![plain(1), refused]),
            photo(4, vec![plain(1)]),
            photo(3, vec![]),
            photo(2, vec![plain(5), plain(4)]),
        ];
        let all = plan(photos.clone(), None, 1);
        assert_eq!((all.total, all.files, all.bytes), (2, 3, 30));
        assert_eq!((all.photos[0].id, all.photos[0].keep.place), (9, 1));
        assert_eq!(all.photos[0].trash.len(), 2);
        let left: Vec<_> = all.left_out.iter().map(|left| left.reason).collect();
        assert_eq!(
            left,
            [
                LeftToOwner::SeveralFolders,
                LeftToOwner::Moving,
                LeftToOwner::Refused,
                LeftToOwner::OneFile
            ]
        );
        assert!(all.left_out.iter().all(|left| left.photos == 1));
        assert_eq!(all.next_cursor.as_deref(), Some("9"));
        let rest = plan(photos, Some(9), 1);
        assert_eq!((rest.total, rest.photos[0].keep.place), (2, 5));
        assert_eq!(rest.next_cursor, None);
    }

    #[test]
    fn the_standard_name_is_kept_before_the_folder_and_the_age() {
        let mut copies = [
            copy(1, true, "a", true),
            copy(2, false, "", false),
            copy(3, false, "a", false),
            copy(4, true, "", false),
            copy(5, true, "a", false),
            copy(6, true, "a", false),
        ];
        best_first(&mut copies);
        assert_eq!(copies.map(|copy| copy.place), [5, 6, 4, 3, 2, 1]);
    }
}
