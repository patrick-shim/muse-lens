//! What a check of the archive has in its hands: the NAS, and what was read of its files.
//! Shared by the check of one profile and the one of everything.
use crate::{
    library::inventory::{Inventory, Reading, Seen},
    storage::FilesystemArchive,
};
use chrono::Utc;
use muselens_core::{
    Error, Result,
    archive::archive_plan::{Content, FoundFile, KnownPlace, PlaceState, Stamp, must_read},
};
use muselens_postgres::archive::inventory::{self as library, Eyes};
use sqlx::PgConnection;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

#[derive(Clone)]
pub(crate) struct Nas(pub(crate) FilesystemArchive);
impl Nas {
    pub(crate) async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&FilesystemArchive) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let files = self.0.clone();
        tokio::task::spawn_blocking(move || work(&files))
            .await
            .map_err(|_| Error::unavailable("The check of the archive stopped unexpectedly."))?
    }
}
#[async_trait::async_trait]
impl Eyes for Nas {
    async fn stamps(&self, paths: Vec<String>) -> Result<HashMap<String, Stamp>> {
        let seen = self.work(move |files| look_at(files, paths)).await?;
        let stamps = seen.into_iter().map(|(path, seen)| (path, seen.stamp));
        Ok(stamps.collect())
    }
}
/// The files that are at exactly these paths.
pub(crate) fn look_at(
    files: &FilesystemArchive,
    paths: Vec<String>,
) -> Result<HashMap<String, Seen>> {
    let mut inventory = Inventory::open(files)?;
    let mut found = HashMap::with_capacity(paths.len());
    for path in paths {
        let there = inventory.look(&path);
        if there.is_err() {
            // Nothing is there when the NAS went away. That is another error.
            inventory.verify()?;
        }
        if let Some((actual, seen)) = there?
            && actual == path
        {
            found.insert(path, seen);
        }
    }
    inventory.verify()?;
    Ok(found)
}

pub(crate) fn on_nas(place: &KnownPlace) -> bool {
    matches!(place.state, PlaceState::Present | PlaceState::Conflicting)
}
pub(crate) fn known_photo(file: &FoundFile) -> Option<i64> {
    match file.content {
        Content::Photo(photo) => Some(photo),
        _ => None,
    }
}
pub(crate) fn usable(path: &str, seen: &Seen) -> bool {
    seen.regular && library::can_hold(path)
}
/// Only what the NAS did not change after this moment is read.
pub(crate) fn settled_before(wait: Duration) -> i64 {
    let now = Utc::now().timestamp_nanos_opt().unwrap_or(i64::MAX);
    now.saturating_sub(i64::try_from(wait.as_nanos()).unwrap_or(i64::MAX))
}

/// The places on the NAS by their path.
pub(crate) struct Registered<'a>(HashMap<&'a str, Vec<&'a KnownPlace>>);
impl<'a> Registered<'a> {
    pub(crate) fn new(places: &'a [KnownPlace]) -> Self {
        let mut at: HashMap<&str, Vec<&KnownPlace>> = HashMap::new();
        for place in places.iter().filter(|place| on_nas(place)) {
            at.entry(&place.path).or_default().push(place);
        }
        Self(at)
    }
    /// The file is still the one of its only place. Which of two places it belongs to is in
    /// its bytes.
    pub(crate) fn unchanged(&self, path: &str, seen: &Seen) -> bool {
        match self.0.get(path).map(Vec::as_slice) {
            Some([place]) => !must_read(Some(place), seen.stamp, false),
            _ => false,
        }
    }
    /// The files to read: new or changed, and written long enough ago. One that can be a lost
    /// photo comes first.
    pub(crate) fn unread(
        &self,
        files: &BTreeMap<String, Seen>,
        places: &[KnownPlace],
        settled_for: Duration,
    ) -> Vec<(String, Seen)> {
        let lost: HashSet<u64> = places
            .iter()
            .filter(|place| on_nas(place) && !files.contains_key(&place.path))
            .map(|place| place.photo_size)
            .collect();
        let settled = settled_before(settled_for);
        let mut unread: Vec<(String, Seen)> = files
            .iter()
            .filter(|(path, seen)| {
                usable(path, seen) && seen.changed_ns <= settled && !self.unchanged(path, seen)
            })
            .map(|(path, seen)| (path.clone(), *seen))
            .collect();
        unread.sort_by_key(|(_, seen)| !lost.contains(&seen.stamp.size));
        unread
    }
}

