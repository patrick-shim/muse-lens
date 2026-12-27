use muselens_core::{
    ErrorKind,
    media::{ArchiveStorage, ArchiveVerificationRequest, PublicationRequest},
};
use muselens_media::{
    bytes::{hash_bytes, hash_reader},
    storage::{FilesystemArchive, StagingStore, UploadPreparation},
};
use std::{
    io::Read,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};
use tempfile::TempDir;
use uuid::Uuid;

fn staging() -> (TempDir, StagingStore, String) {
    let root = TempDir::new().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let id = Uuid::new_v4();
    let key = format!("{}/{}.ready", &id.simple().to_string()[..2], id);
    let store = StagingStore::new(root.path().to_path_buf(), 1024);
    (root, store, key)
}
fn archive() -> (TempDir, FilesystemArchive) {
    let root = TempDir::new().unwrap();
    let uuid = Uuid::new_v4();
    std::fs::write(root.path().join(".instagram-archive-id"), uuid.to_string()).unwrap();
    let staging = root.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let adapter = FilesystemArchive {
        staging_root: staging,
        archive_root: root.path().to_path_buf(),
        archive_uuid: uuid,
        require_mount: false,
    };
    (root, adapter)
}
#[test]
fn streamed_acknowledgement_binds_original_triple_hashes_and_duplicate_bytes() {
    let (root, store, key) = staging();
    let payload = b"a photo's original encoded bytes";
    let identity = hash_bytes(payload).unwrap();
    let UploadPreparation::Writer(mut writer) = store
        .begin(&key, payload.len() as u64, &identity.sha256)
        .unwrap()
    else {
        panic!("A new upload needs a writer")
    };
    writer.write_chunk(&payload[..8]).unwrap();
    writer.write_chunk(&payload[8..]).unwrap();
    assert_eq!(writer.finish().unwrap(), identity);
    assert_eq!(std::fs::read(root.path().join(&key)).unwrap(), payload);
    let UploadPreparation::Existing(duplicate) = store
        .begin(&key, payload.len() as u64, &identity.sha256)
        .unwrap()
    else {
        panic!("A verified ready file must be reused")
    };
    assert_eq!(duplicate, identity);
}
#[test]
fn cancellation_cleans_only_the_owned_partial_file() {
    let (root, store, key) = staging();
    let identity = hash_bytes(b"complete").unwrap();
    let UploadPreparation::Writer(mut writer) = store.begin(&key, 8, &identity.sha256).unwrap()
    else {
        panic!("writer")
    };
    writer.write_chunk(b"part").unwrap();
    drop(writer);
    assert!(!root.path().join(&key).exists());
    let shard = root.path().join(key.split_once('/').unwrap().0);
    assert_eq!(std::fs::read_dir(shard).unwrap().count(), 0);
}
#[test]
fn declared_size_and_hash_fail_without_publishing_ready_state() {
    let (root, store, key) = staging();
    let identity = hash_bytes(b"correct").unwrap();
    let UploadPreparation::Writer(mut writer) = store.begin(&key, 7, &identity.sha256).unwrap()
    else {
        panic!("writer")
    };
    assert!(writer.write_chunk(b"too many bytes").is_err());
    drop(writer);
    assert!(!root.path().join(&key).exists());
    let UploadPreparation::Writer(mut writer) = store.begin(&key, 7, &identity.sha256).unwrap()
    else {
        panic!("writer")
    };
    writer.write_chunk(b"wrong!!").unwrap();
    assert!(writer.finish().is_err());
    assert!(!root.path().join(&key).exists());
}
#[test]
fn concurrent_conflicting_ready_writer_cannot_replace_accepted_bytes() {
    let (root, store, key) = staging();
    let first = hash_bytes(b"first").unwrap();
    let second = hash_bytes(b"other").unwrap();
    let UploadPreparation::Writer(mut a) = store.begin(&key, 5, &first.sha256).unwrap() else {
        panic!("writer")
    };
    let UploadPreparation::Writer(mut b) = store.begin(&key, 5, &second.sha256).unwrap() else {
        panic!("writer")
    };
    a.write_chunk(b"first").unwrap();
    b.write_chunk(b"other").unwrap();
    a.finish().unwrap();
    assert!(b.finish().is_err());
    assert_eq!(std::fs::read(root.path().join(key)).unwrap(), b"first");
}
#[test]
fn staging_rejects_symlink_shards_without_touching_the_target() {
    let (root, store, key) = staging();
    let other = TempDir::new().unwrap();
    let shard = key.split_once('/').unwrap().0;
    symlink(other.path(), root.path().join(shard)).unwrap();
    let identity = hash_bytes(b"bytes").unwrap();
    assert!(store.begin(&key, 5, &identity.sha256).is_err());
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
}
#[test]
fn original_identity_matches_published_file_and_rerun_adopts_existing_path() {
    let (_root, storage) = archive();
    let payload = b"accepted original bytes";
    let identity = hash_bytes(payload).unwrap();
    let mut first = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "first.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    first.verify().unwrap();
    assert!(!first.published().adopted);
    drop(first);
    let mut second = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "unneeded-second.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    assert!(second.published().adopted);
    assert_eq!(second.published().filename, "first.jpg");
    second.verify().unwrap();
    assert!(
        !storage
            .archive_root
            .join("Profile/unneeded-second.jpg")
            .exists()
    );
}
#[test]
fn same_length_path_replacement_invalidates_the_open_descriptor_guard() {
    let (_root, storage) = archive();
    let payload = b"genuine";
    let identity = hash_bytes(payload).unwrap();
    let mut guard = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "photo.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    let path = storage.archive_root.join("Profile/photo.jpg");
    std::fs::remove_file(&path).unwrap();
    std::fs::write(path, b"changed").unwrap();
    assert!(guard.verify().is_err());
}

