//! Uploads and what an interrupted run leaves.
use super::*;

#[test]
fn staging_readiness_is_non_mutating_and_rejects_non_directories() {
    let root = tempfile::TempDir::new().unwrap();
    verify_staging_root(root.path()).unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

    let file = root.path().join("not-a-directory");
    std::fs::write(&file, b"unchanged").unwrap();
    assert!(verify_staging_root(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"unchanged");
}

#[test]
fn only_old_unfinished_files_of_this_program_are_removed() {
    let root = tempfile::TempDir::new().unwrap();
    let (old, new) = (Uuid::new_v4(), Uuid::new_v4());
    let gone = [format!("{old}.part"), format!(".{old}.ready.{new}.part")];
    let kept = [
        format!("{old}.ready"),
        format!("{old}.part.jpg"),
        "photo.part".into(),
        format!("x{old}.part"),
        format!(".{old}.part"),
    ];
    let long_ago = SystemTime::now() - 2 * UNFINISHED_FOR;
    for name in gone.iter().chain(&kept) {
        let path = root.path().join(name);
        std::fs::write(&path, b"some").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(long_ago).unwrap();
    }
    // Its photo already has the final name.
    std::fs::hard_link(root.path().join(&gone[0]), root.path().join("photo.jpg")).unwrap();
    std::fs::write(root.path().join(format!("{new}.part")), b"some").unwrap();
    let folder = directory(root.path()).unwrap();
    assert_eq!(clear_unfinished(&folder, SystemTime::now()).unwrap(), 2);
    assert!(gone.iter().all(|name| !root.path().join(name).exists()));
    assert!(kept.iter().all(|name| root.path().join(name).exists()));
    assert_eq!(
        std::fs::read(root.path().join("photo.jpg")).unwrap(),
        b"some"
    );
    assert!(root.path().join(format!("{new}.part")).exists());
}

#[test]
fn staging_reconciliation_lists_only_valid_ready_objects() {
    let root = tempfile::TempDir::new().unwrap();
    let id = Uuid::new_v4();
    let shard = &id.simple().to_string()[..2];
    let directory = root.path().join(shard);
    std::fs::create_dir(&directory).unwrap();
    let key = format!("{shard}/{id}.ready");
    std::fs::write(root.path().join(&key), b"ready").unwrap();
    std::fs::write(directory.join(".partial.part"), b"partial").unwrap();
    std::fs::write(directory.join("not-an-upload.ready"), b"unrelated").unwrap();
    std::fs::write(root.path().join("unrelated"), b"unrelated").unwrap();

    assert_eq!(staged_ready_keys(root.path()).unwrap(), vec![key]);
}
