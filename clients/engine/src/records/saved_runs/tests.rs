use super::*;
use crate::{
    app::bootstrap,
    records::journal::{ActiveJob, Campaign},
};
use std::os::unix::fs::MetadataExt;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

fn directory() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    root
}
fn state(job: bool) -> State {
    State {
        version: 3,
        records: vec![],
        campaign: Some(Campaign {
            campaign_id: Uuid::new_v4(),
            profile_username: Some("fixture_profile".into()),
            exhausted: false,
            processing_model_manifest: "a".repeat(64),
            processing_upgrade: None,
            job: job.then(|| ActiveJob {
                job_id: Uuid::new_v4(),
                run_id: Uuid::new_v4(),
                lease_expires_at: "2026-01-01T00:00:00.000000Z".into(),
                resolution_intent: None,
            }),
        }),
    }
}
fn identity(state: &State) -> Identity {
    let campaign = state.campaign.as_ref().unwrap();
    Identity {
        campaign_id: campaign.campaign_id,
        job_id: campaign.job.as_ref().map(|job| job.job_id),
    }
}
fn seed(root: &Path, state: &State) -> Vec<u8> {
    let bytes = serde_json::to_vec_pretty(state).unwrap();
    bootstrap::atomic_private(&root.join(CURRENT), &bytes, true).unwrap();
    bytes
}
#[test]
fn complete_checkpoint_moves_exact_bytes_and_inode_and_restores_without_execution() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let first = state(true);
    let expected = identity(&first);
    let bytes = seed(&path, &first);
    let original = fs::metadata(path.join(CURRENT)).unwrap();
    owner.save(expected, &first).unwrap();
    assert!(!path.join(CURRENT).exists());
    let saved = path
        .join(SAVED)
        .join(format!("{}.json", expected.campaign_id));
    let moved = fs::metadata(&saved).unwrap();
    assert_eq!((moved.dev(), moved.ino()), (original.dev(), original.ino()));
    assert_eq!(fs::read(&saved).unwrap(), bytes);
    let snapshot = owner.snapshot().unwrap();
    assert!(snapshot.current.campaign.is_none());
    assert_eq!(snapshot.saved.len(), 1);
    owner.restore(expected, &snapshot.saved[0]).unwrap();
    assert!(!saved.exists());
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
    assert_eq!(
        fs::metadata(path.join(CURRENT)).unwrap().ino(),
        original.ino()
    );
    assert!(owner.snapshot().unwrap().saved.is_empty());
}
#[test]
fn only_the_exact_work_is_forgotten() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let first = state(true);
    seed(&path, &first);
    owner.save(identity(&first), &first).unwrap();
    let second = state(true);
    let kept = seed(&path, &second);
    assert!(owner.discard(&state(true)).is_err());
    owner.discard(&first).unwrap();
    assert!(owner.discard(&first).is_err());
    assert_eq!(owner.snapshot().unwrap().saved.len(), 0);
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), kept);
    owner.discard(&second).unwrap();
    assert!(!path.join(CURRENT).exists());
    assert!(owner.discard(&State::default()).is_err());
}
#[test]
fn another_profile_can_be_current_but_restore_cannot_overwrite_it() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let first = state(true);
    let expected = identity(&first);
    let bytes = seed(&path, &first);
    owner.save(expected, &first).unwrap();
    let mut second = state(false);
    second.campaign.as_mut().unwrap().profile_username = Some("another_profile".into());
    let second_bytes = seed(&path, &second);
    assert!(owner.restore(expected, &first).is_err());
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), second_bytes);
    assert_eq!(owner.snapshot().unwrap().saved.len(), 1);
    seed(&path, &State::default());
    owner.restore(expected, &first).unwrap();
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
}
#[test]
fn a_stale_identity_never_moves_current_work() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let original = state(true);
    let expected = identity(&original);
    let bytes = seed(&path, &original);
    for stale in [
        Identity {
            campaign_id: Uuid::new_v4(),
            ..expected
        },
        Identity {
            job_id: None,
            ..expected
        },
        Identity {
            job_id: Some(Uuid::new_v4()),
            ..expected
        },
    ] {
        assert!(owner.save(stale, &original).is_err());
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
    }
}
#[test]
fn run_lock_refuses_a_competing_owner_and_read_only_catalog_does_not_create_files() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let empty = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
    assert!(empty.current.campaign.is_none() && empty.saved.is_empty());
    assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    let owner = OwnedRuns::acquire(&path).unwrap();
    assert!(matches!(OwnedRuns::acquire(&path),Err(error) if error.kind==Kind::Busy));
    assert!(matches!(OwnedRuns::read(&path),Err(error) if error.kind==Kind::Busy));
    drop(owner);
    OwnedRuns::read(&path).unwrap();
}
#[test]
fn crash_boundaries_retain_one_exact_recoverable_checkpoint() {
    for failure in [
        MoveStage::BeforeRename,
        MoveStage::AfterRename,
        MoveStage::AfterDestinationSync,
    ] {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        let expected = identity(&first);
        let bytes = seed(&path, &first);
        assert!(
            owner
                .save_with(expected, &first, |stage| if stage == failure {
                    Err(Error::new(Kind::Stopped))
                } else {
                    Ok(())
                })
                .is_err()
        );
        drop(owner);
        let owner = OwnedRuns::read(&path).unwrap();
        let snapshot = owner.snapshot().unwrap();
        if failure == MoveStage::BeforeRename {
            assert_eq!(
                snapshot.current.campaign.as_ref().unwrap().campaign_id,
                expected.campaign_id
            );
            assert!(snapshot.saved.is_empty());
            assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
        } else {
            assert!(snapshot.current.campaign.is_none());
            assert_eq!(snapshot.saved.len(), 1);
            let saved = path
                .join(SAVED)
                .join(format!("{}.json", expected.campaign_id));
            assert_eq!(fs::read(saved).unwrap(), bytes);
            assert!(owner.save(expected, &first).is_err());
            owner.restore(expected, &snapshot.saved[0]).unwrap();
            assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
        }
    }
}
#[test]
fn source_substitution_and_destination_collision_never_overwrite_other_files() {
    for substitute in [false, true] {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        let expected = identity(&first);
        let bytes = seed(&path, &first);
        let destination = path
            .join(SAVED)
            .join(format!("{}.json", expected.campaign_id));
        let result = owner.save_with(expected, &first, |stage| {
            if stage == MoveStage::BeforeRename {
                if substitute {
                    fs::rename(path.join(CURRENT), path.join("held-original")).unwrap();
                    bootstrap::atomic_private(&path.join(CURRENT), b"replacement", false).unwrap();
                } else {
                    bootstrap::atomic_private(&destination, b"collision", false).unwrap();
                }
            }
            Ok(())
        });
        assert!(result.is_err());
        if substitute {
            assert_eq!(fs::read(path.join("held-original")).unwrap(), bytes);
            assert_eq!(fs::read(path.join(CURRENT)).unwrap(), b"replacement");
        } else {
            assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
            assert_eq!(fs::read(destination).unwrap(), b"collision");
        }
    }
}
#[test]
fn unsafe_names_links_modes_duplicates_and_capacity_fail_closed() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let first = state(true);
    let expected = identity(&first);
    let bytes = seed(&path, &first);
    let outside = directory();
    symlink(outside.path(), path.join(SAVED)).unwrap();
    assert!(owner.save(expected, &first).is_err());
    fs::remove_file(path.join(SAVED)).unwrap();
    fs::hard_link(path.join(CURRENT), path.join("other-link")).unwrap();
    assert!(owner.save(expected, &first).is_err());
    fs::remove_file(path.join("other-link")).unwrap();
    fs::set_permissions(path.join(CURRENT), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(owner.save(expected, &first).is_err());
    fs::set_permissions(path.join(CURRENT), fs::Permissions::from_mode(0o600)).unwrap();
    let directory = owner.saved_directory(true).unwrap().unwrap();
    drop(directory);
    bootstrap::atomic_private(&path.join(SAVED).join("foreign.json"), b"foreign", false).unwrap();
    assert!(owner.snapshot().is_err());
    fs::remove_file(path.join(SAVED).join("foreign.json")).unwrap();
    bootstrap::atomic_private(
        &path
            .join(SAVED)
            .join(format!("{}.json", expected.campaign_id)),
        &bytes,
        false,
    )
    .unwrap();
    assert!(owner.snapshot().is_err());
    fs::remove_file(
        path.join(SAVED)
            .join(format!("{}.json", expected.campaign_id)),
    )
    .unwrap();
    for _ in 0..MAX_SAVED_RUNS {
        let saved = state(false);
        let name = format!("{}.json", identity(&saved).campaign_id);
        bootstrap::atomic_private(
            &path.join(SAVED).join(name),
            &serde_json::to_vec(&saved).unwrap(),
            false,
        )
        .unwrap();
    }
    assert_eq!(owner.snapshot().unwrap().saved.len(), MAX_SAVED_RUNS);
    assert!(matches!(owner.save(expected,&first),Err(error) if error.kind==Kind::SavedRunLimit));
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
}
#[test]
fn a_file_that_was_cut_off_stops_nothing_and_whatever_can_be_read_stays() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    assert_eq!(owner.set_damaged_aside().unwrap(), 0);
    let (good, cut) = (state(true), state(true));
    for run in [&good, &cut] {
        seed(&path, run);
        owner.save(identity(run), run).unwrap();
    }
    let saved = |run| {
        let name = format!("{}.json", identity(run).campaign_id);
        path.join(SAVED).join(name)
    };
    let bytes = fs::read(saved(&cut)).unwrap();
    bootstrap::atomic_private(&saved(&cut), &bytes[..bytes.len() / 2], true).unwrap();
    bootstrap::atomic_private(&path.join(SAVED).join(".DS_Store"), b"finder", false).unwrap();
    for damage in [&b""[..], &[0; 300], b"{\"version\":3,"] {
        bootstrap::atomic_private(&path.join(CURRENT), damage, true).unwrap();
        assert!(owner.snapshot().is_err());
        assert!(owner.set_damaged_aside().unwrap() > 0);
        let snapshot = owner.snapshot().unwrap();
        assert!(snapshot.current.campaign.is_none());
        assert!(snapshot.saved == [good.clone()]);
    }
    // Three times the current one, and one that was saved.
    assert_eq!(fs::read_dir(path.join(ASIDE)).unwrap().count(), 4);
    let newer = br#"{"version":4,"campaign":null,"records":[],"more":1}"#;
    bootstrap::atomic_private(&path.join(CURRENT), newer, true).unwrap();
    assert_eq!(owner.set_damaged_aside().unwrap(), 0);
    assert!(owner.snapshot().is_err());
    assert_eq!(fs::read(path.join(CURRENT)).unwrap(), newer);
}
#[test]
fn restoring_after_empty_current_reclamation_failure_keeps_saved_checkpoint() {
    let fixture = directory();
    let path = fixture.path().canonicalize().unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let first = state(false);
    let expected = identity(&first);
    seed(&path, &first);
    owner.save(expected, &first).unwrap();
    seed(&path, &State::default());
    assert!(
        owner
            .restore_with(expected, &first, |stage| {
                if stage == MoveStage::BeforeRename {
                    Err(Error::new(Kind::Stopped))
                } else {
                    Ok(())
                }
            })
            .is_err()
    );
    let snapshot = owner.snapshot().unwrap();
    assert!(snapshot.current.campaign.is_none());
    assert_eq!(snapshot.saved.len(), 1);
    owner.restore(expected, &snapshot.saved[0]).unwrap();
}

/// Without a profile a claim names every run that is put aside, and the one that asks.
#[test]
fn a_claim_has_room_for_all_of_them() {
    use muselens_core::contracts::{Validate as _, jobs::ClaimRequest};
    let kept = vec![Uuid::new_v4(); MAX_SAVED_RUNS + 1];
    let others = "x".repeat(2_048);
    let body = serde_json::json!({
        "capabilities": {"kept_campaigns": kept, "others": others},
        "browser_preference": "auto", "campaign_id": Uuid::new_v4(), "human_analysis_enabled": true,
    });
    ClaimRequest::decode(body).unwrap();
}
