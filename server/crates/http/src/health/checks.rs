//! What can be wrong with the server, and how each of it is found.
use super::*;
use muselens_core::base::limits::{SKIPPED_IN_ONE_DAY, SKIPPED_ONE_OF};
use muselens_core::{
    archive::records_check::RecordsReader,
    contracts::records_check::{RecordPromise, RecordsCheck},
};
use muselens_postgres::base::{
    certificate, durability,
    refusals::{self, Refusal},
};

pub(super) const CHECK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// While something is wrong, so that it is gone soon after it was put right.
pub(super) const CHECK_AGAIN: Duration = Duration::from_secs(60 * 60);
/// For what can go wrong within the hour.
pub(super) const CHECK_OFTEN: Duration = Duration::from_secs(10 * 60);
/// For what the owner may just have answered.
const CHECK_SOON: Duration = Duration::from_secs(120);
/// As the promises give work ten minutes before they call it stuck.
pub(super) const SETTLES: Duration = Duration::from_secs(15 * 60);
pub(super) const RETRY_FIRST: Duration = Duration::from_secs(60);
/// An owner who looks once a week still has a week to change the certificate.
const NOTICE_DAYS: i64 = 14;
/// Fewer new photos of a day than this say nothing about all.
const SIZES_TELL: u64 = 30;

/// One thing that can be wrong with the server.
#[async_trait]
pub(super) trait Check: Send {
    /// For the log.
    fn name(&self) -> &'static str;
    /// How long it may stay unseen.
    fn every(&self) -> Duration {
        CHECK_EVERY
    }
    async fn find(&mut self) -> Result<Vec<Problem>>;
}

pub(super) struct Certificate(pub(super) DatabasePolicy);
#[async_trait]
impl Check for Certificate {
    fn name(&self) -> &'static str {
        "database_certificate"
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let end = certificate::ends(&self.0).await?;
        Ok(certificate_problem(end, Utc::now()).into_iter().collect())
    }
}
/// The certificate as a problem, once its end is near.
pub(super) fn certificate_problem(end: DateTime<Utc>, now: DateTime<Utc>) -> Option<Problem> {
    let left = end - now;
    let (kind, count) = if left <= chrono::Duration::zero() {
        (ProblemKind::DatabaseCertificateEnded, 0)
    } else {
        // Its last hours are a day too. No days left would sound as if it had ended.
        let days = u64::try_from(left.num_days()).unwrap_or(0).max(1);
        (ProblemKind::DatabaseCertificate, days)
    };
    (left.num_days() < NOTICE_DAYS).then(|| Problem {
        kind,
        username: None,
        count,
        at: Some(end.into()),
        files: Vec::new(),
        said: None,
    })
}

/// It costs nothing to look, because the failures themselves tell it.
pub(super) struct Refusals;
#[async_trait]
impl Check for Refusals {
    fn name(&self) -> &'static str {
        "database_refuses"
    }
    fn every(&self) -> Duration {
        Duration::from_secs(60)
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        Ok(refusal_problem(refusals::lately()).into_iter().collect())
    }
}
fn refusal_problem(refusal: Option<Refusal>) -> Option<Problem> {
    let kind = match refusal? {
        Refusal::Full => ProblemKind::DatabaseFull,
        Refusal::ReadOnly => ProblemKind::DatabaseReadOnly,
    };
    Some(Problem {
        kind,
        username: None,
        count: 1,
        at: None,
        files: Vec::new(),
        said: None,
    })
}