/// What was read of a file with exactly this state.
#[derive(Default)]
pub(crate) struct Readings(HashMap<String, (Seen, Reading)>);
impl Readings {
    pub(crate) fn add(&mut self, files: Vec<(String, Seen)>, mut read: HashMap<String, Reading>) {
        for (path, seen) in files {
            if let Some(reading) = read.remove(&path) {
                self.0.insert(path, (seen, reading));
            }
        }
    }
    pub(crate) fn of(&self, path: &str) -> Option<&Reading> {
        self.0.get(path).map(|(_, reading)| reading)
    }
    pub(crate) fn now(&self, path: &str, seen: &Seen) -> Option<&Reading> {
        match self.0.get(path) {
            Some((of, reading)) if of == seen => Some(reading),
            _ => None,
        }
    }
    /// The rows of the photos, as the library writes them.
    pub(crate) fn rows(&self) -> library::Read {
        let photos = self.0.iter().filter_map(|(path, (_, reading))| {
            let Reading::Photo(photo) = reading else {
                return None;
            };
            Some((path.clone(), (photo.identity.clone(), photo.row.clone())))
        });
        photos.collect()
    }
    /// What each file is, as far as it is known.
    pub(crate) async fn contents(
        &self,
        db: &mut PgConnection,
        files: &BTreeMap<String, Seen>,
        registered: &Registered<'_>,
    ) -> Result<Vec<FoundFile>> {
        let photos: Vec<_> = files
            .iter()
            .filter_map(|(path, seen)| match self.now(path, seen)? {
                Reading::Photo(photo) => Some((path.as_str(), &photo.identity)),
                _ => None,
            })
            .collect();
        let identities: Vec<_> = photos.iter().map(|(_, identity)| *identity).collect();
        let known = library::known_photos(db, &identities).await?;
        let known: HashMap<&str, Option<i64>> =
            photos.iter().map(|(path, _)| *path).zip(known).collect();
        let content = |path: &str, seen: &Seen| {
            if !usable(path, seen) {
                return Content::Unusable;
            }
            if registered.unchanged(path, seen) {
                return Content::Unread;
            }
            match self.now(path, seen) {
                Some(Reading::Photo(photo)) => match known[path] {
                    Some(id) => Content::Photo(id),
                    None if photo.is_decoded() => Content::New(photo.identity.clone()),
                    None => Content::Unusable,
                },
                Some(Reading::Unusable) => Content::Unusable,
                Some(Reading::Changed) | None => Content::NotReady,
            }
        };
        let found = files.iter().map(|(path, seen)| FoundFile {
            path: path.clone(),
            stamp: seen.stamp,
            content: content(path, seen),
        });
        Ok(found.collect())
    }
}
/// Known photos that arrived, and the photos that were registered at their paths. What is
/// known about both tells an edited copy.
pub(crate) fn compared(files: &[FoundFile], places: &[KnownPlace]) -> Vec<i64> {
    let arrived: HashMap<&str, i64> = files
        .iter()
        .filter_map(|file| Some((file.path.as_str(), known_photo(file)?)))
        .collect();
    let replaced = places
        .iter()
        .filter(|place| arrived.contains_key(&*place.path));
    let replaced = replaced.map(|place| place.photo);
    arrived.values().copied().chain(replaced).collect()
}
