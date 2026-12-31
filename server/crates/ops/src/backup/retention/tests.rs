use super::super::LedgerRecord;
use super::super::{DatabaseState, SchemaIdentity, compact_baseline};
use super::*;
use chrono::Duration;
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

const RETAINED_SETS: usize = 7;

fn database() -> &'static str {
    "muselens_db"
}

fn directory() -> (tempfile::TempDir, Directory) {
    let temporary = tempfile::tempdir().unwrap();
    let directory = Directory::open(
        &temporary.path().canonicalize().unwrap().join("private"),
        true,
        true,
    )
    .unwrap();
    (temporary, directory)
}

fn write_set(directory: &Directory, name: String, created_at: DateTime<Utc>) -> VerifiedBackup {
    let payload = format!("synthetic-owned-backup-{}", Uuid::new_v4());
    let digest = hex::encode(Sha256::digest(payload.as_bytes()));
    let epoch = COMPACT_EPOCH;
    let manifest = BackupManifest {
        format_version: BackupManifest::version(None),
        created_at,
        backup_file: name.clone(),
        backup_sha256: digest.clone(),
        expected_baseline: compact_baseline(),
        database_state: DatabaseState {
            database: database().into(),
            server_address: "192.0.2.1".into(),
            server_port: 5432,
            backup_role: "muselens_backup".into(),
            schema_identity: Some(SchemaIdentity {
                epoch: epoch.into(),
                baseline_version: 1,
            }),
            migration_ledger: vec![compact_baseline()],
        },
        locked_to: None,
        settings: None,
    };
    let path = directory.publish(&name, payload.as_bytes()).unwrap();
    directory
        .publish(
            &format!("{name}.manifest.json"),
            &manifest_payload(&manifest).unwrap(),
        )
        .unwrap();
    directory
        .publish(
            &format!("{name}.sha256"),
            format!("{digest}  {name}\n").as_bytes(),
        )
        .unwrap();
    VerifiedBackup { path, manifest }
}

fn seed(directory: &Directory, seconds_ago: i64) -> VerifiedBackup {
    let created_at = Utc::now() - Duration::seconds(seconds_ago);
    write_set(
        directory,
        Kind::Scheduled.name(database(), created_at),
        created_at,
    )
}

fn seed_manual(directory: &Directory, seconds_ago: i64) -> VerifiedBackup {
    let created_at = Utc::now() - Duration::seconds(seconds_ago);
    let name = format!(
        "{}-{}-{}.dump",
        database(),
        created_at.format("%Y%m%dT%H%M%SZ"),
        Uuid::new_v4()
    );
    write_set(directory, name, created_at)
}

fn complete(set: &VerifiedBackup) -> bool {
    ["", ".manifest.json", ".sha256"]
        .iter()
        .all(|suffix| Path::new(&format!("{}{suffix}", set.path.display())).exists())
}

fn rewrite(set: &VerifiedBackup, change: impl FnOnce(&mut BackupManifest)) {
    let mut manifest = set.manifest.clone();
    change(&mut manifest);
    std::fs::write(
        format!("{}.manifest.json", set.path.display()),
        manifest_payload(&manifest).unwrap(),
    )
    .unwrap();
}

/// Seven whole older sets behind a new one, so any counted set forces one removal.
fn full(directory: &Directory) -> Vec<VerifiedBackup> {
    (0..=RETAINED_SETS as i64)
        .map(|step| seed(directory, step * 10))
        .collect()
}

#[test]
fn retention_keeps_only_the_newest_bounded_scheduled_sets() {
    let (_temporary, directory) = directory();
    // Index 0 is the newest; every older set is one step further back.
    let sets: Vec<VerifiedBackup> = (0..RETAINED_SETS as i64 + 3)
        .map(|step| seed(&directory, step * 10))
        .collect();
    assert_eq!(
        retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
        0
    );
    for (index, set) in sets.iter().enumerate() {
        assert_eq!(complete(set), index < RETAINED_SETS, "set {index}");
    }
    assert_eq!(names(&directory).unwrap().len(), RETAINED_SETS * 3);
}

#[test]
fn retention_with_fewer_sets_than_the_bound_removes_nothing() {
    let (_temporary, directory) = directory();
    let first = seed(&directory, 20);
    let second = seed(&directory, 10);
    let newest = seed(&directory, 0);
    assert_eq!(
        retain_newest(&directory, &newest, RETAINED_SETS).unwrap(),
        0
    );
    assert!(complete(&first) && complete(&second) && complete(&newest));
    assert_eq!(names(&directory).unwrap().len(), 9);
}

