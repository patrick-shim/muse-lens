use super::*;

#[test]
fn observed_profile_total_survives_absence_and_conflicts_stay_unknown() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    assert!(!progress.update(Update::ProfileTotal(None)).unwrap());
    progress.update(Update::ProfileTotal(Some(1234))).unwrap();
    assert_eq!(progress.snapshot().profile_total, Some(1234));
    assert!(!progress.update(Update::ProfileTotal(Some(1234))).unwrap());
    assert!(!progress.update(Update::ProfileTotal(None)).unwrap());
    assert_eq!(progress.snapshot().profile_total, Some(1234));
    progress.update(Update::ProfileTotal(Some(1235))).unwrap();
    assert_eq!(progress.snapshot().profile_total, None);
    progress.update(Update::ProfileTotal(Some(1234))).unwrap();
    assert_eq!(progress.snapshot().profile_total, None);
    let fresh = Progress::new("other_profile", None).unwrap();
    assert_eq!(fresh.snapshot().profile_total, None);
    assert!(
        progress
            .update(Update::ProfileTotal(Some(u64::MAX)))
            .is_err()
    );
}

#[test]
fn confirmed_membership_skips_update_immediately_and_replay_without_double_counting() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress
        .update(Update::Scope {
            total: 433,
            history: 403,
            coverage_closed: false,
            unresolved_count: 28,
            ownership_skipped: &[],
            acquisition_skipped: &[
                AcquisitionSkip {
                    shortcode: "EarlierOne".into(),
                    stage: PostDeferRequestStage::Publication,
                    reason: PostDeferRequestReason::PublicationUnavailable,
                },
                AcquisitionSkip {
                    shortcode: "EarlierTwo".into(),
                    stage: PostDeferRequestStage::Publication,
                    reason: PostDeferRequestReason::PublicationUnavailable,
                },
            ],
            finished: &[],
        })
        .unwrap();
    for index in 0..28 {
        let skip = AcquisitionSkip {
            shortcode: format!("Registered{index}"),
            stage: PostDeferRequestStage::Membership,
            reason: if index % 2 == 0 {
                PostDeferRequestReason::MembershipUnverified
            } else {
                PostDeferRequestReason::MembershipUnavailable
            },
        };
        assert!(
            progress
                .update(Update::AcquisitionSkipped {
                    skip: &skip,
                    unresolved: true
                })
                .unwrap()
        );
        assert!(
            !progress
                .update(Update::AcquisitionSkipped {
                    skip: &skip,
                    unresolved: true
                })
                .unwrap()
        );
        assert_eq!(progress.snapshot().acquisition_skipped_count, index + 3);
        assert_eq!(progress.snapshot().unresolved_count, 27 - index);
    }
    assert_eq!(progress.snapshot().scope_total, Some(433));
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(
        progress.snapshot().phase,
        Phase::NeedsAttention,
        "Skip ACKs alone cannot invent coverage closure"
    );
    assert!(!progress.snapshot().coverage_closed);
}

#[test]
fn acquisition_skip_totals_complete_large_profiles_and_preserve_pending_guards() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    let skips = (0..503)
        .map(|i| AcquisitionSkip {
            shortcode: format!("Post{i}"),
            stage: PostDeferRequestStage::Carousel,
            reason: PostDeferRequestReason::CarouselIncomplete,
        })
        .collect::<Vec<_>>();
    progress
        .update(Update::Scope {
            total: 505,
            history: 2,
            coverage_closed: true,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &skips,
            finished: &[],
        })
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.phase, Phase::Completed);
    assert_eq!(snapshot.acquisition_skipped_count, 503);
    assert_eq!(snapshot.acquisition_skipped.len(), 500);
    let mut pending = snapshot.clone();
    pending.pending = 1;
    assert!(!pending.is_complete());
    let mut malformed = snapshot.clone();
    malformed.acquisition_skipped[0].reason = PostDeferRequestReason::OwnershipUnverified;
    assert!(malformed.validate().is_err());
    let mut duplicate = snapshot.clone();
    duplicate.acquisition_skipped[1] = duplicate.acquisition_skipped[0].clone();
    assert!(duplicate.validate().is_err());
}

