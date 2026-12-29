mod retry;
mod seal;
mod skips;
mod upgrade;
use super::*;
use std::os::unix::fs::MetadataExt;

/// The owner can put an earlier version over a newer one. It may not understand the work
/// that waits, and then the newer one has to find it as it was.
#[test]
fn what_a_newer_version_wrote_is_refused_and_left_as_it_is() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = root.path().canonicalize().unwrap().join("journal.json");
    Journal::open(path.clone())
        .unwrap()
        .begin(Uuid::new_v4(), Some("demo".into()), &"a".repeat(64))
        .unwrap();
    let known: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for change in [json!({"version": 99}), json!({"what_comes_later": true})] {
        let mut newer = known.clone();
        for (name, value) in change.as_object().unwrap() {
            newer[name] = value.clone();
        }
        let bytes = serde_json::to_vec(&newer).unwrap();
        bootstrap::atomic_private(&path, &bytes, true).unwrap();
        let error = Journal::open(path.clone()).err().unwrap();
        assert_eq!(
            error.situation(),
            muselens_core::base::situations::Situation::FilesUnreadable
        );
        assert!(Journal::existing(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
#[test]
fn keys_and_checkpoint_survive_restart() {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let p = dir.path().join("journal.json");
    let j = Journal::open(p.clone()).unwrap();
    let c = Uuid::new_v4();
    j.begin(c, None, &"a".repeat(64)).unwrap();
    let b = json!({"x":1});
    let key = j.key(c, "job.claim", &b).unwrap();
    drop(j);
    let j = Journal::open(p).unwrap();
    assert_eq!(key, j.key(c, "job.claim", &b).unwrap());
    assert!(j.finish(c).is_err());
    j.complete(key).unwrap();
    j.exhausted(c).unwrap();
    j.finish(c).unwrap();
    assert!(j.state().unwrap().campaign.is_none());
}

#[test]
fn read_only_absent_creates_nothing() {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    let p = dir.path().join("absent.json");
    assert!(Journal::existing(&p).unwrap().campaign.is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

fn failed_checkpoint() -> (tempfile::TempDir, Journal, RetryIdentity) {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let journal = Journal::open(root.path().join("journal.json")).unwrap();
    let expected = RetryIdentity {
        campaign_id: Uuid::new_v4(),
        job_id: Uuid::new_v4(),
    };
    journal
        .begin(
            expected.campaign_id,
            Some("fixture_profile".into()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            expected.campaign_id,
            expected.job_id,
            Uuid::new_v4(),
            Utc::now() - chrono::Duration::seconds(60),
        )
        .unwrap();
    (root, journal, expected)
}
