//! Makes the database agree with the whole archive. The NAS is right, and nothing on it is
//! changed. When many photos are gone, their records stay until the owner said that this is
//! right. A full check also reads every file again, in portions.
//!
//! What a difference means is decided in `muselens_core::archive::archive_plan`, as for the check of
//! one profile. One run believes one listing: what is not there is only recorded as missing
//! when the next listing does not find it either.
use crate::{
    library::{
        chores::Going,
        inventory::{Inventory, Reread as Read, Seen, read_all, reread_all},
        nas::{Nas, Readings, Registered, compared, on_nas},
    },
    pictures::perceptual,
    storage::FilesystemArchive,
};
use chrono::Utc;
use muselens_core::{
    Error, Result,
    archive::{
        archive_plan::{
            Action, Balance, KnownPlace, PlaceState, Plan, Problem, Reason, Scan, Step, is_skipped,
            plan,
        },
        chores::Ended,
        library_check::{Asked, Findings, Reread},
    },
    base::limits::{LIBRARY_READING, LIBRARY_READS, SETTLED_FOR},
    contracts::archive_check::{
        CheckKind, CheckReport, CheckStep, FileChange, FileChangeKind, FileProblem,
        FileProblemKind, RenamedFolder,
    },
};
use muselens_postgres::archive::{
    inventory::{self as library, Applied, Run},
    library_checks::{Before, LibraryChecks, LibraryRun},
};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

const READERS: usize = 4;
/// A full check is in no hurry and leaves the NAS to everybody else.
const REREADERS: usize = 2;
/// Files that are read and compared at a time.
const PORTION: usize = 64;
/// Of a longer list, so many entries are kept.
const SHOWN: usize = 200;
const NAMED: usize = 30;

#[derive(Clone)]
pub struct LibraryCheck {
    pool: PgPool,
    nas: Nas,
    tasks: LibraryChecks,
    settled_for: Duration,
}
impl LibraryCheck {
    pub fn new(pool: PgPool, files: FilesystemArchive) -> Self {
        Self {
            tasks: LibraryChecks::new(pool.clone()),
            pool,
            nas: Nas(files),
            settled_for: SETTLED_FOR,
        }
    }
    /// How long nothing may have changed about a file before it is read.
    pub fn settled_for(mut self, time: Duration) -> Self {
        self.settled_for = time;
        self
    }
    pub async fn run(&self, task: &LibraryRun) -> Ended<Findings> {
        match self.carry_out(task).await {
            Ok(ended) => ended,
            Err(error) => Ended::Failed(error),
        }
    }
    async fn carry_out(&self, task: &LibraryRun) -> Result<Ended<Findings>> {
        let before = self.tasks.before().await?;
        let mut pass = Pass {
            check: self,
            task,
            findings: Findings {
                reread: before
                    .reread
                    .clone()
                    .filter(|_| task.kind == CheckKind::Full),
                ..Findings::default()
            },
            going: Going::new(&self.tasks, task),
        };
        let Some(unchanged) = pass.agree(&before).await? else {
            return Ok(Ended::Cut(pass.findings));
        };
        if task.kind == CheckKind::Full && !pass.reread(unchanged).await? {
            return Ok(Ended::Cut(pass.findings));
        }
        pass.finish_report();
        Ok(Ended::Done(pass.findings))
    }
}

/// A registered file that is still the listed one, with its place.
type Unchanged = Vec<(i64, String, Seen)>;