#[test]
fn finite_scope_open_coverage_never_reports_completion() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress
        .update(Update::Scope {
            total: 1,
            history: 0,
            coverage_closed: false,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &[],
            finished: &[],
        })
        .unwrap();
    progress
        .update(Update::Post {
            shortcode: "Verified",
            deferred: false,
        })
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
    assert_eq!(progress.snapshot().posts_processed, 1);
    progress
        .update(Update::Scope {
            total: 1,
            history: 0,
            coverage_closed: true,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &[],
            finished: &[],
        })
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::Completed);
}
#[test]
fn discovery_deduplicates_independent_passes_without_inventing_profile_total() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    assert_eq!(progress.snapshot().scope_total, None);
    let codes = vec!["one".into(), "two".into()];
    progress.update(Update::Discovered(&codes)).unwrap();
    assert!(!progress.update(Update::Discovered(&codes)).unwrap());
    assert_eq!(progress.snapshot().discovered, 2);
    assert_eq!(progress.snapshot().profile_total, None);
}

#[test]
fn history_scope_and_deferred_outcomes_cannot_fabricate_completion() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress
        .update(Update::Scope {
            total: 3,
            history: 1,
            coverage_closed: true,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &[],
            finished: &[],
        })
        .unwrap();
    progress
        .update(Update::Post {
            shortcode: "one",
            deferred: false,
        })
        .unwrap();
    progress
        .update(Update::Post {
            shortcode: "two",
            deferred: true,
        })
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
    assert_eq!(progress.snapshot().posts_processed, 1);
    assert_eq!(progress.snapshot().posts_deferred, 1);
    progress
        .update(Update::Post {
            shortcode: "two",
            deferred: false,
        })
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::Completed);
    assert_eq!(progress.snapshot().posts_processed, 2);
}

#[test]
fn analysis_is_per_asset_and_disabled_and_errors_remain_distinct() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    for _ in 0..3 {
        progress
            .update(Update::Analysis {
                asset_id: 1,
                decision: AnalysisDecision::Human,
                disabled: false,
                had_error: false,
            })
            .unwrap();
    }
    progress
        .update(Update::Analysis {
            asset_id: 2,
            decision: AnalysisDecision::Uncertain,
            disabled: false,
            had_error: true,
        })
        .unwrap();
    progress
        .update(Update::Analysis {
            asset_id: 3,
            decision: AnalysisDecision::NoHuman,
            disabled: true,
            had_error: false,
        })
        .unwrap();
    assert_eq!(
        (
            progress.snapshot().human,
            progress.snapshot().uncertain,
            progress.snapshot().non_human,
            progress.snapshot().analysis_disabled,
            progress.snapshot().analysis_errors
        ),
        (1, 1, 0, 1, 1)
    );
    let resumed = Progress::new("fixture_profile", None).unwrap();
    assert_eq!(resumed.snapshot().human, 0);
    assert_eq!(resumed.snapshot().saved, 0);
}

#[test]
fn server_counts_are_authoritative_and_pending_is_never_saved() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress
        .update(Update::Scope {
            total: 0,
            history: 0,
            coverage_closed: true,
            unresolved_count: 0,
            ownership_skipped: &[],
            acquisition_skipped: &[],
            finished: &[],
        })
        .unwrap();
    progress
        .update(Update::Processing(&ProcessingCounts {
            succeeded: 2,
            filtered: 1,
            pending: 1,
            failed: 0,
            total: 4,
        }))
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
    assert_eq!(progress.snapshot().saved, 2);
    assert_eq!(progress.snapshot().pending, 1);
    progress
        .update(Update::Processing(&ProcessingCounts {
            succeeded: 3,
            filtered: 1,
            pending: 0,
            failed: 0,
            total: 4,
        }))
        .unwrap();
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::Completed);
}

#[test]
fn strict_snapshot_refuses_coercion_unknown_fields_and_impossible_counts() {
    let progress = Progress::new("fixture_profile", None).unwrap();
    let value = serde_json::to_value(progress.snapshot()).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 19);
    for (key, bad) in [
        ("human", serde_json::json!(1.0)),
        ("phase", serde_json::json!("unknown")),
        ("extra", serde_json::json!(0)),
    ] {
        let mut malformed = value.clone();
        malformed[key] = bad;
        assert!(serde_json::from_value::<Snapshot>(malformed).is_err());
    }
    let mut snapshot = progress.snapshot().clone();
    snapshot.posts_processed = 1;
    assert!(snapshot.validate().is_err());
    snapshot.posts_processed = 0;
    snapshot.analysis_errors = 1;
    assert!(snapshot.validate().is_err());
    snapshot.analysis_errors = 0;
    snapshot.phase = Phase::Completed;
    assert!(snapshot.validate().is_err());
    for key in [
        "history_terminal",
        "posts_processed",
        "posts_deferred",
        "posts_left",
        "human",
        "uncertain",
        "non_human",
        "analysis_disabled",
        "analysis_errors",
    ] {
        let mut malformed = value.clone();
        malformed[key] = serde_json::json!(u64::MAX);
        let snapshot: Snapshot = serde_json::from_value(malformed).unwrap();
        assert!(snapshot.validate().is_err());
    }
}

