//! A run that starts again, with the old file kept aside.
use super::*;

#[test]
fn retry_archives_exact_old_bytes_then_publishes_resumable_new_target() {
    let (root, journal, expected) = failed_checkpoint();
    let original = fs::read(&journal.path).unwrap();
    let next = journal.prepare_retry(expected, &"b".repeat(64)).unwrap();
    assert_ne!(next, expected.campaign_id);
    let state = journal.state().unwrap();
    let campaign = state.campaign.unwrap();
    assert_eq!(campaign.campaign_id, next);
    assert_eq!(
        campaign.profile_username.as_deref(),
        Some("fixture_profile")
    );
    assert_eq!(campaign.processing_model_manifest, "b".repeat(64));
    assert!(campaign.job.is_none() && !campaign.exhausted && state.records.is_empty());
    let archives = fs::read_dir(root.path().join("retry-recovery"))
        .unwrap()
        .collect::<std::io::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(archives.len(), 1);
    assert_eq!(
        bootstrap::read_regular(&archives[0].path(), 1_048_576, true).unwrap(),
        original
    );
    assert_eq!(archives[0].metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(archives[0].metadata().unwrap().nlink(), 1);
    let reopened = Journal::open(journal.path.clone()).unwrap();
    assert_eq!(
        reopened.state().unwrap().campaign.unwrap().campaign_id,
        next
    );
    assert!(reopened.prepare_retry(expected, &"b".repeat(64)).is_err());
}

#[test]
fn stale_confirmation_and_parking_intent_never_reset_recovery() {
    let (root, journal, expected) = failed_checkpoint();
    let original = fs::read(&journal.path).unwrap();
    assert!(
        journal
            .prepare_retry(
                RetryIdentity {
                    job_id: Uuid::new_v4(),
                    ..expected
                },
                &"a".repeat(64)
            )
            .is_err()
    );
    assert_eq!(fs::read(&journal.path).unwrap(), original);
    assert!(!root.path().join("retry-recovery").exists());
    journal
        .transaction(true, |state| {
            state
                .campaign
                .as_mut()
                .unwrap()
                .job
                .as_mut()
                .unwrap()
                .resolution_intent = Some("park_profile".into());
            Ok(())
        })
        .unwrap();
    let parked = fs::read(&journal.path).unwrap();
    assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
    assert_eq!(fs::read(&journal.path).unwrap(), parked);
}

#[test]
fn completed_archive_before_crash_can_be_retried_without_overwrite() {
    let (root, journal, expected) = failed_checkpoint();
    let original = fs::read(&journal.path).unwrap();
    let archive_root = root.path().join("retry-recovery");
    let identity = Uuid::new_v4();
    let first = publish_archive(&archive_root, &original, identity).unwrap();
    assert!(publish_archive(&archive_root, b"must never overwrite", identity).is_err());
    assert_eq!(fs::read(&first).unwrap(), original);
    assert_eq!(fs::read(&journal.path).unwrap(), original);
    drop(journal);
    let resumed = Journal::open(root.path().join("journal.json")).unwrap();
    resumed.prepare_retry(expected, &"a".repeat(64)).unwrap();
    assert_eq!(fs::read(&first).unwrap(), original);
    assert_eq!(fs::read_dir(&archive_root).unwrap().count(), 2);
}

#[test]
fn partial_archive_is_preserved_and_a_fresh_exclusive_archive_is_used() {
    use std::os::unix::fs::PermissionsExt;
    let (root, journal, expected) = failed_checkpoint();
    let archive_root = root.path().join("retry-recovery");
    fs::create_dir(&archive_root).unwrap();
    fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o700)).unwrap();
    let partial = archive_root.join(format!("failed-{}.json", Uuid::new_v4()));
    fs::write(&partial, b"interrupted private archive").unwrap();
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o600)).unwrap();
    let original = fs::read(&journal.path).unwrap();
    journal.prepare_retry(expected, &"a".repeat(64)).unwrap();
    assert_eq!(fs::read(&partial).unwrap(), b"interrupted private archive");
    let complete = fs::read_dir(archive_root)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .find(|entry| entry.path() != partial)
        .unwrap();
    assert_eq!(fs::read(complete.path()).unwrap(), original);
}

