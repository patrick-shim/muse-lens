//! The archive writer is stopped at every call, with the owner acting at every call. No
//! file may be lost, nothing may stay in the working folder, and no call may replace one.
#[path = "mover_support/mod.rs"]
mod support;
use muselens_media::{
    mover::{ArchiveFiles, Checked, Expected, FilePath, Folder, Linked, Outcome, Problem, Slot},
    storage::FilesystemArchive,
};
use std::{
    fs::Permissions,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use support::*;
use tempfile::TempDir;
use uuid::Uuid;

const OLD: &str = "a/IMG_1.jpg";
const NEW: &str = "a/2026-02-22_a_Code_07.jpg";
const ELSEWHERE: &str = "b/moved.jpg";

fn scenario(from: &'static str, to: &'static str) -> Scenario {
    Scenario {
        from,
        to,
        files: vec![],
        needs_other_copy: false,
        for_good: false,
    }
}
fn scenarios() -> Vec<Scenario> {
    vec![
        scenario(OLD, NEW),
        // Only the case changes.
        scenario("a/IMG_1.JPG", "a/img_1.jpg"),
        Scenario {
            files: vec![("b/copy.jpg", PHOTO)],
            needs_other_copy: true,
            ..scenario(OLD, ".muselens-trash/7")
        },
        scenario(".muselens-trash/7", "사진/복원.jpg"),
        // The name is taken, also in another case, or by an equal copy.
        Scenario {
            files: vec![(NEW, "another file")],
            ..scenario(OLD, NEW)
        },
        Scenario {
            files: vec![("a/2026-02-22_A_code_07.JPG", "another file")],
            ..scenario(OLD, NEW)
        },
        Scenario {
            files: vec![(NEW, PHOTO)],
            ..scenario(OLD, NEW)
        },
        // For good, while an equal copy stays.
        Scenario {
            files: vec![("b/copy.jpg", PHOTO)],
            for_good: true,
            ..scenario(".muselens-trash/7", ".muselens-trash/7")
        },
    ]
}
fn acts(scenario: &Scenario) -> Vec<Act> {
    let places = [scenario.from, scenario.to, ELSEWHERE].map(path);
    let mut acts = vec![Act::Register(places[1].clone()), Act::Claimed];
    for (i, at) in places.iter().enumerate() {
        acts.extend([Act::Delete(at.clone()), Act::Put(at.clone())]);
        acts.push(Act::Overwrite(at.clone()));
        if i < 2 {
            acts.extend([Act::PutForeign(at.clone()), Act::Damage(at.clone())]);
        }
        for (j, to) in places.iter().enumerate() {
            if i != j {
                acts.push(Act::Move(at.clone(), to.clone()));
            }
        }
    }
    acts
}
const FAULTS: [Fault; 7] = [
    Fault::Fail,
    Fault::Lost,
    Fault::CrashBefore,
    Fault::CrashAfter,
    Fault::Late(2),
    Fault::Late(12),
    Fault::Late(1000),
];
fn events(scenario: &Scenario) -> Vec<Event> {
    acts(scenario)
        .into_iter()
        .map(Event::Owner)
        .chain(FAULTS.into_iter().map(Event::Fault))
        .collect()
}
#[track_caller]
fn history<D: Disk>(disk: D, scenario: &Scenario, events: Vec<(usize, Event)>) -> Rig<D> {
    let rig = Rig::new(disk, scenario, events.clone());
    if let Err(problem) = rig.settle().and_then(|_| rig.verify()) {
        panic!("{problem}\n{scenario:?}\n{events:?}\n{:?}", rig.listing());
    }
    rig
}
/// Runs numbered jobs on all processors.
fn parallel(jobs: usize, run: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(2, usize::from) {
            scope.spawn(|| {
                loop {
                    let job = next.fetch_add(1, Ordering::Relaxed);
                    if job >= jobs {
                        break;
                    }
                    run(job);
                }
            });
        }
    });
}
fn calls(scenario: &Scenario) -> usize {
    history(Memory::default(), scenario, vec![]).calls()
}

/// Without the quiet runs after the move.
fn calls_of_one_run(scenario: &Scenario) -> usize {
    let rig = Rig::new(Memory::default(), scenario, vec![]);
    assert_eq!(rig.run_once().unwrap(), Outcome::Done(OPERATION));
    rig.calls()
}

