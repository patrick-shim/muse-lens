//! Adding, finding and missing photos.
use super::*;

#[test]
fn published_metadata_comes_from_the_same_durable_descriptor_as_the_byte_proof() {
    let root = tempfile::TempDir::new().unwrap();
    let archive = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: Uuid::new_v4(),
        require_mount: false,
    };
    std::fs::write(
        root.path().join(ARCHIVE_SENTINEL),
        archive.archive_uuid.to_string(),
    )
    .unwrap();
    let mut verified = archive.verified_root(archive.archive_uuid).unwrap();
    let directory = verified.profile("Profile", true).unwrap();
    let photo = root.path().join("Profile/photo.jpg");
    let payload = b"original";
    std::fs::write(&photo, payload).unwrap();
    let identity = hash_bytes(payload).unwrap();
    let metadata = std::fs::metadata(photo).unwrap();
    let observed_mtime = metadata.mtime() * 1_000_000_000 + metadata.mtime_nsec();
    let published = PublishedFile {
        filename: "photo.jpg".into(),
        byte_size: 999,
        mtime_ns: 0,
        adopted: true,
        adoption_source: Some("catalog".into()),
    };
    let mut guard = ArchiveGuard::new(verified, directory, "Profile", published, identity).unwrap();
    assert_eq!(guard.published().byte_size, payload.len() as u64);
    assert_eq!(guard.published().mtime_ns, observed_mtime);
    guard.verify().unwrap();
}

#[test]
fn a_full_archive_has_no_room() {
    assert!(super::enough_room(Some((super::ROOM, super::ROOM))));
    assert!(!super::enough_room(Some((super::ROOM, super::ROOM - 1))));
    assert!(super::enough_room(None));
    let root = tempfile::TempDir::new().unwrap();
    let (all, free) = super::room(root.path()).unwrap().unwrap();
    assert!(all >= free);
    assert!(super::room(&root.path().join("missing")).is_err());
}

#[test]
fn absent_names_needs_a_stable_parent_and_exact_absence() {
    let root = tempfile::TempDir::new().unwrap();
    let id = Uuid::new_v4();
    let fs = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: id,
        require_mount: false,
    };
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), id.to_string()).unwrap();
    let dir = root.path().join("폴더");
    let names = [("a.jpg".into(), 1), ("b.jpg".into(), 2)];
    assert!(fs.absent_names("폴더", &names).is_err());
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.jpg"), b"A").unwrap();
    assert_eq!(fs.absent_names("폴더", &names).unwrap(), [false, true]);
    assert!(fs.confirms_absence("폴더", "b.jpg", 2));
    assert!(!fs.confirms_absence("폴더", "a.jpg", 1));
    assert!(!fs.confirms_absence("폴더", "a.jpg", 2), "other bytes");
    assert!(!fs.confirms_absence("없음", "a.jpg", 1), "no folder");
    std::os::unix::fs::symlink("a.jpg", dir.join("b.jpg")).unwrap();
    assert!(fs.absent_names("폴더", &names).is_err());
    std::fs::remove_file(dir.join("b.jpg")).unwrap();
    std::fs::write(dir.join("B.JPG"), b"xx").unwrap();
    #[cfg(target_os = "linux")]
    assert!(fs.absent_names("폴더", &names).is_err());
    std::fs::remove_file(dir.join("B.JPG")).unwrap();
    assert!(fs.confirms_absence("폴더", "b.jpg", 2));
    std::fs::remove_file(root.path().join(ARCHIVE_SENTINEL)).unwrap();
    assert!(!fs.confirms_absence("폴더", "b.jpg", 2), "no sentinel");
    assert!(fs.absent_names("폴더", &names).is_err());
}