#[test]
fn what_an_earlier_run_took_counts_before_it_is_passed_once_more() {
    let earlier = ["New1".to_owned(), "New2".to_owned()];
    let scope = |finished| Update::Scope {
        total: 5,
        history: 1,
        coverage_closed: true,
        unresolved_count: 0,
        ownership_skipped: &[],
        acquisition_skipped: &[],
        finished,
    };
    let post = |shortcode, deferred| Update::Post {
        shortcode,
        deferred,
    };
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress.update(scope(&earlier)).unwrap();
    assert_eq!(progress.snapshot().posts(), Some((3, 5)));
    // The oldest is opened first.
    progress.update(post("Old2", false)).unwrap();
    assert_eq!(progress.snapshot().posts(), Some((4, 5)));
    // The list is read once more, and then they are passed.
    progress.update(scope(&earlier)).unwrap();
    progress.update(post("New2", false)).unwrap();
    assert_eq!(progress.snapshot().posts(), Some((4, 5)));
    // One of them lost a photo since, and could not be opened again.
    progress.update(post("New1", true)).unwrap();
    assert_eq!(progress.snapshot().posts(), Some((3, 5)));
    assert_eq!(progress.snapshot().posts_deferred, 1);
}

fn scope(total: i64, finished: &[String]) -> Update<'_> {
    Update::Scope {
        total,
        history: 2,
        coverage_closed: true,
        unresolved_count: 0,
        ownership_skipped: &[],
        acquisition_skipped: &[],
        finished,
    }
}
/// What a visit leaves to the next job is no part of it: the visit is complete without them.
#[test]
fn posts_that_a_visit_leaves_are_not_of_its_scope() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress.update(scope(7, &[])).unwrap();
    let taken = Update::Post {
        shortcode: "one",
        deferred: false,
    };
    progress.update(taken).unwrap();
    let left: Vec<String> = ["two", "three", "four", "five"].map(Into::into).into();
    assert!(progress.update(Update::Left(&left[..1])).unwrap());
    assert_eq!(progress.snapshot().posts(), Some((3, 6)));
    assert!(progress.update(Update::Left(&left)).unwrap());
    // Said once more, a post is left once.
    assert!(!progress.update(Update::Left(&left[1..3])).unwrap());
    assert_eq!(progress.snapshot().posts(), Some((3, 3)));
    assert_eq!(progress.snapshot().posts_deferred, 0);
    // The list is read again, and the server counts them as before.
    assert!(!progress.update(scope(7, &[])).unwrap());
    assert_eq!(progress.snapshot().scope_total, Some(3));
    progress
        .update(Update::Finished { successful: true })
        .unwrap();
    assert_eq!(progress.snapshot().phase, Phase::Completed);
    // The app hears how many wait for the next visit, and nothing of it where there is none.
    let frame = serde_json::to_value(progress.snapshot()).unwrap();
    assert_eq!(frame["posts_left"], 4);
    let plain = Progress::new("fixture_profile", None).unwrap();
    let frame = serde_json::to_value(plain.snapshot()).unwrap();
    assert!(frame.get("posts_left").is_none());
}
/// A post that waited for a later run and is left after all waits no more.
#[test]
fn a_post_that_is_left_is_counted_as_nothing_else() {
    let mut progress = Progress::new("fixture_profile", None).unwrap();
    progress.update(scope(4, &[])).unwrap();
    for (shortcode, deferred) in [("one", false), ("two", true)] {
        let post = Update::Post {
            shortcode,
            deferred,
        };
        progress.update(post).unwrap();
    }
    let left: Vec<String> = vec!["two".into()];
    progress.update(Update::Left(&left)).unwrap();
    let now = progress.snapshot();
    assert_eq!((now.posts_processed, now.posts_deferred), (1, 0));
    assert_eq!(now.posts(), Some((3, 3)));
    // More than the job has cannot be left.
    let many: Vec<String> = ["three", "four"].map(Into::into).into();
    assert!(progress.update(Update::Left(&many)).is_err());
}
