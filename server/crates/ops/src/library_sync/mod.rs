//! Make the library inventory equal the photo archive, and attach what is known
//! about each photo. The archive is the truth and is only read.
//!
//! - `model`: facts, records and the reconciliation rule. No I/O.
//! - `archive`: read-only photo access.
//! - `cache`: inspection results between a preview and its apply.
//! - `captions`: external captions behind [`captions::CaptionSource`].
//! - `repository`: all SQL, in one fenced change.
mod archive;
mod cache;
mod captions;
mod model;
mod repository;

use archive::{Archive, inspect_all};
use cache::InspectionCache;
use captions::{CaptionSource, SqliteCaptions};
use model::{Plan, unchanged};
use repository::LibraryRepository;
use serde_json::json;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Preview reports and binds a plan. Apply writes that exact plan or nothing.
pub struct LibrarySync {
    root: PathBuf,
    cache: InspectionCache,
    workers: usize,
}
impl LibrarySync {
    pub fn new(root: &Path, cache: &Path, workers: usize) -> Self {
        Self {
            root: root.to_owned(),
            cache: InspectionCache::new(cache),
            workers: workers.clamp(1, 32),
        }
    }
    pub async fn run(&self, expected: Option<&str>) -> Result<()> {
        let library = LibraryRepository::connect().await?;
        let (key, id) = library.archive().await?;
        let archive = Archive::mounted(&self.root, id)?;
        let (files, other) = archive.walk()?;
        let (known, replaced) = library.locations(&key).await?;
        let early = library.unplaced().await?;
        let mut cached = self.cache.recall(&files)?;
        let mut facts = HashMap::new();
        let work = files
            .iter()
            .filter(|(path, state)| {
                known.get(*path).is_none_or(|row| {
                    !row.complete
                        || !row.verified
                        || !row.seen.is_some_and(|old| unchanged(old, **state))
                })
            })
            .filter(|(path, _)| match cached.remove(*path) {
                Some(_) if known.get(*path).is_some_and(|row| !row.verified) => true,
                Some(found) => facts.insert((*path).clone(), found).is_some(),
                None => true,
            })
            .map(|(path, state)| (path, *state))
            .collect::<Vec<_>>();
        let started = std::time::Instant::now();
        let (read, failed) = inspect_all(&archive, &work, self.workers);
        facts.extend(read);
        if !work.is_empty() {
            self.cache.remember(&facts)?;
        }
        let mut plan = Plan::decide(&files, &facts, &known, &early);
        plan.changed.extend(replaced);
        plan.changed.sort_unstable();
        let preview = plan.token(id, &facts)?;
        println!(
            "{}",
            json!({"archive_photos":files.len(),"other_files":other,"registered":known.len(),
            "needed":facts.len() + failed,"read":work.len(),"read_seconds":started.elapsed().as_secs(),"unreadable":failed,
            "without_similarity_hash":facts.values().filter(|f| f.lacks_similarity()).count(),
            "without_metadata":facts.values().filter(|f| f.lacks_metadata()).count(),
            "register":plan.insert.len(),"relink_early_records":plan.relink.len(),
            "early_records_not_in_archive":plan.unplaced.len(),
            "early_duplicates":plan.duplicate.len(),"refresh":plan.refresh.len(),
            "mark_missing":plan.absent.len(),"content_changed":plan.changed.len(),"preview":preview})
        );
        let Some(expected) = expected else {
            return Ok(());
        };
        if expected != preview || failed != 0 || files.is_empty() {
            return Err("plan differs from the reviewed preview".into());
        }
        let mut change = library.change().await?;
        let places: Vec<i64> = [&plan.absent, &plan.changed, &plan.unplaced, &plan.duplicate]
            .into_iter()
            .flatten()
            .copied()
            .chain(plan.refresh.iter().chain(&plan.relink).map(|row| row.0))
            .collect();
        change.lock_photos(&key, &places, &facts).await?;
        change.mark_missing(&plan.absent, "absent").await?;
        change
            .mark_missing(&plan.changed, "content_changed")
            .await?;
        change
            .mark_missing(&plan.unplaced, "early_record_not_in_archive")
            .await?;
        change
            .mark_missing(&plan.duplicate, "early_duplicate_of_registered")
            .await?;
        change.end_collisions(&key).await?;
        change.write_photos(&facts).await?;
        change.refresh(&plan.refresh, &facts).await?;
        change.relink(&key, &plan.relink, &facts).await?;
        change.add(&key, &plan.insert, &facts).await?;
        change.clear_absences(&key).await?;
        // The database must now name exactly the files seen, with their sizes.
        let stored = change.inventory(&key).await?;
        if stored.len() != files.len()
            || stored
                .iter()
                .any(|(path, size)| files.get(path).map(|f| f.size) != *size)
            || archive.walk()?.0 != files
        {
            return Err("database and archive differ after the change".into());
        }
        change.commit(&json!({"action":"inventory","archive_uuid":id,"photos":files.len(),"registered":plan.insert.len(),
        "relinked":plan.relink.len(),"early_records_not_in_archive":plan.unplaced.len(),"early_duplicates":plan.duplicate.len(),
        "refreshed":plan.refresh.len(),"missing":plan.absent.len(),"content_changed":plan.changed.len(),"preview":preview})).await?;
        println!("{}", json!({"applied":true,"photos":files.len()}));
        Ok(())
    }
}
/// Attach captions from a closed SQLite snapshot to photos with the same bytes.
pub async fn import_captions(snapshot: &Path, digest: &str) -> Result<()> {
    let source = SqliteCaptions::open(snapshot, digest)?;
    let library = LibraryRepository::connect().await?;
    let mut change = library.change().await?;
    let (mut read, mut unusable, mut inserted) = (0, 0, 0);
    let mut after = String::new();
    loop {
        let page = source.page(&after)?;
        let Some(last) = page.last else { break };
        after = last;
        read += page.rows.len() + page.unusable;
        unusable += page.unusable;
        inserted += change.add_captions(source.snapshot(), page.rows).await?;
    }
    let summary = json!({"action":"captions","snapshot_sha256":source.snapshot(),"read":read,
        "unusable":unusable,"inserted":inserted,"photos_without_caption":change.photos_without_caption().await?});
    change.commit(&summary).await?;
    println!("{summary}");
    Ok(())
}
