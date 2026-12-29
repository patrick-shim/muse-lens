use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
#[test]
fn mime_family_equivalence_is_narrow() {
    assert!(compatible_mime("image/heif", "image/heic"));
    assert!(compatible_mime("image/heic", "image/heif"));
    assert!(!compatible_mime("image/avif", "image/heic"));
    assert!(!compatible_mime("image/png", "image/jpeg"));
}
#[test]
fn reclamation_keeps_foreign_files_and_never_follows_symlink() {
    let parent = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    let root = parent.path().join("staging");
    bootstrap::private_directory(&root, true).unwrap();
    let outside = parent.path().join("outside");
    bootstrap::private_directory(&outside, true).unwrap();
    let foreign = outside.join("media.part");
    bootstrap::atomic_private(&foreign, b"retained-other-data", false).unwrap();
    symlink(
        &outside,
        root.join(format!("instagram-agent-{}", Uuid::new_v4().simple())),
    )
    .unwrap();
    let own = root.join(format!("instagram-agent-{}", Uuid::new_v4().simple()));
    bootstrap::private_directory(&own, true).unwrap();
    bootstrap::atomic_private(&own.join("media.part"), b"stale-transfer", false).unwrap();
    let obsolete_name = root.join("instagram-agent-deadbeef");
    bootstrap::private_directory(&obsolete_name, true).unwrap();
    bootstrap::atomic_private(
        &obsolete_name.join("media.part"),
        b"unrecognized-format",
        false,
    )
    .unwrap();
    let unknown = root.join("operator-note");
    std::fs::write(&unknown, b"preserve").unwrap();
    reclaim(&root).unwrap();
    let unsafe_root = parent.path().join("PRIVATE_STAGING_ALIAS");
    symlink(&outside, &unsafe_root).unwrap();
    let error = reclaim(&unsafe_root).unwrap_err();
    assert_eq!(error.kind, Kind::Bootstrap);
    assert!(
        error
            .diagnostic()
            .starts_with("Local operation recovery_scan failed.")
    );
    assert!(!error.retryable() && !error.definite());
    for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
        assert!(!output.contains("PRIVATE_STAGING_ALIAS"));
        assert!(!output.contains(parent.path().to_str().unwrap()));
    }
    assert_eq!(std::fs::read(foreign).unwrap(), b"retained-other-data");
    assert!(unknown.exists());
    assert!(!own.exists());
    assert_eq!(
        std::fs::read(obsolete_name.join("media.part")).unwrap(),
        b"unrecognized-format"
    );
    assert_eq!(
        std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777,
        0o700
    );
}