/// Whether the records agree with each other. It reads every photo, so once a day is enough.
pub(super) struct Promises {
    pub(super) records: Arc<dyn RecordsReader>,
    /// How long work that was cut has to put itself right.
    pub(super) settles: Duration,
}
#[async_trait]
impl Check for Promises {
    fn name(&self) -> &'static str {
        "records_broken"
    }
    fn every(&self) -> Duration {
        Duration::from_secs(24 * 60 * 60)
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let began = Instant::now();
        let mut broken = self.records.check().await?;
        if broken.broken > 0 {
            // A server that was off takes up in its first minutes what it had begun.
            tokio::time::sleep(self.settles).await;
            let again = self.records.check().await?;
            broken = still_broken(&broken, again);
        }
        tracing::info!(
            event = "records_checked",
            count = broken.broken,
            duration_ms = began.elapsed().as_millis() as u64,
            "The records were compared with each other"
        );
        Ok(records_problem(&broken).into_iter().collect())
    }
}
/// Only the promises that were broken before as well.
fn still_broken(before: &RecordsCheck, mut now: RecordsCheck) -> RecordsCheck {
    now.checks.retain(|check| {
        let same = |old: &&RecordPromise| old.name == check.name && old.broken > 0;
        before.checks.iter().any(|old| same(&old))
    });
    now.broken = now.checks.iter().map(|check| check.broken).sum();
    now
}
fn records_problem(found: &RecordsCheck) -> Option<Problem> {
    (found.broken > 0).then(|| Problem {
        kind: ProblemKind::RecordsBroken,
        username: None,
        count: found.broken,
        at: None,
        files: Vec::new(),
        said: None,
    })
}

/// Whether the database keeps what it said it had stored when the power goes.
pub(super) struct Durability(pub(super) PgPool);
#[async_trait]
impl Check for Durability {
    fn name(&self) -> &'static str {
        "database_unsafe"
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let problem = Problem {
            kind: ProblemKind::DatabaseUnsafe,
            username: None,
            count: 1,
            at: None,
            files: Vec::new(),
            said: None,
        };
        let safe = durability::is_safe(&self.0).await?;
        Ok(Some(problem).filter(|_| !safe).into_iter().collect())
    }
}

pub(super) struct Names(pub(super) ArchiveMoves);
#[async_trait]
impl Check for Names {
    fn name(&self) -> &'static str {
        "kept_names"
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let count = self.0.kept_names().await?;
        let problem = Problem {
            kind: ProblemKind::KeptNames,
            username: None,
            count,
            at: None,
            files: Vec::new(),
            said: None,
        };
        Ok(Some(problem).filter(|_| count > 0).into_iter().collect())
    }
}

/// Made each day by the timer of the host, which tells the time of the last whole one.
pub(super) struct Backups {
    pub(super) shelf: Shelf,
    /// Before the first one was told, the server cannot know of an older one.
    pub(super) since: Instant,
    /// The owner let all work stand still, and with it the backup. The next ones take their time.
    pub(super) rested: Option<Instant>,
    pub(super) desk: Arc<dyn MaintenanceDesk>,
}
/// Two nights in a row, and what a slow one or a restart of the host takes. Once is made up for
/// by the next night, and the screen always says when the last one was.
const BACKUP_HOURS: i64 = 54;
const COPY_TAKES: chrono::Duration = chrono::Duration::hours(2);
#[async_trait]
impl Check for Backups {
    fn name(&self) -> &'static str {
        "backup_overdue"
    }
    fn every(&self) -> Duration {
        CHECK_AGAIN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        if self.desk.standstill().await?.is_some() {
            self.rested = Some(Instant::now());
            return Ok(Vec::new());
        }
        let shelf = self.shelf.clone();
        let look = move || {
            let told = shelf.tells_backups()?;
            let copies = shelf.tells_copies().map(|since| (since, shelf.copied()));
            Some((told, shelf.backed_up(), copies, shelf.rehearsed()))
        };
        let note = tokio::task::spawn_blocking(look)
            .await
            .map_err(|_| Error::unavailable("The note of the last backup was not read."))?;
        let Some((told, last, copies, rehearsed)) = note else {
            return Ok(Vec::new());
        };
        // Without a backup so far, both the program and this server have to be there as long.
        let there = told.elapsed().unwrap_or(Duration::MAX);
        let waited = self.since.elapsed().min(there);
        let waited = chrono::Duration::from_std(waited).unwrap_or_default();
        let nights = Duration::from_secs(BACKUP_HOURS as u64 * 60 * 60);
        let ran = self.rested.is_none_or(|at| at.elapsed() > nights);
        let (now, last) = (Utc::now(), last.map(|at| at.utc()));
        let late = backup_problem(last, waited, now).filter(|_| ran);
        let copy_late = copies.and_then(|(since, copied)| {
            copy_problem(last?, copied.map(|at| at.utc()), since.into(), now)
        });
        let unproven = rehearsed.and_then(|known| unproven_problem(&known, now));
        Ok(late.into_iter().chain(copy_late).chain(unproven).collect())
    }
}
fn backup_problem(
    last: Option<DateTime<Utc>>,
    waited: chrono::Duration,
    now: DateTime<Utc>,
) -> Option<Problem> {
    // A note from the days to come was made with a wrong clock and says nothing.
    let last = last.filter(|&last| last - now < chrono::Duration::hours(3));
    let age = last.map_or(waited, |last| now - last);
    (age > chrono::Duration::hours(BACKUP_HOURS)).then(|| Problem {
        kind: ProblemKind::BackupOverdue,
        username: None,
        count: 1,
        at: last.map(Into::into),
        files: Vec::new(),
        said: None,
    })
}

