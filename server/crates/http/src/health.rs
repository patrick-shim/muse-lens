//! Problems of the server itself, found before they stop the work. Each check
//! looks now and then; the progress shows what they found last, so no page waits for one.
mod checks;
mod disks;
mod parts;

use async_trait::async_trait;
use checks::*;
use chrono::{DateTime, Utc};
use disks::{Disks, GIGABYTE, rooms};
use muselens_core::{
    Error, Result,
    base::retry::Backoff,
    computers::board::ComputerBoard,
    contracts::web::{Problem, ProblemKind, Progress, ServerHealth},
    services::web_views::{HealthReader, MaintenanceDesk, ProgressReader, WatchKind, Watermarks},
};
use muselens_postgres::{
    archive::{
        library_checks::LibraryChecks, moves::ArchiveMoves, part_facts::PartFactsRepository,
    },
    base::{
        connection::{DatabasePolicy, PgPool},
        promises,
    },
    collection::{
        archive_checks::ArchiveChecks, chosen::ChosenRepository, reopened_posts::RecentPosts,
    },
    screens::progress::ProgressRepository,
};
use muselens_release::{Shelf, shelf::Rehearsal};
use parts::{Backup, Facts, parts, said};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, watch},
    task::JoinHandle,
    time::Instant,
};

/// What each check found last.
type Found = Vec<Vec<Problem>>;

/// Whether it is the problem that was told before. Its number alone may change with every look.
fn same(one: &Problem, other: &Problem) -> bool {
    let known = |problem: &Problem| Problem {
        count: 0,
        ..problem.clone()
    };
    known(one) == known(other)
}

/// Those that nobody told so far, and how many fewer there are.
fn news(before: &[Problem], now: &[Problem]) -> (Vec<Problem>, usize) {
    let new = |problem: &&Problem| !before.iter().any(|before| same(before, problem));
    (
        now.iter().filter(new).cloned().collect(),
        before.len().saturating_sub(now.len()),
    )
}

