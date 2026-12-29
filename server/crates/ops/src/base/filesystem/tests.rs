use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn reserved_outputs_start_private_and_keep_their_inode_through_external_writes() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap().join("private");
    let directory = Directory::open(&root, true, true).unwrap();
    let pending = directory.reserve_file("backup.partial").unwrap();
    let initial = std::fs::metadata(pending.path()).unwrap();
    assert_eq!(initial.mode() & 0o777, 0o600);
    let mut writer = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(pending.path())
        .unwrap();
    writer.write_all(b"complete-child-output").unwrap();
    drop(writer);
    assert_eq!(
        pending
            .open_verified(1024)
            .unwrap()
            .metadata()
            .unwrap()
            .ino(),
        initial.ino()
    );
    let path = pending.publish("backup.dump").unwrap();
    assert_eq!(read_private(&path, 1024).unwrap(), b"complete-child-output");
    assert_eq!(std::fs::metadata(path).unwrap().mode() & 0o777, 0o600);
}

#[test]
fn reserved_output_rebinding_is_refused_before_publication() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap().join("private");
    let directory = Directory::open(&root, true, true).unwrap();
    let pending = directory.reserve_file("backup.partial").unwrap();
    std::fs::remove_file(pending.path()).unwrap();
    let mut replacement = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(pending.path())
        .unwrap();
    replacement.write_all(b"replacement").unwrap();
    std::fs::set_permissions(pending.path(), std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(pending.publish("backup.dump").is_err());
    assert!(!root.join("backup.dump").exists());
}

#[test]
fn evidence_is_private_complete_durable_and_never_overwrites() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let directory = Directory::open(&root.join("private"), true, true).unwrap();
    let path = directory.publish("proof.json", b"complete-proof").unwrap();
    assert_eq!(read_private(&path, 1024).unwrap(), b"complete-proof");
    assert_eq!(std::fs::metadata(path).unwrap().mode() & 0o777, 0o600);
    assert!(directory.publish("proof.json", b"replace").is_err());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn publication_cleanup_removes_only_its_exact_inode() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap().join("private");
    let directory = Directory::open(&root, true, true).unwrap();
    let owned = directory
        .publish_tracked("owned", b"owned-publication")
        .unwrap();
    let metadata = std::fs::metadata(root.join("owned")).unwrap();
    directory
        .publish("foreign", b"foreign-publication")
        .unwrap();
    assert!(
        cleanup_publication(
            &directory,
            (metadata.dev(), metadata.ino()),
            &["owned", "foreign"]
        )
        .is_err()
    );
    assert!(!root.join("owned").exists());
    assert_eq!(
        std::fs::read(root.join("foreign")).unwrap(),
        b"foreign-publication"
    );
    drop(owned);
}

#[test]
fn symlink_rejection_never_changes_or_populates_external_target() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let outside = root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&outside, root.join("linked")).unwrap();
    assert!(Directory::open(&root.join("linked"), true, true).is_err());
    assert!(Directory::open(&root.join("linked/child"), true, true).is_err());
    assert_eq!(std::fs::metadata(&outside).unwrap().mode() & 0o777, 0o755);
    assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
}
