use super::*;

#[test]
fn pending_states_reject_untrusted_values_without_echoing_them() {
    let error = closed_state("private-untrusted-state".into(), &["publishing"]).unwrap_err();
    assert_eq!(
        error.message,
        "Stored observation facts do not satisfy their contract."
    );
    assert!(!error.message.contains("private"));
}
#[test]
fn person_only_optional_disabled_flag_keeps_historical_validation_strict() {
    assert!(!analysis_disabled(None, true).unwrap());
    assert!(!analysis_disabled(Some(Value::Null), true).unwrap());
    for person_only in [false, true] {
        assert!(!analysis_disabled(Some(json!(false)), person_only).unwrap());
        assert!(analysis_disabled(Some(json!(true)), person_only).unwrap());
        assert!(analysis_disabled(Some(json!(0)), person_only).is_err());
        assert!(analysis_disabled(Some(json!("false")), person_only).is_err());
    }
    assert!(analysis_disabled(None, false).is_err());
    assert!(analysis_disabled(Some(Value::Null), false).is_err());
}
#[test]
fn deferred_ordinals_refuse_invalid_or_truncated_sequence_claims() {
    assert!(validate_ordinals(&[]).is_ok());
    assert!(validate_ordinals(&[1, 3, 10000]).is_ok());
    for ordinals in [&[0][..], &[1, 1], &[2, 1], &[10001]] {
        assert!(validate_ordinals(ordinals).is_err());
    }
    assert!(validate_ordinals(&(1..=10001).collect::<Vec<_>>()).is_err());
    assert!(bounded(MAX_DEFERRED_POSTS + 1, MAX_DEFERRED_POSTS).is_err());
}
#[test]
fn stored_completeness_preserves_absence_and_separates_photo_proof_bounds() {
    let stored = |size, sha512, completeness| {
        StoredByteIdentity::new(size, "a".repeat(64), sha512, "c".repeat(64), completeness)
    };
    let dual = stored(0, None, "legacy_dual_hash").unwrap();
    assert_eq!(serde_json::to_value(&dual).unwrap()["sha512"], Value::Null);
    assert!(dual.image_identity().is_err());
    let complete = stored(0, Some("b".repeat(128)), "complete_triple_hash").unwrap();
    assert!(complete.image_identity().is_err());
    assert!(stored(4, None, "complete_triple_hash").is_err());
    assert!(stored(4, Some("b".repeat(128)), "legacy_dual_hash").is_err());
    assert!(stored(4, Some("x".repeat(128)), "complete_triple_hash").is_err());
    assert!(stored(-1, None, "legacy_dual_hash").is_err());
    assert!(
        stored(
            muselens_core::photos::media::MAX_IMAGE_BYTES as i64 + 1,
            Some("b".repeat(128)),
            "complete_triple_hash"
        )
        .unwrap()
        .image_identity()
        .is_err()
    );
}
#[test]
fn unsupported_historical_paths_stay_outside_the_unchanged_archive_reader() {
    assert!(supported_archive_path(Some("Profile"), "photo.jpg"));
    for (directory, filename) in [
        (None, "photo.jpg"),
        (Some(""), "photo.jpg"),
        (Some("../outside"), "photo.jpg"),
        (Some("Profile"), "CON.jpg"),
        (Some("Profile"), "photo."),
        (Some("Profile"), ".instagram-archive-id"),
    ] {
        assert!(!supported_archive_path(directory, filename));
    }
}
#[test]
fn bounds_refuse_overflow_instead_of_reporting_a_truncated_proof() {
    assert!(bounded(MAX_ROWS, MAX_ROWS).is_ok());
    assert!(bounded(MAX_ROWS + 1, MAX_ROWS).is_err());
    let mut map = BTreeMap::from([("x".to_owned(), u64::MAX)]);
    assert!(increment(&mut map, "x").is_err());
    assert!(counts(json!({"invalid":-1})).is_err());
}
#[test]
fn diagnostic_stages_are_closed_static_labels_without_stored_values() {
    for stage in [
        ObservationStage::ConfigurationDigest,
        ObservationStage::ProfileCounts,
        ObservationStage::RetainedByteBinding,
        ObservationStage::RetainedByteSize,
        ObservationStage::RetainedInstanceConflict,
        ObservationStage::RetainedInstanceCount,
    ] {
        let error = stage_failure(stage);
        assert!(error.message.starts_with("Observation refused: "));
        assert!(error.message.len() < 64);
        assert_eq!(error.kind, muselens_core::ErrorKind::Conflict);
    }
    for predicate in [
        "media_object_identity",
        "byte_size",
        "sha256",
        "sha512",
        "blake3",
        "version_completeness",
        "object_completeness",
    ] {
        let error = retained_failure(predicate);
        assert_ne!(
            error.message,
            stage_failure(ObservationStage::RetainedByteBinding).message
        );
        assert!(error.message.len() < 64);
    }
    assert_eq!(
        retained_failure("UNTRUSTED_STORED_VALUE").message,
        "Observation refused: retained_byte_binding."
    );
}
#[test]
fn policy_requires_the_actual_revision_digest_and_validates_overrides() {
    let config = muselens_core::setup::configuration::default_configuration().unwrap();
    let sha = canonical::sha256(config.as_value()).unwrap();
    let projection = policy(
        config.as_value().clone(),
        &sha,
        &json!({"run":{"post_limit":2}}),
        4,
    )
    .unwrap();
    assert_eq!(projection["run"]["post_limit"], 2);
    assert_eq!(projection["revision_id"], 4);
    assert_eq!(
        projection["processing_policy_sha256"],
        config.analysis_policy().unwrap().policy_sha256
    );
    assert_eq!(
        policy(config.as_value().clone(), &"0".repeat(64), &json!({}), 4)
            .unwrap_err()
            .message,
        "Observation refused: configuration_digest."
    );
    assert!(policy(config.into_value(), &sha, &json!({"not_a_policy":true}), 4).is_err());
}