/// Look until the service ends. A check that did not work keeps what was found before.
async fn look(mut check: Box<dyn Check>, place: usize, found: watch::Sender<Found>) {
    let code = check.name();
    let every = check.every();
    let mut retry = Backoff::new(RETRY_FIRST, every);
    loop {
        let wait = match check.find().await {
            Ok(now) => {
                retry.reset();
                let wait = if now.is_empty() {
                    every
                } else {
                    every.min(CHECK_AGAIN)
                };
                let (mut new, mut gone) = (Vec::new(), 0);
                found.send_if_modified(|before| {
                    (new, gone) = news(&before[place], &now);
                    let changed = before[place] != now;
                    before[place] = now;
                    changed
                });
                if gone > 0 {
                    tracing::info!(
                        event = "problem_gone",
                        problem = code,
                        count = gone,
                        "A problem of the server is gone"
                    );
                }
                for problem in new {
                    tracing::warn!(event="problem_found",problem=code,count=problem.count,since=?problem.at,"The server has a problem");
                }
                wait
            }
            Err(error) => {
                let wait = retry.next_delay();
                tracing::warn!(event="problem_check_failed",problem=code,error_type=%error.code,detail=%error.message,retry_delay_seconds=wait.as_secs(),"A check of the server did not work");
                wait
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// What is read of the database.
pub(crate) struct Records {
    pub(crate) work: ProgressRepository,
    pub(crate) moves: ArchiveMoves,
    pub(crate) posts: RecentPosts,
    pub(crate) folders: ArchiveChecks,
    pub(crate) library: LibraryChecks,
    pub(crate) chosen: ChosenRepository,
    pub(crate) parts: PartFactsRepository,
    pub(crate) pool: PgPool,
}
impl Records {
    pub(crate) fn of(pool: &PgPool) -> Self {
        Self {
            work: ProgressRepository::new(pool.clone()),
            moves: ArchiveMoves::new(pool.clone()),
            posts: RecentPosts::new(pool.clone()),
            folders: ArchiveChecks::new(pool.clone()),
            library: LibraryChecks::new(pool.clone()),
            chosen: ChosenRepository::new(pool.clone()),
            parts: PartFactsRepository::new(pool.clone()),
            pool: pool.clone(),
        }
    }
}

/// What is read when somebody asks, and not by a check.
#[async_trait]
trait Known: Send + Sync {
    /// The problems that the database knows of.
    async fn problems(&self) -> Result<Vec<Problem>>;
    async fn facts(&self) -> Result<Facts>;
}
struct Here {
    work: ProgressRepository,
    parts: PartFactsRepository,
    shelf: Option<Shelf>,
    disks: Vec<PathBuf>,
    desk: Arc<dyn MaintenanceDesk>,
}
#[async_trait]
impl Known for Here {
    async fn problems(&self) -> Result<Vec<Problem>> {
        self.work.problems().await
    }
    async fn facts(&self) -> Result<Facts> {
        let shelf = self.shelf.clone();
        let backup = tokio::task::spawn_blocking(move || {
            let shelf = shelf?;
            shelf.tells_backups()?;
            Some(match shelf.backed_up() {
                Some(at) if shelf.backup_is_open() => Backup::Open(at),
                Some(at) => Backup::Done(at),
                None => Backup::First,
            })
        })
        .await
        .map_err(|_| Error::unavailable("The note of the last backup was not read."))?;
        // A disk that cannot be looked at now is told by its check.
        let rooms = rooms(self.disks.clone()).await.unwrap_or_default();
        Ok(Facts {
            stored: self.parts.read().await?,
            rests: self.desk.standstill().await?.is_some(),
            backup: backup.unwrap_or(Backup::Unknown),
            room: rooms.into_iter().map(|(_, free)| free / GIGABYTE).min(),
        })
    }
}

/// Facts are read again when somebody asks later than this.
const FRESH: Duration = Duration::from_secs(30);

/// How the server does: what the checks found, and each of its parts.
pub(crate) struct Health {
    known: Arc<dyn Known>,
    last: Mutex<Option<(Instant, Facts)>>,
    found: watch::Receiver<Found>,
    looking: Vec<JoinHandle<()>>,
}
impl Health {
    pub(crate) fn start(
        records: Records,
        policy: DatabasePolicy,
        updates: Option<&Path>,
        staging: &Path,
        archive: Option<&Path>,
        desk: Arc<dyn MaintenanceDesk>,
    ) -> Self {
        let Records {
            work,
            moves,
            posts,
            folders,
            library,
            chosen,
            parts,
            pool,
        } = records;
        let mut checks: Vec<Box<dyn Check>> = vec![
            Box::new(Certificate(policy)),
            Box::new(Refusals),
            Box::new(Durability(pool.clone())),
            Box::new(Promises {
                records: Arc::new(promises::Records::new(pool)),
                settles: SETTLES,
            }),
            Box::new(Names(moves)),
            Box::new(Skips(posts.clone())),
            Box::new(Sizes(posts)),
            Box::new(Damaged(folders)),
            Box::new(Library(library)),
            Box::new(Chosen(chosen)),
            Box::new(Storing(work.clone())),
            Box::new(Photos {
                work: work.clone(),
                oldest: None,
                desk: Arc::clone(&desk),
            }),
        ];
        let mut disks = vec![staging.to_owned()];
        // Compose always gives the folder. A backup that cannot leave its note there says so.
        if let Some(updates) = updates {
            disks.push(updates.join("shared"));
            checks.push(Box::new(Backups {
                shelf: Shelf::new(updates),
                since: Instant::now(),
                rested: None,
                desk: Arc::clone(&desk),
            }));
        }
        checks.push(Box::new(Disks {
            kind: ProblemKind::ServerDiskFull,
            folders: disks.clone(),
        }));
        checks.push(Box::new(Disks {
            kind: ProblemKind::ArchiveFull,
            folders: archive.map(Path::to_owned).into_iter().collect(),
        }));
        let here = Here {
            work,
            parts,
            shelf: updates.map(Shelf::new),
            disks,
            desk,
        };
        Self::with(Arc::new(here), checks)
    }
    fn with(known: Arc<dyn Known>, checks: Vec<Box<dyn Check>>) -> Self {
        let (sender, found) = watch::channel(vec![Vec::new(); checks.len()]);
        let looking = checks
            .into_iter()
            .enumerate()
            .map(|(place, check)| tokio::spawn(look(check, place, sender.clone())))
            .collect();
        Self {
            known,
            last: Mutex::default(),
            found,
            looking,
        }
    }
    fn found(&self) -> Vec<Problem> {
        self.found.borrow().iter().flatten().cloned().collect()
    }
    async fn facts(&self) -> Result<Facts> {
        let mut last = self.last.lock().await;
        if let Some((at, facts)) = &*last
            && at.elapsed() < FRESH
        {
            return Ok(facts.clone());
        }
        let facts = self.known.facts().await?;
        *last = Some((Instant::now(), facts.clone()));
        Ok(facts)
    }
}
impl Drop for Health {
    fn drop(&mut self) {
        for looking in &self.looking {
            looking.abort();
        }
    }
}
#[async_trait]
impl HealthReader for Health {
    async fn health(&self) -> Result<ServerHealth> {
        let mut problems = self.found();
        problems.extend(self.known.problems().await?);
        Ok(ServerHealth {
            parts: parts(&self.facts().await?, &problems, Utc::now()),
            problems: said(problems),
        })
    }
}

/// The numbers of a computer's own screen come before those that its heartbeats brought.
fn as_said(progress: &mut Progress) {
    for computer in &progress.computers {
        let Some(work) = computer.said.as_ref().and_then(|said| said.work.as_ref()) else {
            continue;
        };
        for job in &mut progress.running {
            if work.posts.is_some()
                && job.computer == computer.name
                && job.username == work.username
            {
                (job.post, job.posts) = (work.post, work.posts);
            }
        }
    }
}

/// The progress of the work together with the health of the server and what the computers say.
pub(crate) struct WithHealth {
    pub(crate) work: Arc<dyn ProgressReader>,
    pub(crate) health: Health,
    pub(crate) board: Arc<dyn ComputerBoard>,
}
#[async_trait]
impl ProgressReader for WithHealth {
    async fn progress(&self) -> Result<Progress> {
        let mut progress = self.work.progress().await?;
        progress.problems.splice(0..0, self.health.found());
        progress.health = parts(&self.health.facts().await?, &progress.problems, Utc::now());
        progress.problems = said(progress.problems);
        for computer in &mut progress.computers {
            computer.said = computer.id.and_then(|id| self.board.said(id));
        }
        as_said(&mut progress);
        Ok(progress)
    }
    async fn watermarks(&self) -> Result<Watermarks> {
        let mut marks = self.work.watermarks().await?;
        marks.insert(
            (WatchKind::Progress, "health".to_owned()),
            format!("{:?}", *self.health.found.borrow()),
        );
        marks.insert((WatchKind::Progress, "said".to_owned()), self.board.mark());
        Ok(marks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use muselens_core::contracts::web::{HealthTone, TodayCounts};
    use serde_json::{Value, json};
    use uuid::Uuid;

    struct Nothing;
    #[async_trait]
    impl ProgressReader for Nothing {
        async fn progress(&self) -> Result<Progress> {
            Ok(Progress {
                running: Vec::new(),
                waiting: Vec::new(),
                waiting_total: 0,
                problems: Vec::new(),
                health: Vec::new(),
                today: TodayCounts {
                    photos_saved: 0,
                    photos_without_person: 0,
                    photos_failed: 0,
                    profiles_finished: 0,
                },
                computers: Vec::new(),
            })
        }
        async fn watermarks(&self) -> Result<Watermarks> {
            Ok(Watermarks::new())
        }
    }

    struct Knows(std::sync::atomic::AtomicUsize);
    #[async_trait]
    impl Known for Knows {
        async fn problems(&self) -> Result<Vec<Problem>> {
            Ok(Vec::new())
        }
        async fn facts(&self) -> Result<Facts> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(Facts {
                stored: Default::default(),
                rests: false,
                backup: Backup::First,
                room: None,
            })
        }
    }

    struct Finds(watch::Receiver<Vec<Problem>>);
    #[async_trait]
    impl Check for Finds {
        fn name(&self) -> &'static str {
            "test"
        }
        async fn find(&mut self) -> Result<Vec<Problem>> {
            Ok(self.0.borrow().clone())
        }
    }
    #[test]
    fn work_that_runs_shows_the_numbers_of_the_screen_it_runs_at() {
        let shown = |said: Value| {
            let mut progress: Progress = serde_json::from_value(json!({
                "running":[{"job_id":Uuid::nil(),"profile_id":1,"username":"sample.account",
                    "computer":"Fixture PC","started_at":"2026-12-30T00:00:00Z","post":12,"posts":444,
                    "photos_saved":0,"photos_left":0,"photos_without_person":0,"photos_failed":0}],
                "waiting":[],"waiting_total":0,"problems":[],
                "today":{"photos_saved":0,"photos_without_person":0,"photos_failed":0,"profiles_finished":0},
                "computers":[{"name":"Fixture PC","online":true,
                    "said":{"stands":"working","words":"받는 중","takes":[],"work":said}}]
            }))
            .unwrap();
            as_said(&mut progress);
            (progress.running[0].post, progress.running[0].posts)
        };
        let own = json!({"username":"sample.account","post":20,"posts":444});
        assert_eq!(shown(own), (Some(20), Some(444)));
        let recorded = (Some(12), Some(444));
        assert_eq!(shown(Value::Null), recorded);
        assert_eq!(shown(json!({"username":"sample.account"})), recorded);
        let next = json!({"username":"next.account","post":1,"posts":2});
        assert_eq!(shown(next), recorded);
    }

    #[test]
    fn a_problem_is_logged_when_it_comes_and_not_with_every_number() {
        let problem = |kind, username: Option<&str>, count, day: i64| Problem {
            kind,
            username: username.map(str::to_owned),
            count,
            at: DateTime::from_timestamp(day * 86_400, 0).map(Into::into),
            files: Vec::new(),
            said: None,
        };
        let small = |count| vec![problem(ProblemKind::SmallPhotos, None, count, 0)];
        assert_eq!(news(&[], &small(95)), (small(95), 0));
        assert_eq!(news(&small(95), &small(131)), (Vec::new(), 0));
        assert_eq!(news(&small(131), &[]), (Vec::new(), 1));
        // Of another profile, of a later check or of another kind is another one.
        let damaged = |name, day| problem(ProblemKind::DamagedPhotos, Some(name), 1, day);
        let (one, two) = (damaged("one", 1), damaged("two", 1));
        let both = [one.clone(), two.clone()];
        assert_eq!(news(&both[..1], &both), (vec![two], 0));
        assert_eq!(news(&both, &both[..1]), (Vec::new(), 1));
        let later = damaged("one", 2);
        assert_eq!(news(&[one], std::slice::from_ref(&later)), (vec![later], 0));
        let ended = problem(ProblemKind::DatabaseCertificateEnded, None, 0, 9);
        let ends = problem(ProblemKind::DatabaseCertificate, None, 1, 9);
        assert_eq!(
            news(&[ends], std::slice::from_ref(&ended)),
            (vec![ended], 0)
        );
    }
    #[tokio::test(start_paused = true)]
    async fn what_was_found_is_in_the_progress_and_changes_it() {
        let problem = |days| {
            let end = Utc::now() + chrono::Duration::days(days);
            certificate_problem(end, Utc::now()).into_iter().collect()
        };
        let (first, look_first) = watch::channel(problem(400));
        let (_second, look_second) = watch::channel(problem(9));
        let known = Arc::new(Knows(Default::default()));
        let checks: Vec<Box<dyn Check>> =
            vec![Box::new(Finds(look_first)), Box::new(Finds(look_second))];
        let health = WithHealth {
            work: Arc::new(Nothing),
            health: Health::with(known.clone(), checks),
            board: Arc::new(crate::web_v1::NoBoard),
        };
        let shown = async || health.progress().await.unwrap().problems;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(shown().await.len(), 1);
        let before = health.watermarks().await.unwrap();
        first.send_replace(problem(5));
        tokio::time::sleep(CHECK_EVERY).await;
        // Each check changes only what it found itself.
        assert_eq!(shown().await.len(), 2);
        assert_ne!(before, health.watermarks().await.unwrap());
        first.send_replace(problem(400));
        tokio::time::sleep(CHECK_AGAIN).await;
        assert_eq!(shown().await.len(), 1);
        // The parts say the same, and many who ask at once are one question for the database.
        let asked = || known.0.load(std::sync::atomic::Ordering::Relaxed);
        let before = asked();
        for _ in 0..9 {
            let progress = health.progress().await.unwrap();
            assert_eq!(progress.health.len(), 5);
            assert_eq!(progress.health[1].tone, HealthTone::Warn);
        }
        let told = health.health.health().await.unwrap();
        assert_eq!((told.parts.len(), told.problems.len()), (5, 1));
        // An app from before this kind has its words and when to notify from here.
        let words = told.problems[0].said.as_ref().unwrap();
        assert!(!words.title.is_empty() && words.told_after.is_some());
        assert!(asked() <= before + 1);
        tokio::time::sleep(FRESH).await;
        shown().await;
        assert!(asked() > before);
    }
}
