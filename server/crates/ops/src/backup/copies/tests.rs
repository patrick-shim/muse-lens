use super::super::{DatabaseState, SchemaIdentity};
use super::*;
use chrono::TimeZone;
use std::fs;

struct Folders {
    _root: tempfile::TempDir,
    copies: Copies,
}
fn folders(keep: usize) -> Folders {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().canonicalize().unwrap().join(name);
    Directory::open(&at("first"), true, true).unwrap();
    for name in ["share/second", "photos", "staging"] {
        fs::create_dir_all(at(name)).unwrap();
    }
    let copies = Copies {
        database: "muselens_db".into(),
        from: at("first"),
        to: at("share/second"),
        keep,
        archive: at("photos"),
        staging: at("staging"),
    };
    copies.folder().unwrap().put_mark().unwrap();
    Folders {
        _root: root,
        copies,
    }
}
impl Folders {
    /// A scheduled set of that day in the first folder.
    fn made(&self, day: u32) -> String {
        self.made_as(Kind::Scheduled, day)
    }
    fn made_as(&self, kind: Kind, day: u32) -> String {
        let created_at = Utc.with_ymd_and_hms(2026, 12, day, 18, 20, 0).unwrap();
        let name = kind.name(&self.copies.database, created_at);
        let dump = format!("a dump of day {day}").repeat(1000);
        let digest = hex::encode(Sha256::digest(&dump));
        let manifest = BackupManifest {
            format_version: MANIFEST_VERSION,
            created_at,
            backup_file: name.clone(),
            backup_sha256: digest.clone(),
            expected_baseline: compact_baseline(),
            database_state: DatabaseState {
                database: self.copies.database.clone(),
                server_address: "192.0.2.1".into(),
                server_port: 5432,
                backup_role: "muselens_backup".into(),
                schema_identity: Some(SchemaIdentity {
                    epoch: COMPACT_EPOCH.into(),
                    baseline_version: 1,
                }),
                migration_ledger: vec![compact_baseline()],
            },
            locked_to: None,
            settings: None,
        };
        let first = Directory::open(&self.copies.from, false, true).unwrap();
        first.publish(&name, dump.as_bytes()).unwrap();
        first
            .publish(
                &format!("{name}.sha256"),
                format!("{digest}  {name}\n").as_bytes(),
            )
            .unwrap();
        first
            .publish(
                &format!("{name}.manifest.json"),
                &manifest_payload(&manifest).unwrap(),
            )
            .unwrap();
        name
    }
    fn there(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.copies.to)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != MARK)
            .collect();
        names.sort();
        names
    }
    fn dumps(&self) -> Vec<String> {
        let mut names = self.there();
        names.retain(|name| name.ends_with(".dump"));
        names
    }
}

#[test]
fn every_set_gets_one_equal_copy_and_only_the_newest_stay() {
    let folders = folders(3);
    let foreign = folders.copies.to.join("muselens_db-by-hand.dump");
    fs::write(&foreign, "kept").unwrap();
    let mut made: Vec<String> = (1..=2).map(|day| folders.made(day)).collect();
    // Both days on which the share was away are caught up.
    let done = folders.copies.bring().unwrap();
    assert_eq!((done.added, done.removed), (2, 0));
    assert_eq!(done.copies[0].name, made[1]);
    for name in folders
        .there()
        .iter()
        .filter(|name| name.contains("scheduled"))
    {
        assert_eq!(
            fs::read(folders.copies.to.join(name)).unwrap(),
            fs::read(folders.copies.from.join(name)).unwrap()
        );
    }
    assert_eq!(folders.copies.bring().unwrap().added, 0);

    made.extend((3..=5).map(|day| folders.made(day)));
    let done = folders.copies.bring().unwrap();
    assert_eq!((done.added, done.removed, done.copies.len()), (3, 2, 3));
    // The first folder has all five, and those that went are not brought back.
    assert_eq!(folders.copies.bring().unwrap().added, 0);
    made.drain(..2);
    let dumps = folders.dumps();
    assert_eq!(dumps[1..], made[..]);
    assert_eq!(folders.there().len(), 3 * 3 + 1);
    assert_eq!(fs::read(foreign).unwrap(), b"kept");
}

#[test]
fn sets_from_before_a_change_are_counted_on_their_own() {
    let folders = folders(2);
    let nightly: Vec<_> = (1..=3).map(|day| folders.made(day)).collect();
    let changes: Vec<_> = (4..=6)
        .map(|day| folders.made_as(Kind::BeforeChange, day))
        .collect();
    let done = folders.copies.bring().unwrap();
    let kept = |sets: &[String]| sets.iter().rev().take(2).cloned().collect::<Vec<_>>();
    let expected = [kept(&nightly), kept(&changes)].concat();
    let names = |copies: &[Copy]| {
        copies
            .iter()
            .map(|one| one.name.clone())
            .collect::<Vec<_>>()
    };
    // The newest scheduled one comes first: it tells whether the nightly copies go on.
    assert_eq!(names(&done.copies), expected);
    let next = folders.made_as(Kind::BeforeChange, 7);
    let done = folders.copies.bring().unwrap();
    assert_eq!((done.added, done.removed), (1, 1));
    assert_eq!(names(&done.copies)[..2], expected[..2]);
    assert_eq!(names(&done.copies)[2], next);
}