#[test]
fn manual_backups_and_unrelated_entries_are_never_touched_or_counted() {
    let (_temporary, directory) = directory();
    let manual: Vec<VerifiedBackup> = (0..RETAINED_SETS as i64 + 2)
        .map(|step| seed_manual(&directory, 100_000 + step))
        .collect();
    directory
        .publish(".interrupted.partial", b"partial")
        .unwrap();
    directory.publish("notes.txt", b"keep").unwrap();
    let before_change = Directory::open(
        &directory.path().join("backups-before-photo-hashes"),
        true,
        true,
    )
    .unwrap();
    let guarded = seed_manual(&before_change, 200_000);
    // A copy of a scheduled set placed below the directory is not ours to prune either.
    let nested = seed(&before_change, 300_000);
    let sets = full(&directory);
    assert_eq!(
        retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
        0
    );
    assert!(!sets[RETAINED_SETS].path.exists());
    assert!(manual.iter().all(complete));
    assert!(complete(&guarded) && complete(&nested));
    assert!(directory.path().join(".interrupted.partial").exists());
    assert!(directory.path().join("notes.txt").exists());
}

#[test]
fn an_update_removes_only_older_sets_of_updates() {
    let (_temporary, directory) = directory();
    let nights = full(&directory);
    let updates: Vec<_> = (0..4)
        .map(|step| {
            let at = Utc::now() - Duration::seconds(step);
            write_set(&directory, Kind::BeforeUpdate.name(database(), at), at)
        })
        .collect();
    assert_eq!(retain_newest(&directory, &updates[0], 2).unwrap(), 0);
    assert!(nights.iter().all(complete));
    let left: Vec<_> = updates.iter().map(complete).collect();
    assert_eq!(left, [true, true, false, false]);
    // And a night none of the updates.
    retain_newest(&directory, &nights[0], 1).unwrap();
    assert!(updates[..2].iter().all(complete) && !complete(&nights[1]));
}

#[test]
fn a_manual_backup_cannot_start_retention() {
    let (_temporary, directory) = directory();
    let sets = full(&directory);
    let manual = seed_manual(&directory, 0);
    assert!(retain_newest(&directory, &manual, RETAINED_SETS).is_err());
    assert!(sets.iter().all(complete));
}

#[test]
fn unprovable_sets_are_kept_and_do_not_take_a_verified_slot() {
    for kind in 0..6 {
        let (temporary, directory) = directory();
        let sets = full(&directory);
        let damaged = seed(&directory, 5);
        let outside = temporary.path().join("outside");
        match kind {
            0 => std::fs::remove_file(format!("{}.sha256", damaged.path.display())).unwrap(),
            1 => std::fs::write(&damaged.path, b"tampered-owned-backup").unwrap(),
            2 => rewrite(&damaged, |manifest| {
                manifest.database_state.server_address = "192.0.2.2".into();
            }),
            3 => {
                std::fs::rename(&damaged.path, &outside).unwrap();
                symlink(&outside, &damaged.path).unwrap();
            }
            4 => std::fs::hard_link(&damaged.path, &outside).unwrap(),
            _ => std::fs::set_permissions(&damaged.path, std::fs::Permissions::from_mode(0o604))
                .unwrap(),
        }
        assert_eq!(
            retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
            1,
            "{kind}"
        );
        assert!(damaged.path.exists(), "{kind}");
        // Seven proven sets stay; only the eighth proven one goes.
        assert!(sets[..RETAINED_SETS].iter().all(complete), "{kind}");
        assert!(!sets[RETAINED_SETS].path.exists(), "{kind}");
    }
}

#[test]
fn a_damaged_new_set_prevents_any_removal() {
    let (_temporary, directory) = directory();
    let sets = full(&directory);
    std::fs::write(&sets[0].path, b"tampered-owned-backup").unwrap();
    assert!(retain_newest(&directory, &sets[0], RETAINED_SETS).is_err());
    assert!(sets.iter().all(complete));
}

#[test]
fn a_clock_that_went_back_never_removes_the_new_set() {
    let (_temporary, directory) = directory();
    let newest = seed(&directory, 0);
    let ahead: Vec<VerifiedBackup> = (1..=RETAINED_SETS as i64)
        .map(|step| seed(&directory, -step * 10))
        .collect();
    retain_newest(&directory, &newest, RETAINED_SETS).unwrap();
    assert!(complete(&newest));
    assert_eq!(names(&directory).unwrap().len(), RETAINED_SETS * 3);
    assert!(!ahead[0].path.exists());
}