#[test]
fn replacing_archive_root_refuses_the_original_profile_even_with_matching_sentinel_bytes() {
    let root = TempDir::new().unwrap();
    let archive_root = root.path().join("archive");
    std::fs::create_dir(&archive_root).unwrap();
    let storage = FilesystemArchive {
        staging_root: root.path().join("staging"),
        archive_root,
        archive_uuid: Uuid::new_v4(),
        require_mount: false,
    };
    let sentinel = storage.archive_uuid.to_string();
    std::fs::write(
        storage.archive_root.join(".instagram-archive-id"),
        &sentinel,
    )
    .unwrap();
    let payload = b"genuine";
    let identity = hash_bytes(payload).unwrap();
    let mut guard = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "photo.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();

    let displaced = root.path().join("displaced");
    std::fs::rename(&storage.archive_root, &displaced).unwrap();
    std::fs::create_dir(&storage.archive_root).unwrap();
    std::fs::write(
        storage.archive_root.join(".instagram-archive-id"),
        &sentinel,
    )
    .unwrap();
    std::fs::rename(
        displaced.join("Profile"),
        storage.archive_root.join("Profile"),
    )
    .unwrap();

    assert_eq!(guard.verify().unwrap_err().kind, ErrorKind::Unavailable);
    assert_eq!(
        std::fs::read(storage.archive_root.join("Profile/photo.jpg")).unwrap(),
        payload
    );
}