#[test]
fn versions_of_one_day_take_no_night_from_the_copies() {
    let folders = folders(3);
    let nights: Vec<_> = (1..=3).map(|day| folders.made(day)).collect();
    folders.copies.bring().unwrap();
    // From before updates had a kind of their own.
    let mixed: Vec<_> = (0..4).map(|_| folders.made(3)).collect();
    for _ in 0..4 {
        folders.made_as(Kind::BeforeUpdate, 3);
    }
    let done = folders.copies.bring().unwrap();
    let there = folders.dumps();
    assert!(nights[..2].iter().all(|night| there.contains(night)));
    let same_day = mixed.iter().chain(&nights[2..]);
    assert_eq!(same_day.filter(|set| there.contains(set)).count(), 1);
    assert_eq!((there.len(), done.copies.len()), (6, 6));
    // Nothing is copied only to go again.
    let again = folders.copies.bring().unwrap();
    assert_eq!((again.added, again.removed), (0, 0));
}

#[test]
fn a_backup_is_made_beside_a_copy_that_hangs() {
    let folders = folders(2);
    folders.made(1);
    let first = || Directory::open(&folders.copies.from, false, true).unwrap();
    let (copying, backup) = (first(), first());
    copying.lock_shared().unwrap();
    let _one = copying.only_one(COPYING).unwrap();
    assert!(backup.lock_exclusive().is_err());
    backup.lock_shared().unwrap();
    // A second copy does not start beside it.
    assert!(folders.copies.bring().is_err());
}

#[test]
fn copies_outlive_the_sets_of_the_first_folder() {
    let folders = folders(3);
    let old = folders.made(1);
    folders.copies.bring().unwrap();
    for end in ["", ".sha256", ".manifest.json"] {
        fs::remove_file(folders.copies.from.join(format!("{old}{end}"))).unwrap();
    }
    folders.made(2);
    assert_eq!(folders.copies.bring().unwrap().copies.len(), 2);
}

#[test]
fn nothing_is_written_into_a_folder_that_is_not_the_marked_one() {
    let folders = folders(3);
    folders.made(1);
    let mark = folders.copies.to.join(MARK);
    fs::write(&mark, "MuseLens keeps copies of its database here: nfs\n").unwrap();
    assert!(folders.copies.bring().is_err());
    fs::remove_file(&mark).unwrap();
    let refused = folders.copies.bring().unwrap_err();
    assert_eq!(refused.kind, muselens_core::ErrorKind::Unavailable);
    assert!(folders.there().is_empty());
    fs::remove_dir(&folders.copies.to).unwrap();
    assert!(folders.copies.bring().is_err());
    assert!(!folders.copies.to.exists());
}

#[tokio::test]
async fn a_folder_on_the_disk_of_the_first_is_not_marked() {
    let folders = folders(3);
    let mark = folders.copies.to.join(MARK);
    fs::remove_file(&mark).unwrap();
    assert!(folders.copies.clone().mark().await.is_err());
    assert!(!mark.exists());
    let state = folders.copies.clone().state().await.unwrap();
    assert!(state.problem.is_some() && state.kind.is_none());
}

#[test]
fn a_folder_among_the_photos_is_refused() {
    let folders = folders(3);
    let own = &folders.copies;
    for to in [
        own.archive.join("backups"),
        own.archive.clone(),
        own.archive.parent().unwrap().to_owned(),
        own.from.join("copies"),
        own.staging.join("copies"),
    ] {
        fs::create_dir_all(&to).unwrap();
        let copies = Copies { to, ..own.clone() };
        assert!(copies.folder().is_err());
    }
}

#[test]
fn what_a_killed_run_left_is_cleared_and_copied_again() {
    let folders = folders(3);
    let name = folders.made(1);
    let gone = "muselens_db-scheduled-20261101T000000Z-11111111-1111-4111-8111-111111111111.dump";
    let at = |name: String| folders.copies.to.join(name);
    fs::write(at(format!("{name}.partial")), "half").unwrap();
    fs::write(at(format!("{name}.manifest.json.partial")), "half").unwrap();
    // Killed before the manifest, and killed while a set was removed.
    fs::write(at(name.clone()), "another content").unwrap();
    fs::write(at(format!("{gone}.sha256")), "left").unwrap();
    fs::write(at("someone.partial".into()), "theirs").unwrap();
    assert_eq!(folders.copies.bring().unwrap().added, 1);
    assert_eq!(folders.there().len(), 4);
    assert_eq!(folders.copies.read_all().unwrap().whole, 1);
}

#[test]
fn a_damaged_set_is_not_copied_and_a_damaged_copy_is_found() {
    let folders = folders(3);
    let (good, bad) = (folders.made(1), folders.made(2));
    fs::write(folders.copies.from.join(&bad), "damaged").unwrap();
    let done = folders.copies.bring().unwrap();
    assert_eq!((done.added, &done.damaged), (1, &vec![bad]));
    assert_eq!(folders.there().len(), 3);
    let copy = folders.copies.to.join(&good);
    let mut content = fs::read(&copy).unwrap();
    content[0] ^= 1;
    fs::write(&copy, content).unwrap();
    assert_eq!(folders.copies.read_all().unwrap().damaged, [good]);
}

#[tokio::test]
async fn a_folder_that_hangs_does_not_hold_the_program() {
    let limit = Duration::from_millis(20);
    let hangs = bounded(limit, || {
        std::thread::sleep(Duration::from_secs(5));
        Ok(())
    });
    assert!(hangs.await.is_err());
}
