//! Makes the database agree with one profile's folder on the NAS before a collection, in
//! both directions. The NAS is right. It asks nothing and deletes no record: a photo that
//! is nowhere on the NAS is recorded as missing, and its finished post is opened again.
//!
//! What a difference means is decided in `scrapper_core::archive_plan`, as for the scanner.
//! An error leaves everything as it is, and the collection does not start.
use crate::{
    inventory::{Inventory, Reading, Seen, complete, read_all},
    perceptual,
    storage::FilesystemArchive,
};
use chrono::{DateTime, Utc};
use scrapper_core::{
    Error, Result,
    archive_plan::{
        Action, Content, FoundFile, KnownPlace, PlaceState, Plan, Scan, Stamp, Step, is_skipped,
        must_read, plan,
    },
    limits::{ARCHIVE_FOLDER_UNREADABLE, CHECK_ALL, CHECK_READS, CHECK_SEARCH, SETTLED_FOR},
};
use scrapper_postgres::{
    archive_checks::ClaimedCheck,
    compact_inventory::{self as library, Applied, Area, Eyes, Run},
    reopened_posts::ReopenedPost,
};
use serde::Serialize;
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

const READERS: usize = 4;
/// How often the plan is made again after something changed in between.
const ROUNDS: usize = 4;

#[derive(Clone)]
pub struct ProfileCheck {
    pool: PgPool,
    files: FilesystemArchive,
    settled_for: Duration,
    searching_for: Duration,
}
/// What was found, for the log and the task.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub files: usize,
    pub read: usize,
    pub added: usize,
    pub moved: usize,
    pub edited: usize,
    pub confirmed: usize,
    pub missing: usize,
    /// Files that were not settled, or not read in time. The next check looks again.
    pub later: usize,
    /// Whether the rest of the archive was searched for lost photos. None: nothing to
    /// search. False: not in time, or not every folder. Then nothing is recorded as missing,
    /// and only posts that were skipped are opened again.
    pub searched: Option<bool>,
    pub reopened: Vec<i64>,
    /// Posts that were taken completely by a job that ended without success. They count as
    /// finished now.
    pub finished: usize,
}
impl Report {
    fn count(&mut self, group: &[Step]) {
        for step in group {
            match step.action {
                Action::Add { .. } => self.added += 1,
                Action::Move { .. } => self.moved += 1,
                Action::Edit { .. } | Action::EditedCopy { .. } => self.edited += 1,
                Action::Confirm { .. } => self.confirmed += 1,
                Action::Gone { .. } => self.missing += 1,
                Action::SeenAgain { .. } | Action::FirstAbsence { .. } => (),
            }
        }
    }
}