#[test]
fn every_kind_of_move_ends_where_it_should() {
    for (scenario, problem, place) in scenarios()
        .iter()
        .zip([
            (None, NEW),
            (None, "a/img_1.jpg"),
            (None, ".muselens-trash/7"),
            (None, "사진/복원.jpg"),
            (Some("name_taken"), OLD),
            (Some("name_taken"), OLD),
            (Some("name_taken"), OLD),
            (None, ".muselens-trash/7"),
        ])
        .map(|(s, (problem, place))| (s, problem, place))
    {
        let memory = history(Memory::default(), scenario, vec![]);
        let real = history(Real::new(), scenario, vec![]);
        assert_eq!(
            (memory.problem().as_deref(), memory.place().as_str()),
            (problem, place)
        );
        assert_eq!(
            (real.problem().as_deref(), real.place().as_str()),
            (problem, place)
        );
        assert_eq!(memory.listing(), real.listing());
    }
}
/// Everything that can happen once, at every call, and every pair.
#[test]
fn any_two_events_at_any_two_calls_lose_nothing() {
    every_pair(&scenarios()[0]);
}
#[test]
fn any_two_events_while_a_file_is_deleted_take_no_other_one() {
    every_pair(scenarios().last().unwrap());
}
fn every_pair(main: &Scenario) {
    let (events, last) = (events(main), calls(main) + 12);
    let count = AtomicUsize::new(0);
    parallel(last * events.len(), |job| {
        let first = (1 + job / events.len(), events[job % events.len()].clone());
        let alone = history(Memory::default(), main, vec![first.clone()]);
        if matches!(first.1, Event::Owner(_)) && !alone.owner_changed_something() {
            // There was nothing under that name then. The second event was alone, too.
            return;
        }
        for at in first.0..=last {
            for second in &events {
                // Two faults without the owner are among the random histories.
                if matches!((&first.1, second), (Event::Fault(_), Event::Fault(_))) {
                    continue;
                }
                history(
                    Memory::default(),
                    main,
                    vec![first.clone(), (at, second.clone())],
                );
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    println!("{} histories of two events", count.into_inner());
}
struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
}
fn random_history(seed: usize, most: usize) -> (Scenario, Vec<(usize, Event)>) {
    let mut random = Random((seed as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut scenarios = scenarios();
    let scenario = scenarios.swap_remove(random.below(scenarios.len()));
    let events = events(&scenario);
    let mut planned: Vec<_> = (0..1 + random.below(most))
        .map(|_| {
            (
                1 + random.below(60),
                events[random.below(events.len())].clone(),
            )
        })
        .collect();
    planned.sort_by_key(|(at, _)| *at);
    (scenario, planned)
}
#[test]
fn up_to_six_events_in_every_kind_of_move_lose_nothing() {
    parallel(100_000, |seed| {
        let (scenario, events) = random_history(seed, 6);
        history(Memory::default(), &scenario, events);
    });
}

/// The real file operations on a local disk.
struct Real {
    root: TempDir,
    archive: FilesystemArchive,
}
impl Real {
    fn new() -> Self {
        let shared = std::path::Path::new("/dev/shm");
        Self::inside(TempDir::new_in(shared).unwrap_or_else(|_| TempDir::new().unwrap()))
    }
    fn inside(root: TempDir) -> Self {
        std::fs::write(
            root.path().join(".instagram-archive-id"),
            ARCHIVE.to_string(),
        )
        .unwrap();
        let archive = FilesystemArchive {
            staging_root: PathBuf::from("/nonexistent"),
            archive_root: root.path().into(),
            archive_uuid: ARCHIVE,
            require_mount: false,
        };
        Self { root, archive }
    }
    fn at(&self, at: &FilePath) -> PathBuf {
        self.root.path().join(&at.folder).join(&at.name)
    }
}
impl Disk for Real {
    fn put(&self, at: &FilePath, content: &str) -> u64 {
        std::fs::create_dir_all(self.at(at).parent().unwrap()).unwrap();
        std::fs::write(self.at(at), content).unwrap();
        std::fs::metadata(self.at(at)).unwrap().ino()
    }
    /// A folder, because one account cannot make a file of another one.
    fn put_foreign(&self, at: &FilePath, content: &str) -> u64 {
        std::fs::create_dir_all(self.at(at)).unwrap();
        let inside = self.at(at).join("inside.jpg");
        std::fs::write(&inside, content).unwrap();
        std::fs::metadata(inside).unwrap().ino()
    }
    /// Neither is possible here for every account.
    fn give_away(&self, _: &FilePath) {}
    fn damage(&self, _: &FilePath) {}
    fn blocked(&self, at: &FilePath) -> bool {
        self.at(at).is_dir()
    }
    fn overwrite(&self, at: &FilePath, content: &str) {
        std::fs::write(self.at(at), content).unwrap();
    }
    fn delete(&self, at: &FilePath) {
        std::fs::remove_file(self.at(at)).unwrap();
    }
    fn rename(&self, from: &FilePath, to: &FilePath) {
        std::fs::create_dir_all(self.at(to).parent().unwrap()).unwrap();
        std::fs::rename(self.at(from), self.at(to)).unwrap();
    }
    fn all(&self) -> Vec<(FilePath, u64, String)> {
        let mut found = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(self.root.path().join(&folder)).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                let at = FilePath {
                    folder: folder.clone(),
                    name,
                };
                if entry.file_type().unwrap().is_dir() {
                    folders.push(if folder.is_empty() {
                        at.name
                    } else {
                        format!("{folder}/{}", at.name)
                    });
                } else if at.name != ".instagram-archive-id" {
                    let content = std::fs::read_to_string(entry.path()).unwrap();
                    found.push((at, entry.metadata().unwrap().ino(), content));
                }
            }
        }
        found
    }
}
impl ArchiveFiles for Real {
    fn archive(&self) -> Uuid {
        self.archive.archive()
    }
    fn names(&self, folder: &str) -> muselens_core::Result<Folder> {
        self.archive.names(folder)
    }
    fn check(&self, at: &FilePath, expected: &Expected) -> muselens_core::Result<Option<Checked>> {
        self.archive.check(at, expected)
    }
    fn take(&self, from: &FilePath, slot: &Slot) -> muselens_core::Result<bool> {
        self.archive.take(from, slot)
    }
    fn link(&self, from: &FilePath, to: &FilePath) -> muselens_core::Result<Linked> {
        self.archive.link(from, to)
    }
    fn drop_slot(&self, slot: &Slot) -> muselens_core::Result<()> {
        self.archive.drop_slot(slot)
    }
    fn set_aside(&self, slot: &Slot, to: &FilePath) -> muselens_core::Result<Linked> {
        self.archive.set_aside(slot, to)
    }
    fn unpack(&self, slot: &Slot) -> muselens_core::Result<()> {
        self.archive.unpack(slot)
    }
}
#[test]
fn real_files_survive_every_single_event_and_many_random_ones() {
    let main = &scenarios()[0];
    let (events, last) = (events(main), calls(main) + 1);
    parallel(last * events.len(), |job| {
        let event = (1 + job / events.len(), events[job % events.len()].clone());
        history(Real::new(), main, vec![event]);
    });
    parallel(3_000, |seed| {
        let (scenario, events) = random_history(1_000_000 + seed, 4);
        history(Real::new(), &scenario, events);
    });
}

fn put(at: &str) -> Event {
    Event::Owner(Act::Put(path(at)))
}
#[test]
fn when_both_names_are_taken_the_photo_stays_beside_the_old_one() {
    let main = &scenarios()[0];
    let beside = "a/IMG_1-2.jpg";
    let found = (1..=calls(main))
        .filter(|at| {
            let rig = history(
                Memory::default(),
                main,
                vec![(*at, put(OLD)), (*at, put(NEW))],
            );
            rig.place() == beside && rig.problem().as_deref() == Some("name_taken")
        })
        .count();
    assert!(found > 0);
}
#[test]
fn a_name_that_the_database_gave_away_is_left_again() {
    let main = &scenarios()[0];
    let register = Event::Owner(Act::Register(path(NEW)));
    for at in 1..=calls_of_one_run(main) {
        let rig = history(Memory::default(), main, vec![(at, register.clone())]);
        assert_eq!(rig.problem().as_deref(), Some("name_taken"), "{at}");
        assert_eq!(rig.place(), OLD);
    }
}
#[test]
fn a_folder_that_refuses_the_file_does_not_keep_it() {
    let trash = &scenario(OLD, ".muselens-trash/7");
    let disk = Memory::default();
    disk.refuse_links_to(".muselens-trash");
    let rig = history(disk, trash, vec![]);
    assert_eq!(
        (rig.problem().as_deref(), rig.place().as_str()),
        (Some("not_allowed"), OLD)
    );
    // The way back is closed as well: the top of the archive takes it.
    let mut top = 0;
    for at in 1..=calls(trash) {
        let disk = Memory::default();
        disk.refuse_links_to("a");
        let rig = history(disk, trash, vec![(at, put(".muselens-trash/7"))]);
        top += usize::from(rig.place() == "IMG_1.jpg");
    }
    assert!(top > 0);
    // Without a second name for the file nothing is touched at all.
    let disk = Memory::default();
    disk.refuse_links_to(".muselens-work");
    let rig = history(disk, trash, vec![]);
    assert_eq!(
        (rig.problem().as_deref(), rig.place().as_str()),
        (Some("not_allowed"), OLD)
    );
}
#[test]
fn the_last_copy_goes_to_the_trash_only_when_the_owner_knows() {
    let with = scenarios()[2].clone();
    for files in [vec![], vec![("b/copy.jpg", "edited meanwhile")]] {
        let alone = Scenario {
            files,
            ..with.clone()
        };
        for rig in [
            history(Memory::default(), &alone, vec![]).problem(),
            history(Real::new(), &alone, vec![]).problem(),
        ] {
            assert_eq!(rig.as_deref(), Some("last_copy"));
        }
        let told = Scenario {
            needs_other_copy: false,
            ..alone
        };
        assert_eq!(
            history(Real::new(), &told, vec![]).place(),
            ".muselens-trash/7"
        );
    }
}
#[test]
fn a_claim_that_was_lost_touches_nothing_more() {
    let main = &scenarios()[0];
    for at in 2..=calls_of_one_run(main) {
        let rig = Rig::new(
            Memory::default(),
            main,
            vec![(at, Event::Owner(Act::Claimed))],
        );
        let outcome = rig.run_once().unwrap();
        assert!(matches!(outcome, Outcome::Lost(_)), "{at} {outcome:?}");
        rig.settle().and_then(|_| rig.verify()).unwrap();
        assert_eq!(rig.place(), NEW);
    }
}
#[test]
fn nothing_happens_while_the_archive_is_away() {
    let main = &scenarios()[0];
    let rig = Rig::new(Real::new(), main, vec![]);
    let sentinel = rig.disk.root.path().join(".instagram-archive-id");
    let id = std::fs::read(&sentinel).unwrap();
    for other in [None, Some(Uuid::nil().to_string())] {
        std::fs::remove_file(&sentinel).unwrap();
        if let Some(other) = &other {
            std::fs::write(&sentinel, other).unwrap();
        }
        assert!(rig.run_once().is_err());
        assert_eq!(rig.listing(), [(OLD.to_owned(), PHOTO.to_owned())]);
        assert!(!rig.disk.root.path().join(".muselens-work").exists());
        std::fs::write(&sentinel, &id).unwrap();
    }
    assert_eq!(rig.settle().unwrap()[0], Outcome::Done(OPERATION));
    rig.verify().unwrap();
}
#[test]
fn a_folder_keeps_its_spelling_and_links_are_not_followed() {
    let decomposed = "\u{1109}\u{1161}\u{110c}\u{1175}\u{11ab}";
    let restore = &scenario(".muselens-trash/7", "사진/x.jpg");
    let real = Real::new();
    std::fs::create_dir(real.root.path().join(decomposed)).unwrap();
    let rig = Rig::new(real, restore, vec![]);
    assert_eq!(rig.settle().unwrap()[0], Outcome::Done(OPERATION));
    assert_eq!(rig.place(), format!("{decomposed}/x.jpg"));
    assert_eq!(
        rig.listing(),
        [(format!("{decomposed}/x.jpg"), PHOTO.to_owned())]
    );

    let real = Real::new();
    let outside = TempDir::new().unwrap();
    symlink(outside.path(), real.root.path().join("사진")).unwrap();
    let rig = Rig::new(real, restore, vec![]);
    assert_eq!(
        rig.run_once().unwrap(),
        Outcome::Stopped(OPERATION, Problem::NameTaken)
    );
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}
/// A file of another account or a folder cannot get a second name. It goes back whole.
#[test]
fn what_cannot_be_linked_goes_back_in_a_new_folder() {
    fn check<D: Disk>(disk: impl Fn() -> D) -> Vec<(String, String)> {
        let main = &scenarios()[0];
        let act = Event::Owner(Act::PutForeign(path(OLD)));
        let mut found = Vec::new();
        for at in 1..=calls_of_one_run(main) {
            let rig = history(disk(), main, vec![(at, act.clone())]);
            found.extend(
                rig.listing()
                    .into_iter()
                    .filter(|(at, _)| at.starts_with("a/IMG_1-")),
            );
            // The new folder has a name that is free.
            history(
                disk(),
                main,
                vec![(at, act.clone()), (at + 1, put("a/IMG_1-2"))],
            );
            for fault in FAULTS {
                for next in at + 1..at + 14 {
                    history(
                        disk(),
                        main,
                        vec![(at, act.clone()), (next, Event::Fault(fault))],
                    );
                }
            }
        }
        found.dedup();
        found
    }
    let one = |at: &str| vec![(at.to_owned(), "owner 1".to_owned())];
    assert_eq!(check(Memory::default), one("a/IMG_1-2/IMG_1.jpg"));
    assert_eq!(check(Real::new), one("a/IMG_1-2/IMG_1.jpg/inside.jpg"));
}
/// The photo itself is given to another account before it is taken.
#[test]
fn a_photo_in_a_new_folder_is_recorded_there() {
    let main = &scenarios()[0];
    let give = Event::Owner(Act::GiveAway(path(OLD)));
    let mut aside = 0;
    for at in 1..=calls_of_one_run(main) {
        for next in at + 1..at + 20 {
            for fault in FAULTS {
                let events = vec![(at, give.clone()), (next, Event::Fault(fault))];
                let rig = history(Memory::default(), main, events);
                aside += usize::from(rig.place() == "a/IMG_1-2/IMG_1.jpg");
            }
        }
    }
    assert!(aside > 0);
}
/// A stop inside of `set_aside`, between any two of its operations.
#[test]
fn a_half_packed_file_is_unpacked_again() {
    for (packed, slot) in [(false, true), (true, true), (true, false)] {
        for closed in [false, true] {
            let main = &scenarios()[0];
            let rig = Rig::new(Real::new(), main, vec![]);
            if closed {
                rig.run_once().unwrap();
            }
            let root = rig.disk.root.path();
            let work = root.join(".muselens-work");
            std::fs::create_dir_all(&work).unwrap();
            let name = format!("{OPERATION}.1");
            let folder = work.join(format!("{name}.folder"));
            if packed {
                std::fs::create_dir(&folder).unwrap();
            }
            let photo = root.join(rig.place());
            std::fs::rename(
                photo,
                if slot {
                    work.join(name)
                } else {
                    folder.join("IMG_1.jpg")
                },
            )
            .unwrap();
            rig.settle().and_then(|_| rig.verify()).unwrap();
            assert_eq!(rig.place(), NEW);
            assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
        }
    }
}
/// The NAS can put its own folder beside a packed file. Nothing of it is lost, and the
/// writer goes on.
#[test]
fn a_packed_folder_with_something_else_goes_back_whole() {
    for (inside, step) in [
        (
            true,
            r#"{"step":"take","at":["a","IMG_1.jpg"],"problem":null,"photo":null}"#,
        ),
        (
            false,
            r#"{"step":"take","at":["a","IMG_1.jpg"],"problem":null,"photo":null}"#,
        ),
        (true, "closed"),
        (false, "closed"),
    ] {
        let main = &scenarios()[0];
        let rig = Rig::new(Real::new(), main, vec![]);
        if step == "closed" {
            rig.run_once().unwrap();
        } else {
            rig.continue_from(step);
        }
        let root = rig.disk.root.path();
        let work = root.join(".muselens-work");
        let name = format!("{OPERATION}.1");
        let folder = work.join(format!("{name}.folder"));
        std::fs::create_dir_all(folder.join("@eaDir")).unwrap();
        std::fs::write(folder.join("@eaDir/index"), "index").unwrap();
        let photo = root.join(rig.place());
        let to = if inside {
            folder.join("IMG_1.jpg")
        } else {
            work.join(name)
        };
        std::fs::rename(photo, to).unwrap();
        rig.settle().unwrap();
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
        let listing = rig.listing();
        assert_eq!(listing.len(), 2, "{listing:?}");
        assert!(listing.iter().any(|(_, content)| content == PHOTO));
        assert!(listing.iter().any(|(_, content)| content == "index"));
        if !inside {
            assert_eq!(rig.place(), NEW);
            assert!(listing.iter().any(|(at, _)| at == NEW));
        }
    }
}
#[test]
fn a_file_that_cannot_be_read_stops_only_its_own_move() {
    let main = &scenarios()[0];
    let damage = |at: &str| Event::Owner(Act::Damage(path(at)));
    for at in 1..=calls_of_one_run(main) {
        history(Memory::default(), main, vec![(at, damage(OLD))]);
    }
    let rig = history(Memory::default(), main, vec![(1, damage(OLD))]);
    assert_eq!(
        (rig.problem().as_deref(), rig.place().as_str()),
        (Some("unreadable"), OLD)
    );
    let rig = history(
        Memory::default(),
        &scenarios()[2],
        vec![(1, damage("b/copy.jpg"))],
    );
    assert_eq!(rig.problem().as_deref(), Some("last_copy"));

    // The administrator can read everything, so there it is an ordinary move.
    let rig = Rig::new(Real::new(), main, vec![]);
    let file = rig.disk.root.path().join(OLD);
    std::fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::read(&file).is_ok();
    let expected = if readable {
        Outcome::Done(OPERATION)
    } else {
        Outcome::Stopped(OPERATION, Problem::Unreadable)
    };
    assert_eq!(rig.run_once().unwrap(), expected);
    assert!(rig.disk.root.path().join(rig.place()).exists());
}
/// The archive refuses to move a file that another program has. Its wish ends at once, so
/// that nothing else waits for it.
#[test]
fn a_file_in_use_keeps_its_name_and_holds_nothing_up() {
    let main = &scenarios()[0];
    let rig = Rig::new(Memory::default(), main, vec![]);
    rig.disk.use_file(&path(OLD), true);
    assert_eq!(
        rig.run_once().unwrap(),
        Outcome::Stopped(OPERATION, Problem::InUse)
    );
    assert_eq!(rig.place(), OLD);
    assert_eq!(rig.run_once().unwrap(), Outcome::Idle);
    let names: Vec<_> = rig.disk.all().into_iter().map(|(at, ..)| at).collect();
    assert_eq!(names, [path(OLD)]);
}
/// On Linux an open or locked file can have another name. Who reads it goes on.
#[test]
fn an_open_and_locked_file_gets_its_name_and_stays_readable() {
    let main = &scenarios()[0];
    let rig = Rig::new(Real::new(), main, vec![]);
    let old = rig.disk.root.path().join(OLD);
    let mut open = std::fs::File::options()
        .read(true)
        .write(true)
        .open(old)
        .unwrap();
    open.lock().unwrap();
    assert_eq!(rig.run_once().unwrap(), Outcome::Done(OPERATION));
    let mut content = String::new();
    std::io::Read::read_to_string(&mut open, &mut content).unwrap();
    assert_eq!((content.as_str(), rig.place().as_str()), (PHOTO, NEW));
}
/// The folder of a file that a late claim took lets nobody in any more.
#[test]
fn a_late_file_leaves_a_closed_folder_alone() {
    let main = &scenarios()[4];
    let rig = Rig::new(Real::new(), main, vec![]);
    rig.settle().unwrap();
    let root = rig.disk.root.path();
    let work = root.join(".muselens-work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::rename(root.join(OLD), work.join(format!("{OPERATION}.1"))).unwrap();
    let folder = root.join("a");
    std::fs::set_permissions(&folder, Permissions::from_mode(0o000)).unwrap();
    // The administrator gets in, so there it returns to its place.
    let open = std::fs::read_dir(&folder).is_ok();
    let settled = rig.settle();
    std::fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
    settled.unwrap();
    let place = if open { OLD } else { "IMG_1.jpg" };
    assert!(root.join(place).exists());
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
}
#[test]
fn the_other_copy_is_checked_again_after_a_restart() {
    let trash = &scenarios()[2];
    let mut stopped = 0;
    for at in 1..=calls_of_one_run(trash) {
        let rig = history(
            Memory::default(),
            trash,
            vec![
                (at, Event::Fault(Fault::CrashAfter)),
                (at + 1, Event::Owner(Act::Delete(path("b/copy.jpg")))),
            ],
        );
        // Afterwards the file had left its old name before the copy went.
        let last = rig.problem().as_deref() == Some("last_copy");
        assert!(!last || stopped == at - 1, "{at}");
        stopped += usize::from(last);
    }
    assert!(stopped > 8, "{stopped}");
}
/// A program that was given up takes the photo after its intent stopped.
#[test]
fn a_photo_that_was_taken_too_late_returns_to_its_place() {
    let main = &scenarios()[0];
    let late = (1..=calls_of_one_run(main))
        .filter(|at| {
            let events = vec![(*at, Event::Fault(Fault::Late(1000))), (at + 1, put(NEW))];
            let rig = history(Memory::default(), main, events);
            rig.photo_taken_late() && rig.place() == OLD
        })
        .count();
    assert!(late > 0);
}
/// The same while the intent is open: two files of one operation are held, and the program
/// stops between any two calls.
#[test]
fn a_late_file_beside_the_photo_is_never_taken_for_it() {
    let main = &scenarios()[0];
    let last = calls_of_one_run(main);
    // The call that takes the photo is the first one that a stop leaves half done.
    let take = (1..=last)
        .find(|at| {
            let rig = Rig::new(
                Memory::default(),
                main,
                vec![(*at, Event::Fault(Fault::CrashAfter))],
            );
            let _ = rig.run_once();
            !rig.listing().iter().any(|(at, _)| at == OLD)
        })
        .unwrap();
    parallel(30 * 30 * 12, |job| {
        let (late, put_at) = (1 + job % 30, take + job / 30 % 30);
        let stop = put_at + job / 900;
        for fault in [Fault::CrashAfter, Fault::CrashBefore] {
            let events = vec![
                (take, Event::Fault(Fault::Late(late))),
                (put_at, put(OLD)),
                (stop, Event::Fault(fault)),
            ];
            history(Memory::default(), main, events);
        }
    });
}
/// For the NAS, after the owner agreed. Everything happens in new folders inside the given
/// one, which must be empty and carry this exact name, and they are removed again.
#[test]
#[ignore = "Needs an empty folder on the real mount, named by MUSELENS_WRITER_TEST_FOLDER"]
fn a_mounted_folder_behaves_like_a_local_disk() {
    let folder = PathBuf::from(std::env::var_os("MUSELENS_WRITER_TEST_FOLDER").unwrap());
    assert_eq!(folder.file_name().unwrap(), "muselens-writer-test");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    let disk = || Real::inside(TempDir::new_in(&folder).unwrap());
    for scenario in scenarios() {
        let rig = history(disk(), &scenario, vec![]);
        let local = history(Memory::default(), &scenario, vec![]);
        assert_eq!(rig.listing(), local.listing());
    }
    let main = &scenarios()[0];
    for at in 1..=calls_of_one_run(main) {
        for fault in FAULTS {
            history(disk(), main, vec![(at, Event::Fault(fault))]);
        }
    }
    for seed in 0..300 {
        let (scenario, events) = random_history(2_000_000 + seed, 4);
        history(disk(), &scenario, events);
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}
/// Files move only into the working folder or inside of it, where every name belongs to
/// one claim. The only thing that leaves it by a move is a folder, which cannot replace a
/// file. Files are removed only there, and nothing here writes the content of a file.
#[test]
fn the_code_has_no_call_that_replaces_a_file() {
    // Every file of the mover, also one that comes later.
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut code = std::fs::read_to_string(source.join("mover.rs")).unwrap();
    for file in std::fs::read_dir(source.join("mover")).unwrap() {
        code += &std::fs::read_to_string(file.unwrap().path()).unwrap();
    }
    let moves = [
        "posix::renameat(&parent, component(&from.name)?, &work, slot.name())",
        "posix::renameat(&work, slot.name(), &folder, component(&to.name)?)",
        "posix::renameat(&work, &packed, &target, component(name)?)",
        "posix::renameat(&folder, entry.name.as_str(), &work, slot.name())",
        "posix::renameat(&work, slot.folder(), &work, spare.name())",
    ];
    for call in moves {
        assert_eq!(code.matches(call).count(), 1, "{call}");
    }
    assert_eq!(code.matches("renameat").count(), moves.len());
    assert_eq!(code.matches("unlink").count(), 2);
    assert!(code.contains("posix::unlinkat(&work, slot.folder(), AtFlags::REMOVEDIR)"));
    assert!(code.contains("posix::unlinkat(&work, slot.name(),"));
    for call in [
        "std::fs::",
        "fs::copy",
        "remove_",
        "File::create",
        "WRONLY",
        "RDWR",
        "CREATE",
        "TRUNC",
        "APPEND",
        "exchange",
    ] {
        assert!(!code.contains(call), "{call}");
    }
}
