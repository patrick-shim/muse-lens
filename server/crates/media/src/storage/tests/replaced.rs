//! A name that somebody replaced meanwhile is never touched.
use super::*;

#[test]
fn archive_unlink_closes_its_writer_first_and_drop_refuses_a_replaced_name() {
    let root = tempfile::TempDir::new().unwrap();
    let parent = directory(root.path()).unwrap();
    let mount = ArchiveMount::held(&parent).unwrap();
    let mut temporary = TemporaryFile::archive(parent, mount).unwrap();
    let original = root.path().join(&temporary.name);
    let published = root.path().join("photo.jpg");
    let payload = b"archive original";
    let writer = temporary.file.as_mut().unwrap();
    write_complete(writer, payload).unwrap();
    writer.sync_all().unwrap();
    std::fs::hard_link(&original, &published).unwrap();

    let error = temporary
        .unlink_owned_with(|owned| {
            assert!(owned.file.is_none());
            assert!(original.is_file());
            Err(io_failure())
        })
        .unwrap_err();
    assert_eq!(error.kind, muselens_core::ErrorKind::Unavailable);

    std::fs::remove_file(&original).unwrap();
    std::fs::write(&original, b"replacement").unwrap();
    assert_eq!(
        temporary.unlink_owned().unwrap_err().code,
        "publication_integrity"
    );
    drop(temporary);
    assert_eq!(std::fs::read(&original).unwrap(), b"replacement");
    assert_eq!(std::fs::read(&published).unwrap(), payload);
}

#[test]
fn verified_root_refuses_profile_creation_after_its_path_is_replaced() {
    let root = tempfile::TempDir::new().unwrap();
    let archive = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().join("archive"),
        archive_uuid: Uuid::new_v4(),
        require_mount: false,
    };
    std::fs::create_dir(&archive.archive_root).unwrap();
    std::fs::write(
        archive.archive_root.join(ARCHIVE_SENTINEL),
        archive.archive_uuid.to_string(),
    )
    .unwrap();
    let mut verified = archive.verified_root(archive.archive_uuid).unwrap();
    let displaced = root.path().join("displaced");
    std::fs::rename(&archive.archive_root, &displaced).unwrap();
    std::fs::create_dir(&archive.archive_root).unwrap();

    assert_eq!(
        verified.profile("Profile", true).unwrap_err().kind,
        muselens_core::ErrorKind::Unavailable
    );
    assert!(!archive.archive_root.join("Profile").exists());
    assert!(!displaced.join("Profile").exists());
}
