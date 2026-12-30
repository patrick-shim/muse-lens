use super::*;
use sha2::{Digest, Sha256};

#[test]
fn compact_backup_requires_exact_named_family_identity() {
    let mut value = DatabaseState {
        database: "muselens_db".into(),
        server_address: "192.0.2.1".into(),
        server_port: 5432,
        backup_role: "muselens_backup".into(),
        schema_identity: Some(SchemaIdentity {
            epoch: COMPACT_EPOCH.into(),
            baseline_version: 1,
        }),
        migration_ledger: vec![compact_baseline()],
    };
    assert!(validate_schema(&value).is_ok());
    value.migration_ledger[0].sha256 = "wrong".into();
    assert!(validate_schema(&value).is_err());
    value.migration_ledger = vec![compact_baseline()];
    value.backup_role = "muselens_runtime".into();
    assert!(validate_schema(&value).is_err());
    value.backup_role = "muselens_backup".into();
    value.schema_identity = None;
    value.migration_ledger.clear();
    assert!(validate_schema(&value).is_err());
}

fn state() -> DatabaseState {
    DatabaseState {
        database: "muselens_db".into(),
        server_address: "192.0.2.1".into(),
        server_port: 5432,
        backup_role: "muselens_backup".into(),
        schema_identity: Some(SchemaIdentity {
            epoch: COMPACT_EPOCH.into(),
            baseline_version: 1,
        }),
        migration_ledger: vec![compact_baseline()],
    }
}
pub(super) fn manifest() -> BackupManifest {
    BackupManifest {
        format_version: 1,
        created_at: Utc::now(),
        backup_file: "media-proof.dump".into(),
        backup_sha256: "1".repeat(64),
        expected_baseline: compact_baseline(),
        database_state: state(),
        locked_to: None,
        settings: None,
    }
}
#[test]
fn native_manifest_denies_unknown_fields_and_duplicate_identity() {
    let mut value = serde_json::to_value(manifest()).unwrap();
    value["unexpected"] = "private-marker".into();
    assert!(serde_json::from_value::<BackupManifest>(value).is_err());
}

fn publication_fixture(directory: &Directory, name: &str) -> (PendingFile, String, BackupManifest) {
    let payload = b"bounded-backup-publication-fixture";
    let pending = directory.reserve_file(&format!("{name}.partial")).unwrap();
    std::fs::write(pending.path(), payload).unwrap();
    let digest = hex::encode(Sha256::digest(payload));
    let manifest = BackupManifest {
        format_version: 1,
        created_at: Utc::now(),
        backup_file: name.to_owned(),
        backup_sha256: digest.clone(),
        expected_baseline: compact_baseline(),
        database_state: state(),
        locked_to: None,
        settings: None,
    };
    (pending, digest, manifest)
}

#[test]
fn publication_failures_remove_only_the_current_backup_set() {
    for failure in [
        PublicationPhase::Dump,
        PublicationPhase::Checksum,
        PublicationPhase::Manifest,
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let directory = Directory::open(
            &temporary.path().canonicalize().unwrap().join("private"),
            true,
            true,
        )
        .unwrap();
        let unrelated = directory.publish("retained-proof", b"preserve-me").unwrap();
        let name = format!("media-20261031T000000Z-{}.dump", Uuid::new_v4());
        let (pending, digest, manifest) = publication_fixture(&directory, &name);
        let result = publish_backup_set(&directory, pending, &name, &digest, &manifest, |phase| {
            if phase == failure {
                Err(Error::unavailable("Injected publication failure."))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"preserve-me");
        assert!(!directory.path().join(&name).exists());
        assert!(!directory.path().join(format!("{name}.sha256")).exists());
        assert!(
            !directory
                .path()
                .join(format!("{name}.manifest.json"))
                .exists()
        );
        let names: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from("retained-proof")]);
    }
}

#[test]
fn complete_backup_publication_orders_manifest_last() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = Directory::open(
        &temporary.path().canonicalize().unwrap().join("private"),
        true,
        true,
    )
    .unwrap();
    let name = format!("media-20261031T000000Z-{}.dump", Uuid::new_v4());
    let (pending, digest, manifest) = publication_fixture(&directory, &name);
    let mut phases = Vec::new();
    let published = publish_backup_set(&directory, pending, &name, &digest, &manifest, |phase| {
        phases.push(phase);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        phases,
        [
            PublicationPhase::Dump,
            PublicationPhase::Checksum,
            PublicationPhase::Manifest
        ]
    );
    assert!(published.path().exists());
    published.rollback().unwrap();
    assert!(
        std::fs::read_dir(directory.path())
            .unwrap()
            .next()
            .is_none()
    );
}