#[test]
fn replacing_the_sentinel_invalidates_existing_photo_evidence() {
    let (_root, storage) = archive();
    let profile = storage.archive_root.join("Profile");
    std::fs::create_dir(&profile).unwrap();
    let payload = b"genuine";
    std::fs::write(profile.join("photo.jpg"), payload).unwrap();
    let identity = hash_bytes(payload).unwrap();
    let mut guard = storage
        .verify_existing(ArchiveVerificationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            identity: &identity,
            candidates: &[],
        })
        .unwrap()
        .unwrap();

    let sentinel = storage.archive_root.join(".instagram-archive-id");
    std::fs::rename(&sentinel, storage.archive_root.join("displaced-id")).unwrap();
    std::fs::write(&sentinel, storage.archive_uuid.to_string()).unwrap();

    assert_eq!(guard.verify().unwrap_err().kind, ErrorKind::Unavailable);
    assert_eq!(std::fs::read(profile.join("photo.jpg")).unwrap(), payload);
}
#[test]
fn archive_folder_symlink_is_rejected_before_publication() {
    let (_root, storage) = archive();
    let other = TempDir::new().unwrap();
    symlink(other.path(), storage.archive_root.join("Profile")).unwrap();
    let identity = hash_bytes(b"bytes").unwrap();
    assert!(
        storage
            .publish(PublicationRequest {
                archive_uuid: storage.archive_uuid,
                folder: "Profile",
                filename: "photo.jpg",
                payload: b"bytes",
                identity: &identity,
                candidates: &[]
            })
            .is_err()
    );
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
}
#[test]
fn existing_files_are_found_below_other_folders_and_never_through_a_link() {
    let (_root, storage) = archive();
    let payload = b"genuine";
    let identity = hash_bytes(payload).unwrap();
    let find = |folder: &str| {
        storage
            .verify_existing(ArchiveVerificationRequest {
                archive_uuid: storage.archive_uuid,
                folder,
                identity: &identity,
                candidates: &[],
            })
            .map(|found| found.map(|guard| guard.published().filename.clone()))
    };
    let folder = storage.archive_root.join("Someone/2019");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("photo.jpg"), payload).unwrap();
    assert_eq!(find("Someone/2019").unwrap().unwrap(), "photo.jpg");
    assert!(find("Someone").unwrap().is_none());
    assert!(find("Someone/2020").unwrap().is_none());
    assert!(find("").unwrap().is_none());
    std::fs::write(storage.archive_root.join("root.jpg"), payload).unwrap();
    assert_eq!(find("").unwrap().unwrap(), "root.jpg");
    assert!(storage.folder_names("Someone/2020").unwrap().is_empty());
    assert!(
        storage
            .folder_names("Someone/2019")
            .unwrap()
            .contains(&"photo.jpg".to_owned())
    );

    let outside = TempDir::new().unwrap();
    std::fs::create_dir(outside.path().join("2019")).unwrap();
    std::fs::write(outside.path().join("2019/photo.jpg"), payload).unwrap();
    symlink(outside.path(), storage.archive_root.join("Linked")).unwrap();
    std::fs::write(storage.archive_root.join("File"), payload).unwrap();
    for folder in ["Linked", "Linked/2019", "File", "Someone/2019/photo.jpg"] {
        assert!(find(folder).unwrap().is_none(), "{folder}");
    }
    for folder in ["../Someone", "Someone/../Someone", "/Someone"] {
        assert!(find(folder).is_err(), "{folder}");
    }
}
#[test]
fn absent_existing_file_does_not_fabricate_a_retained_binding() {
    let (_root, storage) = archive();
    let identity = hash_bytes(b"bytes").unwrap();
    assert!(
        storage
            .verify_existing(ArchiveVerificationRequest {
                archive_uuid: storage.archive_uuid,
                folder: "Missing",
                identity: &identity,
                candidates: &[]
            })
            .unwrap()
            .is_none()
    );
}
#[test]
fn hashing_a_growing_reader_stops_after_the_expected_size_plus_one() {
    struct Endless {
        read: u64,
    }
    impl Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            buffer.fill(1);
            self.read += buffer.len() as u64;
            Ok(buffer.len())
        }
    }
    let mut reader = Endless { read: 0 };
    assert!(hash_reader(&mut reader, 4096).is_err());
    assert_eq!(reader.read, 4097);
}
#[test]
fn missing_live_archive_directory_is_classified_for_compensation() {
    let (_root, storage) = archive();
    let payload = b"genuine";
    let identity = hash_bytes(payload).unwrap();
    let mut guard = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "photo.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    std::fs::rename(
        storage.archive_root.join("Profile"),
        storage.archive_root.join("displaced"),
    )
    .unwrap();
    assert_eq!(guard.verify().unwrap_err().code, "publication_integrity");
}
#[test]
fn a_live_folder_replaced_by_a_symlink_cannot_reuse_a_guard() {
    let (_root, storage) = archive();
    let payload = b"genuine";
    let identity = hash_bytes(payload).unwrap();
    let mut guard = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "photo.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    let displaced = storage.archive_root.join("displaced");
    std::fs::rename(storage.archive_root.join("Profile"), &displaced).unwrap();
    symlink(displaced, storage.archive_root.join("Profile")).unwrap();
    assert_eq!(guard.verify().unwrap_err().code, "publication_integrity");
}

#[test]
fn restart_reopens_the_exact_published_file_and_disposition() {
    let (root, storage) = archive();
    let payload = b"genuine image bytes";
    let identity = hash_bytes(payload).unwrap();
    let request = || PublicationRequest {
        archive_uuid: storage.archive_uuid,
        folder: "Profile",
        filename: "photo.jpg",
        payload,
        identity: &identity,
        candidates: &[],
    };
    for adopted in [false, true] {
        let expected = storage.publish(request()).unwrap().published().clone();
        assert_eq!(expected.adopted, adopted);
        assert_eq!(
            expected.adoption_source.as_deref(),
            adopted.then_some("profile_folder")
        );
        let reopened = storage
            .reopen_publication(storage.archive_uuid, "Profile", &identity, &expected)
            .unwrap();
        assert_eq!(reopened.published(), &expected);
    }
    let expected = storage.publish(request()).unwrap().published().clone();
    let exact = root.path().join("Profile/photo.jpg");
    let alternate = root.path().join("Profile/other.jpg");
    std::fs::rename(&exact, &alternate).unwrap();
    let attempt =
        || storage.reopen_publication(storage.archive_uuid, "Profile", &identity, &expected);
    assert_eq!(attempt().err().unwrap().code, "publication_integrity");
    assert_eq!(std::fs::read(&alternate).unwrap(), payload);
    assert!(!exact.exists());

    symlink(&alternate, &exact).unwrap();
    assert_eq!(attempt().err().unwrap().code, "publication_integrity");
    std::fs::remove_file(&exact).unwrap();

    std::fs::write(&exact, [0; 19]).unwrap();
    assert_eq!(attempt().err().unwrap().code, "publication_integrity");
    assert_eq!(std::fs::read(exact).unwrap(), [0; 19]);
    assert_eq!(std::fs::read(alternate).unwrap(), payload);
}