struct Pass<'a> {
    check: &'a LibraryCheck,
    task: &'a LibraryRun,
    findings: Findings,
    going: Going<'a>,
}
impl Pass<'_> {
    async fn step(&mut self, step: CheckStep, of: usize) -> Result<()> {
        (self.findings.step, self.findings.done, self.findings.of) = (step, 0, of as u64);
        self.going.tell(&self.findings).await
    }
    async fn done(&mut self, files: usize) -> Result<()> {
        self.findings.done += files as u64;
        self.going.tell_at_times(&self.findings).await
    }

    /// The quick part of every run. None: it has to stop, and begins again later. Otherwise
    /// the files that nothing happened to.
    async fn agree(&mut self, before: &Before) -> Result<Option<Unchanged>> {
        let check = self.check;
        self.step(CheckStep::Listing, 0).await?;
        let began = Utc::now();
        let (listing, trash) = check
            .nas
            .work(|files| {
                let mut inventory = Inventory::open(files)?;
                let listing = inventory.list("", is_skipped)?;
                // Without it nothing is said about what is in the trash.
                let trash = inventory.trash().ok();
                inventory.verify()?;
                Ok((listing, trash))
            })
            .await?;
        let files = listing.photos;
        let mut db = library::connect(&check.pool).await?;
        let places = library::all_places(&mut db, &self.task.root).await?;
        drop(db);
        let registered = Registered::new(&places);
        let Some(readings) = self.read(&files, &places, &registered).await? else {
            return Ok(None);
        };

        let mut db = library::connect(&check.pool).await?;
        let contents = readings.contents(&mut db, &files, &registered).await?;
        let approved = places.iter().filter(|place| {
            let until = before.approved_until;
            place
                .asked_since
                .is_some_and(|asked| until.is_some_and(|until| asked <= until))
        });
        let compared = compared(&contents, &places);
        let scan = Scan {
            sentinel_found: true,
            previous_listing: before.listed_at.unwrap_or(began),
            files: contents,
            unread_folders: listing.unread_folders,
            trash,
            open_intents: library::open_paths(&mut db, &self.task.root).await?,
            profile_folders: library::profile_folders(&mut db).await?,
            photos: library::photo_facts(&mut db, &compared).await?,
            approved: approved.map(|place| place.id).collect(),
            places,
        };
        drop(db);
        let (scan, plan) = tokio::task::spawn_blocking(move || {
            let plan = plan(&scan);
            (scan, plan)
        })
        .await
        .map_err(|_| Error::internal("The comparison stopped."))?;
        let paths: HashMap<i64, &str> = scan
            .places
            .iter()
            .map(|place| (place.id, place.path.as_str()))
            .collect();
        let registered = Registered::new(&scan.places);
        let still = |path: &str| {
            files
                .get(path)
                .is_some_and(|seen| registered.unchanged(path, seen))
        };
        self.findings.damaged = before.damaged.clone();
        self.findings.damaged.retain(|path| still(path));
        self.findings.damaged.extend(plan.damaged());
        self.findings.report = CheckReport {
            files: files.len() as u64,
            later: plan.later as u64,
            problems: problems(&plan),
            renamed_folders: plan
                .renamed_folders
                .iter()
                .map(|(from, to)| RenamedFolder {
                    from: from.clone(),
                    to: to.clone(),
                })
                .collect(),
            ..CheckReport::default()
        };
        if self.task.kind == CheckKind::Preview {
            for step in plan.groups.iter().flatten() {
                self.count(step, &paths);
            }
            return Ok(Some(Vec::new()));
        }
        if !self
            .apply(&plan, &readings.rows(), &scan.places, &paths)
            .await?
        {
            return Ok(None);
        }
        self.ask(&plan, &paths).await?;
        self.balance(&plan, &scan).await?;
        if scan.unread_folders.is_empty() {
            self.findings.listed_at = Some(began.into());
        }
        let unchanged = scan
            .places
            .iter()
            .filter(|place| on_nas(place))
            .filter(|place| still(&place.path));
        let mut unchanged: Unchanged = unchanged
            .map(|place| (place.id, place.path.clone(), files[&place.path]))
            .collect();
        unchanged.sort_by(|a, b| a.1.cmp(&b.1));
        Ok(Some(unchanged))
    }
    /// Reads what is new or changed. None: all work is to stand still.
    async fn read(
        &mut self,
        files: &BTreeMap<String, Seen>,
        places: &[KnownPlace],
        registered: &Registered<'_>,
    ) -> Result<Option<Readings>> {
        let mut unread = registered.unread(files, places, self.check.settled_for);
        // The rest waits for the next run.
        unread.truncate(LIBRARY_READS);
        self.step(CheckStep::Reading, unread.len()).await?;
        let deadline = Instant::now() + LIBRARY_READING;
        let mut readings = Readings::default();
        for portion in unread.chunks(PORTION) {
            if self.check.tasks.stands_still().await? {
                return Ok(None);
            }
            let portion = portion.to_vec();
            let work = move |archive: &FilesystemArchive| {
                let read = read_all(archive, &portion, READERS, deadline)?;
                Ok((portion, read))
            };
            let (portion, read) = self.check.nas.work(work).await?;
            let files = read.len();
            readings.add(portion, read);
            self.done(files).await?;
        }
        Ok(Some(readings))
    }

    /// False: all work is to stand still. What was done stays, and the next run does the rest.
    async fn apply(
        &mut self,
        plan: &Plan,
        read: &library::Read,
        places: &[KnownPlace],
        paths: &HashMap<i64, &str>,
    ) -> Result<bool> {
        let run = Run::new("archive-check", self.task.id.to_string());
        let steps = plan.groups.iter().map(Vec::len).sum();
        self.step(CheckStep::Writing, steps).await?;
        let trashed: HashSet<i64> = places
            .iter()
            .filter(|place| place.state == PlaceState::Trashed)
            .map(|place| place.id)
            .collect();
        for group in &plan.groups {
            if self.check.tasks.stands_still().await? {
                return Ok(false);
            }
            let applied = library::apply(
                &self.check.pool,
                &self.task.root,
                group,
                read,
                perceptual::PROFILE,
                &self.check.nas,
                &run,
            );
            match applied.await? {
                Applied::Done => {
                    for step in group {
                        // The owner emptied the trash. No photo went away with that.
                        let emptied = matches!(step.action, Action::FirstAbsence { place, .. } | Action::Gone { place } if trashed.contains(&place));
                        if !emptied {
                            self.count(step, paths);
                        }
                    }
                }
                // Somebody was faster. The next run looks again.
                Applied::Changed => self.findings.report.later += group.len() as u64,
            }
            self.done(group.len()).await?;
        }
        Ok(true)
    }
    fn count(&mut self, step: &Step, paths: &HashMap<i64, &str>) {
        let of = |place: &i64| paths.get(place).map(|path| (*path).to_owned());
        let report = &mut self.findings.report;
        let (kind, path, from) = match &step.action {
            Action::Add { path, .. } => {
                report.added += 1;
                (FileChangeKind::Added, Some(path.clone()), None)
            }
            Action::Move { place, path, .. } => {
                // Only the spelling can be the same, as when a name does not collide any more.
                report.moved += 1;
                (FileChangeKind::Moved, Some(path.clone()), of(place))
            }
            Action::Edit { path, .. } => {
                report.edited += 1;
                (FileChangeKind::Edited, Some(path.clone()), None)
            }
            Action::EditedCopy { place, .. } => {
                report.edited += 1;
                (FileChangeKind::Edited, of(place), None)
            }
            Action::Gone { place } => {
                report.missing += 1;
                (FileChangeKind::Missing, of(place), None)
            }
            Action::FirstAbsence { place, .. } => {
                report.unseen += 1;
                (FileChangeKind::Unseen, of(place), None)
            }
            Action::Confirm { .. } | Action::SeenAgain { .. } => return,
        };
        if let Some(path) = path
            && report.changes.len() < SHOWN
        {
            report.changes.push(FileChange { kind, path, from });
        }
    }
    /// Records who waits for the owner, and the question once it is one.
    async fn ask(&mut self, plan: &Plan, paths: &HashMap<i64, &str>) -> Result<()> {
        if plan.asked.is_empty() {
            return Ok(());
        }
        let mut db = library::connect(&self.check.pool).await?;
        let until = library::ask_about(&mut db, &plan.asked, Utc::now()).await?;
        if let (Some(question), Some(until)) = (&plan.question, until) {
            let folders = question.reasons.iter().filter_map(|reason| match reason {
                Reason::ProfileFolder(folder) => Some(folder.clone()),
                _ => None,
            });
            let named = question.places.iter().filter_map(|place| paths.get(place));
            let mut named: Vec<String> = named.map(|path| (*path).to_owned()).collect();
            named.sort_unstable();
            named.truncate(NAMED);
            self.findings.asked = Some(Asked {
                until: until.into(),
                files: question.places.len() as u64,
                folders: folders.collect(),
                paths: named,
            });
        }
        Ok(())
    }
    /// Whether the files and the records add up now. Unknown when something else was stored,
    /// moved or thrown away meanwhile, or when a part of the plan has to wait.
    async fn balance(&mut self, plan: &Plan, scan: &Scan) -> Result<()> {
        let report = &self.findings.report;
        if report.later != plan.later as u64 {
            return Ok(());
        }
        let count = |places: &[KnownPlace]| places.iter().filter(|place| on_nas(place)).count();
        let there: HashSet<i64> = scan
            .places
            .iter()
            .filter(|place| on_nas(place))
            .map(|place| place.id)
            .collect();
        let mut expected = there.len() as i64;
        for step in plan.groups.iter().flatten() {
            expected += match &step.action {
                Action::Add { .. } => 1,
                Action::Move { place, .. } if !there.contains(place) => 1,
                Action::EditedCopy { .. } => -1,
                Action::Gone { place } if there.contains(place) => -1,
                _ => 0,
            };
        }
        let mut db = library::connect(&self.check.pool).await?;
        let places = library::all_places(&mut db, &self.task.root).await?;
        if count(&places) as i64 == expected {
            let balance = Balance::new(scan.files.len(), &places, plan.count);
            self.findings.report.agrees = balance.agrees();
            if self.findings.report.agrees == Some(false) {
                tracing::warn!(event="library_unbalanced",task_id=%self.task.id,detail=?balance,stage="library_check","The files and the records do not add up");
            }
        }
        Ok(())
    }

    /// Reads the files that did not change, from where the last run stopped. False: something
    /// else comes first, and this goes on afterwards.
    async fn reread(&mut self, files: Unchanged) -> Result<bool> {
        let mut stands = self.findings.reread.take().unwrap_or(Reread {
            after: String::new(),
            done: 0,
            of: 0,
            finished: false,
        });
        let begin = files.partition_point(|(_, path, _)| *path <= stands.after);
        (stands.done, stands.of) = (begin as u64, files.len() as u64);
        self.findings.reread = Some(stands);
        self.step(CheckStep::Rereading, files.len()).await?;
        self.findings.done = begin as u64;
        for portion in files[begin..].chunks(PORTION) {
            if Utc::now() >= self.task.until {
                return Ok(true);
            }
            if self.going.has_to_stop().await? {
                return Ok(false);
            }
            self.going.let_photos_first().await?;
            self.compare(portion).await?;
            if let (Some(stands), Some((_, path, _))) = (&mut self.findings.reread, portion.last())
            {
                stands.after.clone_from(path);
                stands.done += portion.len() as u64;
            }
            self.done(portion.len()).await?;
        }
        if let Some(stands) = &mut self.findings.reread {
            stands.finished = true;
        }
        Ok(true)
    }
    async fn compare(&mut self, portion: &[(i64, String, Seen)]) -> Result<()> {
        let places: Vec<i64> = portion.iter().map(|(place, _, _)| *place).collect();
        let mut db = library::connect(&self.check.pool).await?;
        let recorded = library::recorded(&mut db, &places).await?;
        drop(db);
        let files: Vec<(String, Seen)> = portion
            .iter()
            .map(|(_, path, seen)| (path.clone(), *seen))
            .collect();
        let deadline = Instant::now() + LIBRARY_READING;
        let read = self
            .check
            .nas
            .work(move |archive| reread_all(archive, &files, REREADERS, deadline))
            .await?;
        // A place that was moved meanwhile is at another path, and says nothing here.
        for photo in recorded {
            let broken = match read.get(&photo.path) {
                Some(Read::Bytes(found)) => {
                    found.byte_size != photo.byte_size.cast_unsigned()
                        || found.sha256 != photo.sha256
                        || found.blake3 != photo.blake3
                }
                Some(Read::Unreadable) => true,
                Some(Read::Changed) | None => continue,
            };
            self.findings.damaged.retain(|path| *path != photo.path);
            if broken {
                tracing::warn!(event="photo_damaged",task_id=%self.task.id,stage="library_check","A photo is not the one any more that was stored");
                self.findings.damaged.push(photo.path);
            }
        }
        Ok(())
    }
    /// Damaged files come first in the list, and each file is in it once.
    fn finish_report(&mut self) {
        let damaged = &mut self.findings.damaged;
        damaged.sort_unstable();
        damaged.dedup();
        let known: HashSet<&str> = damaged.iter().map(String::as_str).collect();
        let report = &mut self.findings.report;
        report
            .problems
            .retain(|problem| !known.contains(problem.path.as_str()));
        let broken = damaged.iter().map(|path| FileProblem {
            kind: FileProblemKind::Damaged,
            path: path.clone(),
        });
        report.problems.splice(0..0, broken);
        report.problem_count = report.problems.len() as u64;
        report.problems.truncate(SHOWN);
    }
}

fn problems(plan: &Plan) -> Vec<FileProblem> {
    let notices = plan.notices.iter().map(|notice| FileProblem {
        kind: match notice.problem {
            Problem::PossiblyDamaged => FileProblemKind::Damaged,
            Problem::Unusable => FileProblemKind::Unusable,
            Problem::NameCollision => FileProblemKind::NameCollision,
            Problem::NameInUse => FileProblemKind::NameInUse,
            Problem::FolderNotReadable => FileProblemKind::FolderNotReadable,
        },
        path: notice.path.clone(),
    });
    notices.collect()
}