#[test]
fn archive_preserves_spelling_reopens_and_refuses_aliases() {
    let root = tempfile::TempDir::new().unwrap();
    let id = Uuid::new_v4();
    let archive = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: id,
        require_mount: false,
    };
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), id.to_string()).unwrap();
    let payload = b"original";
    let identity = hash_bytes(payload).unwrap();
    let folder = "사진-Cafe\u{301}";
    let filename = "か\u{3099}そ\u{3099}う-照片-ガ.jpg";
    let publish = |folder: &str, filename: &str| {
        archive.publish(PublicationRequest {
            archive_uuid: id,
            folder,
            filename,
            payload,
            identity: &identity,
            candidates: &[],
        })
    };
    let guard = publish(folder, filename).unwrap();
    let recorded = guard.published().clone();
    assert_eq!(
        archive.photo_bytes(folder, filename, &identity).unwrap(),
        payload
    );
    assert!(
        archive
            .photo_bytes(folder, filename, &hash_bytes(b"tampered").unwrap())
            .is_err()
    );
    assert!(
        archive
            .photo_bytes(folder, "missing.jpg", &identity)
            .is_err()
    );
    assert!(
        archive
            .photo_bytes(folder, "../outside", &identity)
            .is_err()
    );
    assert_eq!(recorded.filename, filename);
    drop(guard);
    archive
        .reopen_publication(id, folder, &identity, &recorded)
        .unwrap()
        .verify()
        .unwrap();
    assert!(publish("사진-CAFÉ", filename).is_err());
    assert!(publish(folder, "がぞう-照片-ガ.JPG").is_err());
    assert!(publish("untouched", "LPT³.jpg").is_err());
    assert!(!root.path().join("untouched").exists());
    assert_eq!(
        std::fs::read_dir(root.path().join(folder)).unwrap().count(),
        1
    );
    assert_eq!(
        std::fs::read(root.path().join(folder).join(filename)).unwrap(),
        payload
    );
}

#[test]
fn exact_candidate_takes_precedence_over_profile_folder_order() {
    let root = tempfile::TempDir::new().unwrap();
    let payload = b"exact candidate";
    std::fs::write(root.path().join("a.jpg"), payload).unwrap();
    std::fs::write(root.path().join("candidate.jpg"), payload).unwrap();
    let directory = directory(root.path()).unwrap();
    let archive = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: Uuid::new_v4(),
        require_mount: false,
    };
    std::fs::write(
        root.path().join(ARCHIVE_SENTINEL),
        archive.archive_uuid.to_string(),
    )
    .unwrap();
    let verified = archive.verified_root(archive.archive_uuid).unwrap();
    let found = archive
        .matching(
            &verified,
            &directory,
            &hash_bytes(payload).unwrap(),
            &[ArchiveCandidate {
                filename: "candidate.jpg".into(),
                source: "catalog".into(),
            }],
        )
        .unwrap()
        .unwrap();
    assert_eq!(found.filename, "candidate.jpg");
    assert_eq!(found.adoption_source.as_deref(), Some("catalog"));
}

#[test]
fn the_archive_names_one_server_and_a_damaged_name_is_nobodys() {
    let root = tempfile::TempDir::new().unwrap();
    let archive = FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: Uuid::new_v4(),
        require_mount: false,
    };
    assert!(archive.owner().is_err(), "this is not the archive");
    assert!(archive.belongs_to(Uuid::new_v4()).is_err());
    std::fs::write(
        root.path().join(ARCHIVE_SENTINEL),
        archive.archive_uuid.to_string(),
    )
    .unwrap();
    assert_eq!(archive.owner().unwrap(), None);
    for server in [Uuid::new_v4(), Uuid::new_v4()] {
        archive.belongs_to(server).unwrap();
        assert_eq!(archive.owner().unwrap(), Some(server));
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    for damage in ["", "somebody", &"x".repeat(500)] {
        std::fs::write(root.path().join(ARCHIVE_OWNER), damage).unwrap();
        assert_eq!(archive.owner().unwrap(), Some(Uuid::nil()));
    }
}