impl ProfileCheck {
    pub fn new(pool: PgPool, files: FilesystemArchive) -> Self {
        Self {
            pool,
            files,
            settled_for: SETTLED_FOR,
            searching_for: CHECK_SEARCH,
        }
    }
    /// How long nothing may have changed about a file before it is read.
    pub fn settled_for(mut self, time: Duration) -> Self {
        self.settled_for = time;
        self
    }
    /// When the search of the whole archive for lost photos ends, from the start of the check.
    pub fn searching_for(mut self, time: Duration) -> Self {
        self.searching_for = time;
        self
    }
    pub async fn run(&self, check: &ClaimedCheck) -> Result<Report> {
        let mut pass = Pass::new(self, check);
        pass.reconcile(false).await?;
        let lost = pass.lost().await?;
        let mut db = library::connect(&self.pool).await?;
        pass.report.finished = check.reopened().settle(&mut db).await?;
        drop(db);
        let candidates = self.reopened(check).await?;
        // Only a photo that the database knows can be somewhere else on the NAS.
        if lost.is_empty() && candidates.iter().all(|post| post.photos.is_empty()) {
            pass.report.reopened = candidates.iter().map(|post| post.post).collect();
            return Ok(pass.report);
        }
        // A photo of a lost place is needed. One of a candidate is missing already.
        let mut wanted = Wanted::default();
        for place in &lost {
            wanted.photos.insert(place.photo);
            wanted.sizes.insert(place.photo_size);
        }
        for post in &candidates {
            wanted.photos.extend(&post.photos);
            let sizes = post.sizes.iter().map(|size| size.cast_unsigned());
            wanted.sizes.extend(sizes);
        }
        let searched = pass.search(&wanted).await?;
        pass.report.searched = Some(searched);
        if !searched {
            let skipped = candidates.iter().filter(|post| post.photos.is_empty());
            pass.report.reopened = skipped.map(|post| post.post).collect();
            return Ok(pass.report);
        }
        pass.reconcile(true).await?;
        let undecided = pass.undecided_sizes();
        let reopened = self.reopened(check).await?.into_iter().filter(|post| {
            post.photos
                .iter()
                .all(|photo| wanted.photos.contains(photo))
                && !post
                    .sizes
                    .iter()
                    .any(|size| undecided.contains(&size.cast_unsigned()))
        });
        pass.report.reopened = reopened.map(|post| post.post).collect();
        Ok(pass.report)
    }
    async fn reopened(&self, check: &ClaimedCheck) -> Result<Vec<ReopenedPost>> {
        let mut db = library::connect(&self.pool).await?;
        check.reopened().choose(&mut db).await
    }
    async fn on_nas<T: Send + 'static>(
        &self,
        work: impl FnOnce(&FilesystemArchive) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let files = self.files.clone();
        tokio::task::spawn_blocking(move || work(&files))
            .await
            .map_err(|_| Error::unavailable("The check of the archive stopped unexpectedly."))?
    }
}
#[async_trait::async_trait]
impl Eyes for ProfileCheck {
    async fn stamps(&self, paths: Vec<String>) -> Result<HashMap<String, Stamp>> {
        let seen = self.on_nas(move |files| look_at(files, paths)).await?;
        let stamps = seen.into_iter().map(|(path, seen)| (path, seen.stamp));
        Ok(stamps.collect())
    }
}
/// The files that are at exactly these paths.
fn look_at(files: &FilesystemArchive, paths: Vec<String>) -> Result<HashMap<String, Seen>> {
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

#[derive(Default)]
struct Wanted {
    photos: HashSet<i64>,
    sizes: HashSet<u64>,
}
/// Everything that one check learned about the NAS.
struct Pass<'a> {
    check: &'a ProfileCheck,
    task: &'a ClaimedCheck,
    run: Run,
    started: Instant,
    started_at: DateTime<Utc>,
    /// What was read of a file with exactly this state.
    readings: HashMap<String, (Seen, Reading)>,
    /// Unregistered files elsewhere that can be a lost photo.
    elsewhere: Vec<String>,
    /// The files of the last round.
    contents: Vec<FoundFile>,
    report: Report,
}
impl<'a> Pass<'a> {
    fn new(check: &'a ProfileCheck, task: &'a ClaimedCheck) -> Self {
        Self {
            check,
            task,
            run: Run::new("archive-check", task.id.to_string()),
            started: Instant::now(),
            started_at: Utc::now(),
            readings: HashMap::new(),
            elsewhere: Vec::new(),
            contents: Vec::new(),
            report: Report::default(),
        }
    }
    /// Compares and applies until nothing changes in between any more. Only after the
    /// whole archive was searched is a photo `Gone`.
    async fn reconcile(&mut self, searched: bool) -> Result<()> {
        for _ in 0..ROUNDS {
            let plan = self.compare().await?;
            self.report.later = plan.later;
            let read = self.read_rows();
            let mut changed = false;
            for group in &plan.groups {
                let ends = |step: &Step| matches!(step.action, Action::Gone { .. });
                if !searched && group.iter().any(ends) {
                    continue;
                }
                let applied = library::apply(
                    &self.check.pool,
                    &self.task.root,
                    group,
                    &read,
                    perceptual::PROFILE,
                    self.check,
                    &self.run,
                );
                match applied.await? {
                    Applied::Done => self.report.count(group),
                    Applied::Changed => changed = true,
                }
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }
    /// A new listing of the folder and every place that belongs to it.
    async fn compare(&mut self) -> Result<Plan> {
        let folder = self.task.folder.clone();
        let mut files: BTreeMap<String, Seen> = self
            .check
            .on_nas(move |files| {
                let listing = Inventory::open(files)?.list(&folder, is_skipped)?;
                complete(&listing.unread_folders)?;
                Ok(listing.photos)
            })
            .await?;
        self.report.files = files.len();
        let mut looked: HashSet<String> = files.keys().cloned().collect();
        self.look(&mut files, &mut looked, self.elsewhere.clone())
            .await?;
        let mut photos: Vec<i64> = Vec::new();
        // A known photo that arrived brings its other places, and those bring files.
        let (places, contents) = loop {
            let places = self.places(&photos, &files).await?;
            let registered = places.iter().filter(|place| on_nas(place));
            let paths = registered.map(|place| place.path.clone()).collect();
            self.look(&mut files, &mut looked, paths).await?;
            let contents = self.contents(&files, &places).await?;
            let known: HashSet<i64> = places.iter().map(|place| place.photo).collect();
            let before = photos.len();
            photos.extend(
                contents
                    .iter()
                    .filter_map(known_photo)
                    .filter(|photo| !known.contains(photo)),
            );
            photos.sort_unstable();
            photos.dedup();
            if photos.len() == before {
                break (places, contents);
            }
        };
        let mut db = library::connect(&self.check.pool).await?;
        let mut compared: Vec<i64> = contents.iter().filter_map(known_photo).collect();
        let arrived: HashSet<&str> = contents
            .iter()
            .filter(|file| known_photo(file).is_some())
            .map(|file| file.path.as_str())
            .collect();
        let replaced = places.iter().filter(|place| arrived.contains(&*place.path));
        compared.extend(replaced.map(|place| place.photo));
        let scan = Scan {
            sentinel_found: true,
            previous_listing: self.started_at,
            files: contents,
            unread_folders: Vec::new(),
            // The trash is not looked at, so nothing is said about it.
            trash: None,
            open_intents: library::open_paths(&mut db, &self.task.root).await?,
            profile_folders: vec![self.task.folder.clone()],
            photos: library::photo_facts(&mut db, &compared).await?,
            // The owner is not asked before a collection.
            approved: places.iter().map(|place| place.id).collect(),
            places,
        };
        let plan = plan(&scan);
        self.contents = scan.files;
        Ok(plan)
    }
    async fn places(
        &self,
        photos: &[i64],
        files: &BTreeMap<String, Seen>,
    ) -> Result<Vec<KnownPlace>> {
        let inside = format!("{}/", self.task.folder);
        let outside = files.keys().filter(|path| !path.starts_with(&inside));
        let mut db = library::connect(&self.check.pool).await?;
        library::places(
            &mut db,
            Area {
                root: &self.task.root,
                folder: &self.task.folder,
                profile: self.task.profile,
                photos,
                paths: &outside.cloned().collect::<Vec<_>>(),
            },
        )
        .await
    }
    /// Adds the files at paths that were not looked at in this round.
    async fn look(
        &self,
        files: &mut BTreeMap<String, Seen>,
        looked: &mut HashSet<String>,
        paths: Vec<String>,
    ) -> Result<()> {
        let paths = paths.into_iter().filter(|path| looked.insert(path.clone()));
        let paths: Vec<String> = paths.collect();
        if !paths.is_empty() {
            let look = self.check.on_nas(move |files| look_at(files, paths));
            files.extend(look.await?);
        }
        Ok(())
    }
    /// Reads what changed. Everything that takes too long waits for the next check.
    async fn contents(
        &mut self,
        files: &BTreeMap<String, Seen>,
        places: &[KnownPlace],
    ) -> Result<Vec<FoundFile>> {
        let mut at: HashMap<&str, Vec<&KnownPlace>> = HashMap::new();
        for place in places.iter().filter(|place| on_nas(place)) {
            at.entry(&place.path).or_default().push(place);
        }
        let unchanged = |path: &str, seen: &Seen| match at.get(path).map(Vec::as_slice) {
            Some([place]) => !must_read(Some(place), seen.stamp, false),
            // Which of two places this file belongs to is in its bytes.
            _ => false,
        };
        let lost = places
            .iter()
            .filter(|place| on_nas(place) && !files.contains_key(&place.path));
        let lost: HashSet<u64> = lost.map(|place| place.photo_size).collect();
        let settled = self.settled_before();
        let mut unread: Vec<(String, Seen)> = files
            .iter()
            .filter(|(path, seen)| {
                usable(path, seen)
                    && seen.changed_ns <= settled
                    && !unchanged(path, seen)
                    && !self
                        .readings
                        .get(*path)
                        .is_some_and(|(read, _)| read == *seen)
            })
            .map(|(path, seen)| (path.clone(), *seen))
            .collect();
        // A file that can be a lost photo comes first.
        unread.sort_by_key(|(_, seen)| !lost.contains(&seen.stamp.size));
        self.read(unread, self.started + CHECK_READS).await?;

        let mut db = library::connect(&self.check.pool).await?;
        let read = |path: &str, seen: &Seen| match self.readings.get(path) {
            Some((of, reading)) if of == seen => Some(reading),
            _ => None,
        };
        let photos: Vec<_> = files
            .iter()
            .filter_map(|(path, seen)| match read(path, seen)? {
                Reading::Photo(photo) => Some((path.as_str(), &photo.identity)),
                _ => None,
            })
            .collect();
        let identities: Vec<_> = photos.iter().map(|(_, identity)| *identity).collect();
        let known = library::known_photos(&mut db, &identities).await?;
        let known: HashMap<&str, Option<i64>> =
            photos.iter().map(|(path, _)| *path).zip(known).collect();
        let content = |path: &str, seen: &Seen| {
            if !usable(path, seen) {
                return Content::Unusable;
            }
            if unchanged(path, seen) {
                return Content::Unread;
            }
            match read(path, seen) {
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
    /// Only what the NAS did not change after this moment is read.
    fn settled_before(&self) -> i64 {
        let now = Utc::now().timestamp_nanos_opt().unwrap_or(i64::MAX);
        let wait = i64::try_from(self.check.settled_for.as_nanos()).unwrap_or(i64::MAX);
        now.saturating_sub(wait)
    }
    async fn read(&mut self, files: Vec<(String, Seen)>, deadline: Instant) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let work = move |archive: &FilesystemArchive| {
            let read = read_all(archive, &files, READERS, deadline)?;
            Ok((files, read))
        };
        let (files, mut read) = self.check.on_nas(work).await?;
        self.report.read += read.len();
        for (path, seen) in files {
            if let Some(reading) = read.remove(&path) {
                self.readings.insert(path, (seen, reading));
            }
        }
        Ok(())
    }
    fn read_rows(&self) -> library::Read {
        let photos = self.readings.iter().filter_map(|(path, (_, reading))| {
            let Reading::Photo(photo) = reading else {
                return None;
            };
            Some((path.clone(), (photo.identity.clone(), photo.row.clone())))
        });
        photos.collect()
    }

    /// Places whose file was not found, after what could be decided was applied.
    async fn lost(&self) -> Result<Vec<KnownPlace>> {
        let mut places = self.places(&[], &BTreeMap::new()).await?;
        places.retain(|place| on_nas(place) && place.absent_since.is_some());
        Ok(places)
    }
    /// Looks for lost photos in the rest of the archive, among the files that are not
    /// registered and have the right size. False when it could not see everything in time.
    async fn search(&mut self, wanted: &Wanted) -> Result<bool> {
        let deadline = self.started + self.check.searching_for;
        let paths = self
            .check
            .on_nas(move |files| Inventory::open(files)?.paths(is_skipped, deadline))
            .await?;
        let Some(paths) = paths else {
            return Ok(false);
        };
        // The profile's own folder was read. One elsewhere only leaves the search open.
        if !paths.unread_folders.is_empty() {
            tracing::warn!(folders=?paths.unread_folders,stage="archive_check","Lost photos cannot be searched for in these folders");
            return Ok(false);
        }
        let mut db = library::connect(&self.check.pool).await?;
        let registered = library::registered_paths(&mut db, &self.task.root).await?;
        drop(db);
        let mut candidates = paths.photos;
        candidates.retain(|path| !registered.contains(path));
        let sizes = wanted.sizes.clone();
        let there = self
            .check
            .on_nas(move |files| look_at(files, candidates))
            .await;
        let there = match there {
            // The names in a folder were visible, but not its files.
            Err(error) if error.code == ARCHIVE_FOLDER_UNREADABLE => return Ok(false),
            there => there?,
        };
        let mut found: Vec<(String, Seen)> = there
            .into_iter()
            .filter(|(path, seen)| usable(path, seen) && sizes.contains(&seen.stamp.size))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let settled = self.settled_before();
        let read = found
            .iter()
            .filter(|(path, seen)| seen.changed_ns <= settled && !self.readings.contains_key(path));
        self.read(read.cloned().collect(), self.started + CHECK_ALL)
            .await?;
        let photos: Vec<_> = found
            .iter()
            .filter_map(|(path, _)| match &self.readings.get(path)?.1 {
                Reading::Photo(photo) => Some((path.clone(), &photo.identity)),
                _ => None,
            })
            .collect();
        let identities: Vec<_> = photos.iter().map(|(_, identity)| *identity).collect();
        let mut db = library::connect(&self.check.pool).await?;
        let known = library::known_photos(&mut db, &identities).await?;
        // Another photo of the same size is not the business of this profile.
        let others: HashSet<String> = photos
            .into_iter()
            .zip(known)
            .filter(|(_, photo)| !photo.is_some_and(|photo| wanted.photos.contains(&photo)))
            .map(|((path, _), _)| path)
            .collect();
        let inside = format!("{}/", self.task.folder);
        self.elsewhere = found
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| !path.starts_with(&inside) && !others.contains(path))
            .collect();
        Ok(true)
    }
    /// A missing photo of such a size may be one of the files that could not be read.
    fn undecided_sizes(&self) -> HashSet<u64> {
        let waiting =
            |file: &&FoundFile| matches!(file.content, Content::NotReady | Content::Unusable);
        let files = self.contents.iter().filter(waiting);
        files.map(|file| file.stamp.size).collect()
    }
}

fn on_nas(place: &KnownPlace) -> bool {
    matches!(place.state, PlaceState::Present | PlaceState::Conflicting)
}
fn known_photo(file: &FoundFile) -> Option<i64> {
    match file.content {
        Content::Photo(photo) => Some(photo),
        _ => None,
    }
}
fn usable(path: &str, seen: &Seen) -> bool {
    seen.regular && library::can_hold(path)
}