#[test]
fn unsafe_or_unwritable_archive_root_preserves_the_active_checkpoint() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (root, journal, expected) = failed_checkpoint();
    let original = fs::read(&journal.path).unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o700)).unwrap();
    let archive_root = root.path().join("retry-recovery");
    symlink(&outside, &archive_root).unwrap();
    assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
    assert_eq!(fs::read(&journal.path).unwrap(), original);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    fs::remove_file(&archive_root).unwrap();
    fs::create_dir(&archive_root).unwrap();
    fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
    assert_eq!(fs::read(&journal.path).unwrap(), original);
    fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn whose_profile_it_is_gets_asked_until_the_owner_answers_for_that_one() {
    use std::os::unix::fs::PermissionsExt;
    let (root, journal, expected) = failed_checkpoint();
    // As earlier versions wrote it, before anybody had seen the question.
    let file = root.path().join("asked-whose.txt");
    let campaign = expected.campaign_id;
    fs::write(&file, format!("{campaign}\n{campaign} sample.one")).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let of = |campaign, name: &str| {
        let mut job = crate::test_http::claim(campaign);
        job.profile.username = name.into();
        job
    };
    let one = of(expected.campaign_id, "sample.one");
    let two = of(expected.campaign_id, "sample.two");
    let later = of(Uuid::new_v4(), "sample.one");
    // Another job of the same profile, as after a stop, is the same question.
    let again = of(expected.campaign_id, "sample.one");
    assert_ne!(one.job_id, again.job_id);
    // Nobody was asked yet, so there is nothing to answer.
    journal.answer_whose(campaign, "sample.one").unwrap();
    for job in [&one, &two, &later, &again, &one] {
        assert!(!journal.told_whose(job));
        assert!(journal.asks_whose(job).unwrap());
    }
    // One answer is for one profile of one campaign.
    journal.answer_whose(campaign, "sample.one").unwrap();
    for job in [&one, &again] {
        assert!(journal.told_whose(job) && !journal.asks_whose(job).unwrap());
    }
    for job in [&two, &later] {
        assert!(!journal.told_whose(job) && journal.asks_whose(job).unwrap());
    }
    // None of them takes the place of another, or the owner would be asked for ever.
    journal.answer_whose(campaign, "sample.two").unwrap();
    journal
        .answer_whose(later.campaign_id, "sample.one")
        .unwrap();
    for job in [&one, &two, &later] {
        assert!(journal.told_whose(job));
    }
    // The question is open until the last one about the profile was answered.
    assert!(!journal.still_asks_whose("sample.one") && !journal.still_asks_whose("sample"));
    let newest = of(Uuid::new_v4(), "sample.one");
    assert!(journal.asks_whose(&newest).unwrap());
    assert!(journal.still_asks_whose("sample.one") && !journal.still_asks_whose("sample.two"));
    // An earlier version looks for these very lines and finds none, so it asks, too.
    let lines = fs::read_to_string(&file).unwrap();
    assert!(
        !lines
            .lines()
            .any(|line| line == format!("{campaign} sample.two"))
    );
}

/// As it was left on 31 October: a photo was announced and never came, and the server refuses to
/// go on with the run of the earlier detector.
#[test]
fn a_run_of_an_earlier_model_gives_way_to_a_new_one_and_is_kept_aside() {
    let (root, journal, expected) = failed_checkpoint();
    let run = journal
        .state()
        .unwrap()
        .campaign
        .unwrap()
        .job
        .unwrap()
        .run_id;
    // Even with an answer that never came.
    journal.key(run, "post.defer", &json!({"a": 1})).unwrap();
    let original = fs::read(&journal.path).unwrap();
    let old = journal.state().unwrap().campaign.unwrap();
    assert!(journal.begin_anew(Uuid::new_v4(), &"b".repeat(64)).is_err());
    assert_eq!(fs::read(&journal.path).unwrap(), original);
    let next = journal
        .begin_anew(expected.campaign_id, &"b".repeat(64))
        .unwrap();
    let state = Journal::existing(&journal.path).unwrap();
    let campaign = state.campaign.unwrap();
    assert_eq!(campaign.campaign_id, next);
    assert_ne!(next, old.campaign_id);
    assert_eq!(campaign.profile_username, old.profile_username);
    assert_eq!(campaign.processing_model_manifest, "b".repeat(64));
    assert!(campaign.job.is_none() && !campaign.exhausted && state.records.is_empty());
    let kept = fs::read_dir(root.path().join("retry-recovery"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(kept.path()).unwrap(), original);
}