#[test]
fn operator_archive_probe_uses_only_the_existing_private_temporary_directory() {
    let (root, storage) = archive();
    let archive_device = std::fs::metadata(root.path()).unwrap().dev();
    let different_device = archive_device ^ 1;
    let directory = root.path().join(".instagram-tmp");
    assert!(storage.probe_archive_durability(different_device).is_err());
    assert!(!directory.exists());
    std::fs::create_dir(&directory).unwrap();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        storage
            .probe_archive_durability(different_device)
            .unwrap_err()
            .kind,
        ErrorKind::Invalid
    );
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(directory.join("keep"), b"existing").unwrap();
    let error = storage
        .probe_archive_durability(archive_device)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Invalid);
    assert!(error.message.contains("separate from the archive"));
    storage.probe_archive_durability(different_device).unwrap();
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
    assert_eq!(std::fs::read(directory.join("keep")).unwrap(), b"existing");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires CAP_SYS_ADMIN in a disposable Linux mount namespace"]
fn nested_archive_bind_mounts_refuse_reads_writes_and_operator_probes() {
    use std::{path::Path, process::Command};

    struct BindMount<'a>(&'a Path);
    impl<'a> BindMount<'a> {
        fn same_path(path: &'a Path) -> Self {
            let first = std::fs::symlink_metadata(path).unwrap();
            assert!(
                Command::new("mount")
                    .args(["--bind", "--"])
                    .arg(path)
                    .arg(path)
                    .status()
                    .unwrap()
                    .success()
            );
            let mount = Self(path);
            let second = std::fs::symlink_metadata(path).unwrap();
            assert_eq!((first.dev(), first.ino()), (second.dev(), second.ino()));
            mount
        }
    }
    impl Drop for BindMount<'_> {
        fn drop(&mut self) {
            assert!(
                Command::new("umount")
                    .arg("--")
                    .arg(self.0)
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }

    let (root, storage) = archive();
    let different_device = std::fs::metadata(root.path()).unwrap().dev() ^ 1;
    let payload = b"photo bytes";
    let identity = hash_bytes(payload).unwrap();
    let different = b"unpublished";
    let different_identity = hash_bytes(different).unwrap();
    let mut guard = storage
        .publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "photo.jpg",
            payload,
            identity: &identity,
            candidates: &[],
        })
        .unwrap();
    let expected = guard.published().clone();
    let reopen =
        || storage.reopen_publication(storage.archive_uuid, "Profile", &identity, &expected);
    let publish = || {
        storage.publish(PublicationRequest {
            archive_uuid: storage.archive_uuid,
            folder: "Profile",
            filename: "new.jpg",
            payload: different,
            identity: &different_identity,
            candidates: &[],
        })
    };
    let folder = root.path().join("Profile");
    let photo = folder.join("photo.jpg");
    let sentinel = root.path().join(".instagram-archive-id");
    for nested in [&folder, &photo, &sentinel] {
        let _mount = BindMount::same_path(nested);
        assert_eq!(guard.verify().unwrap_err().kind, ErrorKind::Unavailable);
        assert_eq!(reopen().err().unwrap().kind, ErrorKind::Unavailable);
        assert_eq!(publish().err().unwrap().kind, ErrorKind::Unavailable);
        assert!(!folder.join("new.jpg").exists());
    }
    let temporary = root.path().join(".instagram-tmp");
    {
        let _mount = BindMount::same_path(&temporary);
        assert_eq!(publish().err().unwrap().kind, ErrorKind::Unavailable);
        assert_eq!(
            storage
                .probe_archive_durability(different_device)
                .unwrap_err()
                .kind,
            ErrorKind::Unavailable
        );
        assert!(!folder.join("new.jpg").exists());
        assert_eq!(std::fs::read_dir(&temporary).unwrap().count(), 0);
    }
    {
        let _mount = BindMount::same_path(root.path());
        assert_eq!(guard.verify().unwrap_err().kind, ErrorKind::Unavailable);
    }
    guard.verify().unwrap();
    reopen().unwrap();
    storage.probe_archive_durability(different_device).unwrap();
    assert_eq!(std::fs::read(photo).unwrap(), payload);
}