/// Copying begins after the backup and can take an hour. Without a new backup there is nothing
/// to copy, which the other problem tells.
fn copy_problem(
    last: DateTime<Utc>,
    copied: Option<DateTime<Utc>>,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Problem> {
    let waits = copied.is_none_or(|copied| copied < last) && now - last > COPY_TAKES;
    let age = now - copied.unwrap_or(since);
    (waits && age > chrono::Duration::hours(BACKUP_HOURS)).then(|| Problem {
        kind: ProblemKind::BackupCopyOverdue,
        username: None,
        count: 1,
        at: copied.map(Into::into),
        files: Vec::new(),
        said: None,
    })
}

/// It is tried every thirty days, and each night until it works. Two weeks without an answer are
/// a computer that has no room for it or no Docker.
const UNPROVEN_DAYS: i64 = 45;
fn unproven_problem(known: &Rehearsal, now: DateTime<Utc>) -> Option<Problem> {
    let last = known.proven.as_ref().unwrap_or(&known.since).utc();
    let old = now - last > chrono::Duration::days(UNPROVEN_DAYS);
    (known.failed.is_some() || old).then(|| Problem {
        kind: ProblemKind::BackupUnproven,
        username: None,
        count: 1,
        at: known.proven.clone(),
        files: Vec::new(),
        said: None,
    })
}

pub(super) struct Skips(pub(super) RecentPosts);
#[async_trait]
impl Check for Skips {
    fn name(&self) -> &'static str {
        "skipped_posts"
    }
    fn every(&self) -> Duration {
        CHECK_OFTEN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let (skipped, opened) = self.0.skipped().await?;
        Ok(skips_problem(skipped, opened).into_iter().collect())
    }
}
pub(super) struct Library(pub(super) LibraryChecks);
#[async_trait]
impl Check for Library {
    fn name(&self) -> &'static str {
        "library_check"
    }
    fn every(&self) -> Duration {
        CHECK_SOON
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        self.0.problems().await
    }
}
/// Whether every computer came for the profiles that it has.
pub(super) struct Chosen(pub(super) ChosenRepository);
#[async_trait]
impl Check for Chosen {
    fn name(&self) -> &'static str {
        "chosen"
    }
    fn every(&self) -> Duration {
        CHECK_SOON
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let late = self.0.late().await?;
        let problem = |(count, since)| Problem {
            kind: ProblemKind::ChosenLate,
            username: None,
            count,
            at: Some(since),
            files: Vec::new(),
            said: None,
        };
        Ok(late.map(problem).into_iter().collect())
    }
}
/// Whether Instagram still gives the large photos.
pub(super) struct Sizes(pub(super) RecentPosts);
#[async_trait]
impl Check for Sizes {
    fn name(&self) -> &'static str {
        "small_photos"
    }
    fn every(&self) -> Duration {
        CHECK_AGAIN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let (small, new) = self.0.small().await?;
        Ok(sizes_problem(small, new).into_iter().collect())
    }
}
/// Many posts have small photos of their own, on some days more than half of the new ones, and those
/// stay as they are. When nearly all are small, it is Instagram or the app.
fn sizes_problem(small: u64, new: u64) -> Option<Problem> {
    (new >= SIZES_TELL && small * 10 >= new * 9).then_some(Problem {
        kind: ProblemKind::SmallPhotos,
        username: None,
        count: small,
        at: None,
        files: Vec::new(),
        said: None,
    })
}
pub(super) struct Damaged(pub(super) ArchiveChecks);
#[async_trait]
impl Check for Damaged {
    fn name(&self) -> &'static str {
        "damaged_photos"
    }
    fn every(&self) -> Duration {
        CHECK_AGAIN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        self.0.damaged().await
    }
}
/// A few posts are always closed or slow. Many at once have one cause.
fn skips_problem(skipped: u64, opened: u64) -> Option<Problem> {
    (skipped >= SKIPPED_IN_ONE_DAY && skipped * SKIPPED_ONE_OF >= opened).then_some(Problem {
        kind: ProblemKind::SkippedPosts,
        username: None,
        count: skipped,
        at: None,
        files: Vec::new(),
        said: None,
    })
}

