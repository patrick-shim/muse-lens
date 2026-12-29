//! Ignored, explicitly socket-gated. The check of the whole archive with a real folder and a
//! real database, both disposable.
use muselens_core::{
    archive::library_check::ArchiveCheckDesk,
    contracts::{
        archive_check::{
            ArchiveCheck, CheckKind, CheckReport, CheckSchedule, FileChangeKind, FileProblemKind,
        },
        web::ProblemKind,
    },
    services::web_views::MaintenanceDesk,
};
use muselens_media::{
    library::{chores::Chore, library_check::LibraryCheck, library_runs::LibraryRuns},
    storage::FilesystemArchive,
};
use muselens_postgres::{
    archive::library_checks::LibraryChecks, base::maintenance::MaintenanceRepository,
};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{collections::BTreeMap, fs, path::PathBuf, time::Duration};
use uuid::Uuid;

#[path = "library_check/another_chore.rs"]
mod another_chore;

const ROOT: &str = "compact_fixture";

/// A picture that no other number has.
fn picture(number: u32) -> Vec<u8> {
    let [_, r, g, b] = number.to_be_bytes();
    let image = image::RgbImage::from_pixel(3, 2, image::Rgb([r, g, b]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

struct Rig {
    pool: PgPool,
    folder: tempfile::TempDir,
    files: FilesystemArchive,
    worker: Uuid,
    runs: LibraryRuns,
    tasks: LibraryChecks,
}
impl Rig {
    async fn new() -> Self {
        let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
            .expect("Explicit disposable socket is required for this ignored test");
        let options = PgConnectOptions::new()
            .socket(&socket)
            .port(5432)
            .username("muselens_runtime")
            .database("muselens_review")
            .ssl_mode(PgSslMode::Disable);
        let pool = PgPoolOptions::new()
            .max_connections(3)
            .connect_with(options)
            .await
            .expect("Connect explicit fixture socket");
        let folder = tempfile::tempdir().unwrap();
        // The files of the suites before this one are gone.
        sqlx::query("UPDATE library.photo_locations SET state='missing' WHERE storage_location_key=$1 AND state IN ('retained','conflicting','trashed')")
            .bind(ROOT).execute(&pool).await.unwrap();
        let archive: Uuid = sqlx::query_scalar("UPDATE library.storage_roots SET archive_uuid=coalesce(archive_uuid,gen_random_uuid()),enabled=true,
              verification_status='healthy' WHERE location_key=$1 RETURNING archive_uuid")
            .bind(ROOT).fetch_one(&pool).await.unwrap();
        fs::write(
            folder.path().join(".instagram-archive-id"),
            archive.to_string(),
        )
        .unwrap();
        sqlx::query("INSERT INTO library.profiles(username,download_folder_name,created_at,updated_at) VALUES('demo_library','솔','x','x')")
            .execute(&pool).await.unwrap();
        let worker = sqlx::query_scalar("INSERT INTO library.clients(kind,name,created_at) VALUES('worker','library',now()) RETURNING id")
            .fetch_one(&pool).await.unwrap();
        let files = FilesystemArchive {
            staging_root: "/nonexistent".into(),
            archive_root: folder.path().into(),
            archive_uuid: archive,
            require_mount: false,
        };
        Self {
            runs: LibraryRuns::new(pool.clone(), files.clone())
                .with(|check| check.settled_for(Duration::ZERO)),
            tasks: LibraryChecks::new(pool.clone()),
            pool,
            folder,
            files,
            worker,
        }
    }
    fn at(&self, path: &str) -> PathBuf {
        let path = self.folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }
    fn write(&self, path: &str, number: u32) {
        fs::write(self.at(path), picture(number)).unwrap();
    }
    /// Another picture in the same file, a minute later: times are compared by the second.
    fn edit(&self, path: &str, number: u32) {
        self.write(path, number);
        let file = fs::File::options().write(true).open(self.at(path)).unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        file.set_modified(later).unwrap();
    }
    fn remove(&self, path: &str) {
        fs::remove_file(self.at(path)).unwrap();
    }
    async fn status(&self) -> ArchiveCheck {
        self.tasks.status().await.unwrap()
    }
    async fn check(&self, kind: CheckKind) -> CheckReport {
        self.tasks.run(kind, "owner").await.unwrap();
        assert!(self.runs.run(self.worker).await.unwrap());
        assert!(!self.runs.run(self.worker).await.unwrap());
        let status = self.status().await;
        assert_eq!(status.running, None);
        let ended = if kind == CheckKind::Preview {
            status.preview
        } else {
            status.last
        };
        let ended = ended.unwrap();
        assert_eq!((ended.kind, ended.asked, ended.failed), (kind, true, None));
        ended.report.unwrap()
    }
    async fn quick(&self) -> CheckReport {
        self.check(CheckKind::Quick).await
    }
    /// Every place by its path.
    async fn library(&self) -> BTreeMap<String, (String, bool, bool)> {
        let rows: Vec<(String, String, bool, bool)> = sqlx::query_as(
            "SELECT relative_path,state,absent_at IS NOT NULL,asked_at IS NOT NULL FROM library.photo_locations
             WHERE storage_location_key=$1 AND state IN ('retained','conflicting','trashed') ORDER BY id")
            .bind(ROOT).fetch_all(&self.pool).await.unwrap();
        rows.into_iter()
            .map(|(path, state, absent, asked)| (path, (state, absent, asked)))
            .collect()
    }
    /// The files on the NAS, which no check may ever change.
    fn nas(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(folder: PathBuf, all: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(path, all)
                } else {
                    all.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(self.folder.path().into(), &mut all);
        all
    }
}
fn numbers(report: &CheckReport) -> [u64; 5] {
    [
        report.added,
        report.moved,
        report.edited,
        report.missing,
        report.unseen,
    ]
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_library_follows_the_nas() {
    let rig = Rig::new().await;
    for number in 0..130 {
        rig.write(&format!("many/{number:03}.png"), number);
    }
    for number in 0..3 {
        rig.write(&format!("솔/{number}.png"), 200 + number);
    }
    fs::write(rig.at("many/notes.txt"), "no photo").unwrap();
    rig.write("many/@eaDir/000.png", 0);

    a_new_library_is_registered(&rig).await;
    changes_of_the_owner_are_followed(&rig).await;
    a_preview_writes_nothing(&rig).await;
    a_deleted_folder_waits_for_the_owner(&rig).await;
    every_file_is_read_again(&rig).await;
    the_trash_is_followed(&rig).await;
    an_archive_that_is_away_changes_nothing(&rig).await;
    runs_come_by_themselves_only_when_wanted(&rig).await;
    another_chore::works_beside_the_check(&rig).await;
}

async fn a_new_library_is_registered(rig: &Rig) {
    let nas = rig.nas();
    // Nothing was registered before, so that nothing can be missing.
    let report = rig.quick().await;
    assert_eq!((report.files, report.agrees), (133, Some(true)));
    assert_eq!(numbers(&report), [133, 0, 0, 0, 0]);
    assert_eq!(rig.library().await.len(), 133);
    let report = rig.quick().await;
    assert_eq!(
        (report.files, report.agrees, numbers(&report)),
        (133, Some(true), [0; 5])
    );
    assert!(report.changes.is_empty() && report.problems.is_empty());
    assert_eq!(rig.nas(), nas);
}

async fn changes_of_the_owner_are_followed(rig: &Rig) {
    fs::rename(rig.at("many/000.png"), rig.at("다른 폴더/새 이름.png")).unwrap();
    rig.edit("many/001.png", 1001);
    rig.write("many/new.png", 1002);
    fs::write(rig.at("many/broken.png"), "no picture").unwrap();
    rig.remove("many/002.png");
    let nas = rig.nas();
    let report = rig.quick().await;
    assert_eq!(numbers(&report), [1, 1, 1, 0, 1]);
    assert_eq!(report.agrees, Some(true));
    let moved = report
        .changes
        .iter()
        .find(|change| change.kind == FileChangeKind::Moved)
        .unwrap();
    assert_eq!(
        (moved.path.as_str(), moved.from.as_deref()),
        ("다른 폴더/새 이름.png", Some("many/000.png"))
    );
    let problems: Vec<_> = report
        .problems
        .iter()
        .map(|problem| (problem.kind, problem.path.as_str()))
        .collect();
    assert_eq!(problems, [(FileProblemKind::Unusable, "many/broken.png")]);
    // One listing is not enough to call it deleted.
    assert_eq!(
        rig.library().await["many/002.png"],
        ("retained".into(), true, false)
    );
    let report = rig.quick().await;
    assert_eq!(numbers(&report), [0, 0, 0, 1, 0]);
    let library = rig.library().await;
    assert!(!library.contains_key("many/002.png") && library.contains_key("다른 폴더/새 이름.png"));
    assert_eq!(rig.nas(), nas);
    rig.remove("many/broken.png");
}

async fn a_preview_writes_nothing(rig: &Rig) {
    rig.write("many/later.png", 1003);
    let before = rig.library().await;
    let report = rig.check(CheckKind::Preview).await;
    assert_eq!((numbers(&report), report.agrees), ([1, 0, 0, 0, 0], None));
    assert_eq!(rig.library().await, before);
    rig.quick().await;
    assert_eq!(rig.library().await.len(), before.len() + 1);
    // What was only looked at is not shown beside what was done after it.
    assert_eq!(rig.status().await.preview, None);
}

async fn a_deleted_folder_waits_for_the_owner(rig: &Rig) {
    for number in 0..3 {
        rig.remove(&format!("솔/{number}.png"));
    }
    let report = rig.quick().await;
    assert_eq!(numbers(&report), [0, 0, 0, 0, 3]);
    assert_eq!(rig.status().await.question, None);
    assert!(rig.library().await["솔/1.png"].2);
    let report = rig.quick().await;
    assert_eq!((numbers(&report), report.agrees), ([0; 5], Some(true)));
    let question = rig.status().await.question.unwrap();
    assert_eq!(
        (question.files, question.folders),
        (3, vec!["솔".to_owned()])
    );
    assert_eq!(question.paths, ["솔/0.png", "솔/1.png", "솔/2.png"]);
    let problems = rig.tasks.problems().await.unwrap();
    assert_eq!((problems.len(), problems[0].count), (1, 3));

    // One comes back. The reason is gone, but the others still wait.
    rig.write("솔/0.png", 200);
    rig.quick().await;
    let question = rig.status().await.question.unwrap();
    assert_eq!((question.files, question.folders.len()), (2, 0));
    assert_eq!(
        rig.library().await["솔/0.png"],
        ("retained".into(), false, false)
    );

    let other = muselens_core::contracts::Timestamp::parse("2026-01-01T00:00:00Z").unwrap();
    let error = rig.tasks.answer(&other, true, "owner").await.unwrap_err();
    assert_eq!(error.code, "another_question");
    rig.tasks
        .answer(&question.until, false, "owner")
        .await
        .unwrap();
    assert!(rig.tasks.problems().await.unwrap().is_empty());
    assert_eq!(numbers(&rig.quick().await), [0; 5]);
    assert!(rig.status().await.question.unwrap().declined);

    rig.tasks
        .answer(&question.until, true, "owner")
        .await
        .unwrap();
    let status = rig.status().await;
    assert!(status.question.is_none() && status.running.is_some());
    assert!(rig.runs.run(rig.worker).await.unwrap());
    assert_eq!(
        numbers(&rig.status().await.last.unwrap().report.unwrap()),
        [0, 0, 0, 2, 0]
    );
    assert!(!rig.library().await.contains_key("솔/1.png"));
}

async fn every_file_is_read_again(rig: &Rig) {
    // The disk lost some bits. The size and the time are those of before.
    let path = rig.at("many/010.png");
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    let good = std::mem::replace(&mut bytes, picture(10));
    fs::write(&path, &good).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert!(rig.quick().await.problems.is_empty());

    // The full one gives way as soon as the owner wants something else.
    rig.tasks.run(CheckKind::Full, "owner").await.unwrap();
    let claim = rig
        .tasks
        .claim(rig.worker, rig.files.archive_uuid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claim.mode, "full");
    assert!(
        rig.tasks
            .claim(rig.worker, rig.files.archive_uuid)
            .await
            .unwrap()
            .is_none()
    );
    rig.tasks.run(CheckKind::Quick, "owner").await.unwrap();
    let check = LibraryCheck::new(rig.pool.clone(), rig.files.clone()).settled_for(Duration::ZERO);
    let claim = claim.into();
    let ended = check.run(&claim).await;
    assert!(rig.tasks.finish(&claim, &ended).await.unwrap());
    assert!(rig.status().await.full.finished_at.is_none());
    for kind in [CheckKind::Quick, CheckKind::Full] {
        assert!(rig.runs.run(rig.worker).await.unwrap());
        assert_eq!(rig.status().await.last.unwrap().kind, kind);
    }
    let status = rig.status().await;
    assert!(status.running.is_none() && status.full.finished_at.is_some());
    let report = status.last.unwrap().report.unwrap();
    assert_eq!(
        (report.problems[0].kind, report.problems[0].path.as_str()),
        (FileProblemKind::Damaged, "many/010.png")
    );
    assert_eq!(rig.tasks.problems().await.unwrap().len(), 1);

    // It stays in the list until the owner puts a good file there.
    assert_eq!(rig.quick().await.problem_count, 1);
    rig.edit("many/010.png", 10);
    assert_eq!(rig.quick().await.problem_count, 0);

    // One that was not finished goes on where it was: the first files are not read again.
    fs::write(&path, &good).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    sqlx::query("UPDATE library.photo_locations SET observed_mtime_ns=$1 WHERE storage_location_key=$2 AND relative_path='many/010.png' AND state='retained'")
        .bind(time.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64).bind(ROOT).execute(&rig.pool).await.unwrap();
    sqlx::query("UPDATE library.processing_tasks SET result=jsonb_set(result,'{reread}','{\"after\":\"many/100.png\",\"done\":100,\"of\":131,\"finished\":false}')
        WHERE kind='archive_scan' AND job_id IS NULL AND details->>'kind'='full'").execute(&rig.pool).await.unwrap();
    assert_eq!(rig.status().await.full.done, 100);
    assert_eq!(rig.check(CheckKind::Full).await.problem_count, 0);
    assert_eq!(rig.check(CheckKind::Full).await.problem_count, 1);
    rig.edit("many/010.png", 10);
    rig.quick().await;
}

async fn the_trash_is_followed(rig: &Rig) {
    let place: i64 = sqlx::query_scalar("UPDATE library.photo_locations SET state='trashed' WHERE storage_location_key=$1 AND relative_path='many/020.png' RETURNING id")
        .bind(ROOT).fetch_one(&rig.pool).await.unwrap();
    let kept = format!(".muselens-trash/{place}");
    fs::rename(rig.at("many/020.png"), rig.at(&kept)).unwrap();
    for _ in 0..2 {
        let report = rig.quick().await;
        assert_eq!((numbers(&report), report.agrees), ([0; 5], Some(true)));
    }
    // The owner empties it on the NAS. Nothing is missing because of that.
    rig.remove(&kept);
    for _ in 0..2 {
        assert_eq!(numbers(&rig.quick().await), [0; 5]);
    }
    assert!(!rig.library().await.contains_key("many/020.png"));
}

async fn an_archive_that_is_away_changes_nothing(rig: &Rig) {
    let before = rig.library().await;
    let sentinel = rig.at(".instagram-archive-id");
    fs::rename(&sentinel, rig.at("away")).unwrap();
    rig.tasks.run(CheckKind::Quick, "owner").await.unwrap();
    assert!(rig.runs.run(rig.worker).await.unwrap());
    let last = rig.status().await.last.unwrap();
    assert!(last.failed.is_some() && last.report.is_none());
    let failing = async || {
        let problems = rig.tasks.problems().await.unwrap();
        let mut failing = problems
            .iter()
            .filter(|one| one.kind == ProblemKind::ArchiveCheckFailed);
        failing.next().map(|one| one.count)
    };
    // The owner hears of it from the second time on, until one is done. A preview counts for nothing.
    assert_eq!(failing().await, None);
    for kind in [CheckKind::Preview, CheckKind::Quick] {
        rig.tasks.run(kind, "owner").await.unwrap();
        assert!(rig.runs.run(rig.worker).await.unwrap());
    }
    assert_eq!(failing().await, Some(2));
    fs::rename(rig.at("away"), &sentinel).unwrap();
    rig.check(CheckKind::Preview).await;
    assert_eq!(failing().await, Some(2));
    rig.quick().await;
    assert_eq!(failing().await, None);
    assert_eq!(rig.library().await, before);
    assert_eq!(numbers(&rig.quick().await), [0; 5]);

    // All work stands still, and the wish of the owner waits.
    let desk = MaintenanceRepository::new(rig.pool.clone());
    desk.stop("owner").await.unwrap();
    rig.tasks.run(CheckKind::Quick, "owner").await.unwrap();
    assert!(!rig.runs.run(rig.worker).await.unwrap());
    desk.start("owner").await.unwrap();
    desk.over().await.unwrap();
    assert!(rig.runs.run(rig.worker).await.unwrap());

    // The program stops in the middle again and again.
    rig.tasks.run(CheckKind::Quick, "owner").await.unwrap();
    for _ in 0..5 {
        assert!(
            rig.tasks
                .claim(rig.worker, rig.files.archive_uuid)
                .await
                .unwrap()
                .is_some()
        );
        sqlx::query("UPDATE library.processing_tasks SET lease_expires_at=clock_timestamp()-interval '1 second' WHERE kind='archive_scan' AND state='processing'").execute(&rig.pool).await.unwrap();
    }
    assert!(!rig.runs.run(rig.worker).await.unwrap());
    assert_eq!(
        rig.status().await.last.unwrap().failed.as_deref(),
        Some("check_interrupted")
    );
}

async fn runs_come_by_themselves_only_when_wanted(rig: &Rig) {
    let next_week = chrono::Utc::now() + chrono::Duration::days(7);
    rig.tasks.plan(next_week).await.unwrap();
    assert_eq!(rig.status().await.running, None);
    let wrong = CheckSchedule {
        on: true,
        every_hours: 5,
        full_at: 0,
    };
    assert!(rig.tasks.schedule(wrong, "owner").await.is_err());
    let schedule = CheckSchedule {
        every_hours: 6,
        ..wrong
    };
    rig.tasks.schedule(schedule, "owner").await.unwrap();
    rig.tasks.plan(chrono::Utc::now()).await.unwrap();
    let status = rig.status().await;
    assert!(status.running.is_none() && status.next_full.is_some());
    // After a week without the server, one run is made up for.
    for _ in 0..2 {
        rig.tasks.plan(next_week).await.unwrap();
    }
    assert_eq!(rig.status().await.running.unwrap().kind, CheckKind::Full);
    assert!(rig.runs.run(rig.worker).await.unwrap());
    let last = rig.status().await.last.unwrap();
    assert!(!last.asked && last.report.unwrap().agrees == Some(true));
    assert!(!rig.runs.run(rig.worker).await.unwrap());
}