#[test]
fn sets_from_before_a_schema_change_are_still_bounded() {
    let (_temporary, directory) = directory();
    let sets = full(&directory);
    for set in &sets[1..] {
        rewrite(set, |manifest| {
            let earlier = LedgerRecord {
                sha256: "1".repeat(64),
                ..manifest.expected_baseline.clone()
            };
            manifest.expected_baseline = earlier.clone();
            manifest.database_state.migration_ledger = vec![earlier];
        });
    }
    assert_eq!(
        retain_newest(&directory, &sets[0], RETAINED_SETS).unwrap(),
        0
    );
    assert!(sets[..RETAINED_SETS].iter().all(complete));
    assert!(!sets[RETAINED_SETS].path.exists());
}

#[test]
fn a_planned_file_replaced_before_removal_refuses_before_any_unlink() {
    let (temporary, directory) = directory();
    let sets = full(&directory);
    let oldest = &sets[RETAINED_SETS];
    let plan = Plan::prepare(&directory, &sets[0], RETAINED_SETS).unwrap();
    std::fs::rename(&oldest.path, temporary.path().join("moved-original")).unwrap();
    directory
        .publish(
            oldest.path.file_name().unwrap().to_str().unwrap(),
            b"replacement",
        )
        .unwrap();
    assert!(plan.remove_superseded(&directory).is_err());
    assert!(sets.iter().all(complete));
}

#[test]
fn an_old_set_that_stays_does_not_spoil_the_new_one() {
    let (_temporary, directory) = directory();
    let sets = full(&directory);
    let stuck = || {
        Err(Error::unavailable(
            "A superseded backup could not be removed.",
        ))
    };
    assert_eq!(unless_damaged(&directory, &sets[0], stuck()).unwrap(), 0);
    assert_eq!(unless_damaged(&directory, &sets[0], Ok(2)).unwrap(), 2);
    std::fs::write(&sets[0].path, b"damaged").unwrap();
    assert!(unless_damaged(&directory, &sets[0], stuck()).is_err());
}

#[test]
fn only_the_remains_of_interrupted_runs_are_removed() {
    let (_temporary, directory) = directory();
    let kept = seed(&directory, 0);
    let scheduled = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
    let manual = format!(
        "{}-20261031T000000Z-{}.dump.partial",
        database(),
        Uuid::new_v4()
    );
    directory.publish(&scheduled, b"half a dump").unwrap();
    directory.publish(&manual, b"half a dump").unwrap();
    let working = format!(".operation-{}", Uuid::new_v4());
    Directory::open(&directory.path().join(&working), true, true)
        .unwrap()
        .publish("backup.conf", b"private")
        .unwrap();
    let foreign = format!(".operation-{}", Uuid::new_v4());
    Directory::open(&directory.path().join(&foreign), true, true)
        .unwrap()
        .publish("something-else", b"keep")
        .unwrap();
    // The folder holding something else is reported, not touched.
    assert_eq!(remove_interrupted(&directory, database()), 1);
    let left = names(&directory).unwrap();
    assert!(!left.contains(&scheduled) && !left.contains(&working));
    assert!(left.contains(&manual) && left.contains(&foreign));
    assert!(complete(&kept));
}

#[test]
fn a_leftover_that_cannot_be_cleared_is_counted_and_stops_nothing() {
    let (temporary, directory) = directory();
    let outside = temporary.path().join("outside");
    std::fs::write(&outside, b"keep").unwrap();
    let linked = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
    symlink(&outside, directory.path().join(&linked)).unwrap();
    let nested = format!(".operation-{}", Uuid::new_v4());
    Directory::open(&directory.path().join(&nested), true, true).unwrap();
    std::fs::create_dir(directory.path().join(&nested).join("backup.conf")).unwrap();
    let open = format!(".operation-{}", Uuid::new_v4());
    std::fs::create_dir(directory.path().join(&open)).unwrap();
    std::fs::set_permissions(
        directory.path().join(&open),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let clearable = format!("{}.partial", Kind::Scheduled.name(database(), Utc::now()));
    directory.publish(&clearable, b"half a dump").unwrap();
    assert_eq!(remove_interrupted(&directory, database()), 3);
    assert!(!directory.path().join(&clearable).exists());
    assert!(outside.exists());
}

#[test]
fn backup_directory_lock_serializes_creators_without_a_lock_file() {
    let (_temporary, first) = directory();
    let second = Directory::open(first.path(), false, true).unwrap();
    first.lock_exclusive().unwrap();
    assert!(second.lock_exclusive().is_err());
    assert!(names(&first).unwrap().is_empty());
    drop(first);
    second.lock_exclusive().unwrap();
}