/// Whether the archive answers, but so slowly that the photos pile up.
pub(super) struct Storing(pub(super) ProgressRepository);
/// A photo usually takes 1.3 seconds, and never took more than 2.4 in the first days of 2026-12.
/// The check of the whole archive reads beside it at night, so there is room for that.
const SLOW_PHOTO: Duration = Duration::from_secs(10);
/// Fewer photos than this in half an hour say nothing.
const STORING_TELLS: u64 = 5;
/// A database that needs so long for one question makes every photo slow by itself.
const SLOW_QUESTION: Duration = Duration::from_secs(1);
#[async_trait]
impl Check for Storing {
    fn name(&self) -> &'static str {
        "archive_slow"
    }
    fn every(&self) -> Duration {
        CHECK_OFTEN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let asked = Instant::now();
        let (count, took) = self.0.storing().await?;
        let problem = slow_problem(count, took).filter(|_| asked.elapsed() < SLOW_QUESTION);
        Ok(problem.into_iter().collect())
    }
}
fn slow_problem(count: u64, took: Duration) -> Option<Problem> {
    (count >= STORING_TELLS && took >= SLOW_PHOTO).then(|| Problem {
        kind: ProblemKind::ArchiveSlow,
        username: None,
        count: took.as_secs(),
        at: None,
        files: Vec::new(),
        said: None,
    })
}

/// Photos that wait although everything is there. After the archive was away or the server was
/// off, all of them are old and the queue only begins to move, and one that finds each photo
/// saved already saves nothing new. So the oldest one has to stay the same for an hour.
pub(super) struct Photos {
    pub(super) work: ProgressRepository,
    pub(super) oldest: Option<(DateTime<Utc>, Instant)>,
    pub(super) desk: Arc<dyn MaintenanceDesk>,
}
const STUCK_AFTER: Duration = Duration::from_secs(60 * 60);
fn stays(oldest: &mut Option<(DateTime<Utc>, Instant)>, now: Option<DateTime<Utc>>) -> bool {
    *oldest = now.map(|now| match *oldest {
        Some((before, since)) if before == now => (before, since),
        _ => (now, Instant::now()),
    });
    oldest.is_some_and(|(_, since)| since.elapsed() >= STUCK_AFTER)
}
#[async_trait]
impl Check for Photos {
    fn name(&self) -> &'static str {
        "work_stuck"
    }
    fn every(&self) -> Duration {
        CHECK_OFTEN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        // Nothing is stored while the owner lets all work stand still.
        let stuck = match self.desk.standstill().await? {
            Some(_) => None,
            None => self.work.stuck_photos().await?,
        };
        let stays = stays(&mut self.oldest, stuck.map(|(_, since)| since));
        Ok(stuck
            .filter(|_| stays)
            .map(|(count, since)| Problem {
                kind: ProblemKind::WorkStuck,
                username: None,
                count,
                at: Some(since.into()),
                files: Vec::new(),
                said: None,
            })
            .into_iter()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::disks::disk_problem, *};

    #[test]
    fn a_copy_is_late_only_when_there_is_a_newer_backup() {
        let now = Utc::now();
        let ago = |hours| now - chrono::Duration::hours(hours);
        let late = |last, copied: Option<i64>, since| {
            copy_problem(ago(last), copied.map(ago), ago(since), now).is_some()
        };
        assert!(!late(1, Some(1), 500) && !late(1, Some(25), 500));
        // One night without a copy says nothing yet, the second does.
        assert!(!late(5, Some(53), 500) && late(7, Some(55), 500));
        // One hour is for copying, and without a new backup there is nothing to copy.
        assert!(!late(1, Some(73), 500) && !late(60, Some(60), 500));
        assert!(!late(20, None, 45) && late(20, None, 69));
    }

    /// Answers these numbers of broken records one after the other.
    struct Answers(std::sync::Mutex<Vec<[u64; 2]>>);
    #[async_trait]
    impl RecordsReader for Answers {
        async fn check(&self) -> Result<RecordsCheck> {
            let broken = self.0.lock().unwrap().remove(0);
            Ok(RecordsCheck {
                checked_at: Utc::now().into(),
                broken: broken.iter().sum(),
                checks: ["one", "two"]
                    .into_iter()
                    .zip(broken)
                    .map(|(name, broken)| RecordPromise {
                        name: name.into(),
                        means: String::new(),
                        broken,
                        examples: Vec::new(),
                    })
                    .collect(),
            })
        }
    }
    #[tokio::test(start_paused = true)]
    async fn records_are_a_problem_only_when_they_stay_broken() {
        for (answers, told) in [
            (vec![[0, 0]], None),
            // The server took up what it had begun.
            (vec![[3, 0], [0, 0]], None),
            // Something else that is new gets its time as well, with the next look.
            (vec![[3, 0], [0, 5]], None),
            (vec![[3, 1], [2, 0]], Some(2)),
        ] {
            let mut check = Promises {
                records: Arc::new(Answers(std::sync::Mutex::new(answers.clone()))),
                settles: Duration::from_secs(600),
            };
            let found = check.find().await.unwrap();
            assert_eq!(found.first().map(|one| one.count), told, "{answers:?}");
        }
    }

    #[test]
    fn many_skipped_posts_at_once_are_a_problem() {
        for (skipped, opened, told) in [
            (0, 0, false),
            (9, 9, false),
            (10, 50, true),
            (10, 51, false),
            (300, 400, true),
        ] {
            assert_eq!(
                skips_problem(skipped, opened).is_some(),
                told,
                "{skipped} of {opened}"
            );
        }
    }
    #[test]
    fn an_archive_is_slow_when_most_photos_are() {
        for (count, seconds, told) in [
            (0, 0, None),
            (300, 2, None),
            // Also while something else keeps the archive busy.
            (300, 9, None),
            (4, 60, None),
            (5, 10, Some(10)),
            (300, 45, Some(45)),
        ] {
            let found = slow_problem(count, Duration::from_secs(seconds));
            assert_eq!(found.map(|found| found.count), told, "{count} in {seconds}");
        }
    }
    #[test]
    fn small_photos_are_a_problem_once_nearly_all_are_small() {
        for (small, new, told) in [
            (0, 0, false),
            (29, 29, false),
            // The day on which it happened, and usual ones.
            (131, 143, true),
            (53, 2146, false),
            (286, 1331, false),
            (16, 30, false),
            (89, 100, false),
            (90, 100, true),
        ] {
            assert_eq!(
                sizes_problem(small, new).is_some(),
                told,
                "{small} of {new}"
            );
        }
    }

    #[test]
    fn a_certificate_is_a_problem_in_its_last_two_weeks() {
        let now = Utc::now();
        let left = |days: i64| {
            let end = now + chrono::Duration::hours(days * 24 + 1);
            certificate_problem(end, now).map(|found| (found.kind, found.count))
        };
        let soon = |days| Some((ProblemKind::DatabaseCertificate, days));
        assert_eq!([left(400), left(14), left(13)], [None, None, soon(13)]);
        // Its last hour is not told as over yet, and what is over not as something to come.
        assert_eq!([left(1), left(0)], [soon(1), soon(1)]);
        assert_eq!(left(-3), Some((ProblemKind::DatabaseCertificateEnded, 0)));
    }

    #[test]
    fn a_database_that_takes_no_changes_says_why() {
        let told = |refusal| refusal_problem(refusal).map(|found| found.kind);
        assert_eq!(told(None), None);
        assert_eq!(told(Some(Refusal::Full)), Some(ProblemKind::DatabaseFull));
        assert_eq!(
            told(Some(Refusal::ReadOnly)),
            Some(ProblemKind::DatabaseReadOnly)
        );
    }

    #[test]
    fn a_backup_is_overdue_after_a_day_also_the_first_one() {
        let now = Utc::now();
        let hours = chrono::Duration::hours;
        let at = |last: Option<i64>, waited| {
            backup_problem(last.map(|ago| now - hours(ago)), hours(waited), now)
                .map(|found| found.at.is_some())
        };
        assert_eq!([at(Some(53), 90), at(Some(55), 0)], [None, Some(true)]);
        assert_eq!([at(None, 53), at(None, 55)], [None, Some(false)]);
        // The clock of the host was set back a little, or was wrong.
        assert_eq!([at(Some(-2), 90), at(Some(-50), 90)], [None, Some(false)]);
    }

    #[test]
    fn a_backup_that_could_not_be_restored_is_told_until_one_could() {
        let now = Utc::now();
        let ago = |days| (now - chrono::Duration::days(days)).into();
        let told = |since, proven: Option<i64>, failed: Option<i64>| {
            let known = Rehearsal {
                since: ago(since),
                proven: proven.map(ago),
                failed: failed.map(ago),
            };
            unproven_problem(&known, now).map(|problem| problem.at.is_some())
        };
        assert_eq!(told(1, None, None), None, "it could not be tried yet");
        assert_eq!(told(46, None, None), Some(false));
        assert_eq!(told(90, Some(44), None), None);
        assert_eq!(told(90, Some(46), None), Some(true));
        assert_eq!(told(90, Some(31), Some(1)), Some(true));
        assert_eq!(told(1, None, Some(1)), Some(false));
    }

    #[test]
    fn a_disk_is_full_before_nothing_is_left() {
        let left = |rooms: &[(u64, u64)]| {
            disk_problem(
                ProblemKind::ServerDiskFull,
                rooms
                    .iter()
                    .map(|&(all, free)| (all * GIGABYTE, free * GIGABYTE)),
            )
            .map(|found| found.count)
        };
        assert_eq!([left(&[(900, 10)]), left(&[(900, 9)])], [None, Some(9)]);
        assert_eq!(
            [left(&[(50, 6)]), left(&[(50, 4), (900, 7)])],
            [None, Some(4)]
        );
        assert_eq!([left(&[]), left(&[(900, 0)])], [None, Some(0)]);
    }

    #[tokio::test(start_paused = true)]
    async fn no_backup_is_missed_while_all_work_stands_still_or_on_the_nights_after() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(folder.path());
        let desk = Arc::new(crate::base::updates::Desk(false.into()));
        let mut check = Backups {
            shelf: shelf.clone(),
            since: Instant::now(),
            rested: None,
            desk: desk.clone(),
        };
        let mut after = async |hours: u64, still: bool| {
            desk.0.store(still, std::sync::atomic::Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(hours * 60 * 60)).await;
            check.find().await.unwrap().len()
        };
        assert_eq!(after(90, false).await, 0, "the program there tells nothing");
        shelf.prepare().unwrap();
        assert_eq!(after(1, false).await, 0, "it does from now on");
        let note = std::fs::File::options()
            .write(true)
            .open(folder.path().join("shared/backed-up"));
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(900 * 60 * 60);
        note.unwrap().set_modified(long_ago).unwrap();
        assert_eq!(
            after(1, false).await,
            1,
            "and there was none for two nights"
        );
        assert_eq!([after(50, true).await, after(53, false).await], [0, 0]);
        assert_eq!(after(2, false).await, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_queue_is_stuck_when_its_oldest_photo_stays_for_an_hour() {
        let (one, two) = (Utc::now(), Utc::now() + chrono::Duration::minutes(1));
        let mut oldest = None;
        let mut after = async |minutes: u64, now| {
            tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
            stays(&mut oldest, now)
        };
        assert!(!after(0, Some(one)).await, "the server just started");
        assert!(!after(50, Some(one)).await);
        assert!(!after(20, Some(two)).await, "the queue moved");
        assert!(after(60, Some(two)).await);
        assert!(!after(10, None).await);
        assert!(!after(10, Some(two)).await, "the archive was away");
    }
}
