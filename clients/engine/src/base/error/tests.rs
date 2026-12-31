use super::*;
use muselens_core::{base::situations::Situation, contracts::updates::APP_TOO_OLD};
#[test]
fn a_server_without_the_shared_pace_has_to_be_updated() {
    let error = Error::http(404, "route_not_found".into());
    assert_eq!(error.kind, Kind::Protocol);
    let error = error.at_operation("pace.ask");
    assert!(error.diagnostic().contains("Update the server first"));
}
#[test]
fn a_full_disk_is_told_as_what_it_is() {
    let full = filesystem(io::Error::from(io::ErrorKind::StorageFull));
    assert_eq!(full.kind, Kind::DiskFull);
    assert_eq!(full.situation(), Situation::DiskFull);
    let other = filesystem(io::Error::from(io::ErrorKind::PermissionDenied));
    assert_eq!(other.kind, Kind::Bootstrap);
    assert_eq!(other.situation(), Situation::FilesUnreadable);
    let crowded = Error::http(429, String::new()).at_http_response(429);
    assert_eq!(crowded.situation(), Situation::ServerBusy);
}
#[test]
fn why_a_run_stands_still_has_a_name() {
    let claim = |code: &str| Error::http(409, code.into()).at_operation("job.claim");
    for (error, situation) in [
        (Error::new(Kind::Login), Situation::SignIn),
        (Error::new(Kind::OtherLogin), Situation::OtherLogin),
        (Error::new(Kind::PageLanguage), Situation::PageLanguage),
        (Error::new(Kind::Restriction), Situation::CheckScreen),
        (Error::new(Kind::Stopped), Situation::Paused),
        (Error::person_check_unavailable(), Situation::DetectorBroken),
        (Error::new(Kind::IncompleteWork), Situation::PostsUnread),
        (
            Error::new(Kind::IncompleteWork).with_page_changed(),
            Situation::PageChanged,
        ),
        (
            Error::http(404, "route_not_found".into()).at_operation("pace.ask"),
            Situation::ServerTooOld,
        ),
        (Error::new(Kind::Transport), Situation::ServerLost),
        (claim("claim_processing"), Situation::ServerBusy),
        (claim("browser_busy"), Situation::OtherComputer),
        (
            Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload),
            Situation::PostsUnread,
        ),
        (claim("profile_already_queued"), Situation::UnfinishedBefore),
        (claim(APP_TOO_OLD), Situation::UpdateRequired),
        (Error::new(Kind::ServerTooOld), Situation::ServerTooOld),
        (claim("claim_archive_disabled"), Situation::StorageOff),
        (claim("claim_archive_unavailable"), Situation::StorageLost),
        (
            Error::grid_route_refusal(GridRouteRefusal::Scroll),
            Situation::ListUnread,
        ),
        (Error::new(Kind::Protocol), Situation::Problem),
    ] {
        assert_eq!(error.situation(), situation, "{}", error.diagnostic());
    }
}
#[test]
fn claim_readiness_codes_are_closed_definite_and_distinguish_waits() {
    for (code, temporary) in [
        ("claim_archive_unavailable", true),
        ("claim_archive_disabled", false),
        ("claim_profile_unavailable", false),
        ("claim_processing", true),
        ("claim_not_due", true),
        ("claim_paused", false),
    ] {
        let error = Error::http(409, code.into()).at_operation("job.claim");
        assert_eq!(error.kind == Kind::Busy, temporary, "{code}");
        assert_eq!(error.retryable(), temporary, "{code}");
        assert!(error.definite());
        assert_eq!(error.claim_readiness(), Some(code));
        assert!(error.message().contains("preserved"));
        assert!(!error.message().contains("required client protocol"));
        assert_eq!(Error::http(409, code.into()).claim_readiness(), None);
        let ambiguous = Error::http(503, code.into()).at_operation("job.claim");
        assert!(!ambiguous.definite());
        assert_eq!(ambiguous.claim_readiness(), None);
    }
    let unknown = Error::http(409, "claim_arbitrary_detail".into()).at_operation("job.claim");
    assert_eq!(unknown.kind, Kind::Protocol);
    assert!(!unknown.definite());
    assert_eq!(unknown.claim_readiness(), None);
}

#[test]
fn claim_conflict_guidance_preserves_the_definite_rejection_boundary() {
    let queued = Error::http(409, "profile_already_queued".to_owned()).at_operation("job.claim");
    assert!(queued.definite());
    assert!(!queued.retryable());
    assert!(
        queued
            .diagnostic()
            .contains("restore the run that owns the profile")
    );

    let waiting = Error::http(409, "campaign_waiting".to_owned()).at_operation("job.claim");
    assert!(waiting.definite());
    assert!(waiting.retryable());
    assert!(waiting.diagnostic().contains("no job ready to claim"));

    let busy = Error::http(409, "browser_busy".to_owned()).at_operation("job.claim");
    assert!(busy.retryable());
    assert!(busy.diagnostic().contains("Check Jobs"));
}

#[test]
fn carousel_history_diagnostics_are_closed_bounded_and_preserve_error_semantics() {
    for (reason, label, message) in [
        (
            CarouselHistoryReason::SafetyLimit,
            "safety_limit",
            "safety limit",
        ),
        (
            CarouselHistoryReason::OrdinalKey,
            "ordinal_key",
            "canonical ordinal key",
        ),
        (
            CarouselHistoryReason::NoneKnown,
            "none_known",
            "known by its name",
        ),
    ] {
        let original = Error::new(Kind::Validation);
        let error = original
            .clone()
            .at_carousel_history(reason, 1, 2, 2)
            .at_carousel_history(CarouselHistoryReason::SafetyLimit, 10, 10, 10)
            .at_local_operation(LocalOperation::PostNavigation);
        let diagnostic = error.diagnostic();
        assert!(diagnostic.starts_with("Local operation carousel_history failed."));
        assert!(diagnostic.contains(message));
        assert!(diagnostic.contains(&format!(
            "reason={label}; slide=1; source_count=2; source_max=2)"
        )));
        assert!(diagnostic.ends_with("Checkpoint retained."));
        assert!(!diagnostic.contains("accepted"));
        assert!(diagnostic.len() < 512);
        assert_eq!(error.kind, original.kind);
        assert_eq!(error.status, original.status);
        assert_eq!(error.code, original.code);
        assert_eq!(error.retryable(), original.retryable());
        assert_eq!(error.definite(), original.definite());
        assert_eq!(
            error.is_deferrable_carousel_history_conflict(),
            reason == CarouselHistoryReason::NoneKnown
        );
        for api in [
            Error::new(Kind::Validation).at_operation("post.resume"),
            Error::new(Kind::Validation).at_stage(ApiStage::Acknowledgement),
            Error::http(422, "invalid_request".into()).at_operation("post.seal"),
            Error::http(503, "service_unavailable".into()).at_operation("post.resume"),
            Error::new(Kind::Protocol)
                .at_operation("post.resume")
                .at_stage(ApiStage::Acknowledgement),
        ] {
            let contextual = api.clone().at_carousel_history(reason, 1, 2, 2);
            assert_eq!(contextual.diagnostic(), api.diagnostic());
            assert_eq!(contextual.kind, api.kind);
            assert_eq!(contextual.status, api.status);
            assert_eq!(contextual.code, api.code);
            assert_eq!(contextual.retryable(), api.retryable());
            assert_eq!(contextual.definite(), api.definite());
            assert!(!contextual.is_deferrable_carousel_history_conflict());
        }
    }
    let maximal = Error::new(Kind::Validation).at_carousel_history(
        CarouselHistoryReason::NoneKnown,
        usize::MAX,
        usize::MAX,
        i64::MAX,
    );
    assert!(
        maximal
            .diagnostic()
            .contains("slide=10000; source_count=10000; source_max=10000")
    );
    for output in [
        maximal.diagnostic(),
        maximal.to_string(),
        format!("{maximal:?}"),
    ] {
        assert!(output.len() < 512);
        assert!(!output.contains("https://"));
        assert!(!output.contains("instagram:"));
    }
}

#[test]
fn explicit_server_cancellation_remains_distinct_from_a_lost_lease() {
    assert_eq!(
        Error::http(410, "cancelled_job".into()).kind,
        Kind::Cancelled
    );
    assert_eq!(
        Error::http(410, "expired_lease".into()).kind,
        Kind::LeaseLost
    );
}

#[test]
fn api_diagnostic_retains_closed_operation_status_code_and_stage() {
    let conflict = Error::http(409, "conflict".into()).at_operation("asset.preflight");
    assert_eq!(conflict.kind, Kind::Conflict);
    assert_eq!(conflict.status, Some(409));
    assert_eq!(conflict.code.as_deref(), Some("conflict"));
    assert!(conflict.definite());
    assert!(!conflict.retryable());
    assert!(
        conflict
            .diagnostic()
            .starts_with("Server rejected asset.preflight (HTTP 409, conflict).")
    );
    let acknowledgement = Error::new(Kind::Protocol)
        .at_operation("asset.preflight")
        .at_stage(ApiStage::Acknowledgement);
    assert!(
        acknowledgement
            .diagnostic()
            .starts_with("asset.preflight failed while validating the server acknowledgement.")
    );
    assert!(!acknowledgement.definite());
    assert_eq!(acknowledgement.status, None);
    let unavailable =
        Error::http(503, "service_unavailable".into()).at_operation("asset.preflight");
    assert!(unavailable.retryable());
    assert!(!unavailable.definite());
    assert!(
        unavailable
            .diagnostic()
            .starts_with("Server could not confirm asset.preflight (HTTP 503,")
    );
}

#[test]
fn api_diagnostic_never_surfaces_unknown_codes_or_operation_text() {
    for code in [
        "private_token_fixture_value",
        "https://private.invalid/?token=fixture",
        "conflict\nPRIVATE_BODY",
    ] {
        let error = Error::http(409, code.into())
            .at_operation("asset.preflight PRIVATE_BODY https://private.invalid/");
        assert_eq!(error.kind, Kind::Protocol);
        assert_eq!(error.status, None);
        assert_eq!(error.code, None);
        assert!(!error.definite());
        for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!diagnostic.contains("private"));
            assert!(!diagnostic.contains("PRIVATE_BODY"));
            assert!(!diagnostic.contains("https://"));
        }
    }
}

#[test]
fn collaborator_verification_keeps_validation_and_explains_the_stop() {
    let error = Error::new(Kind::Validation)
        .at_local_operation(LocalOperation::CollaboratorVerification)
        .at_local_operation(LocalOperation::Publication);
    assert_eq!(error.kind, Kind::Validation);
    assert!(
        error
            .diagnostic()
            .contains("Instagram Collaborators dialog")
    );
    assert!(
        error
            .diagnostic()
            .contains("checkpoint and saved photos are preserved")
    );
}

#[test]
fn local_operation_context_is_innermost_fixed_and_bounded() {
    let operations = [
        (LocalOperation::ProfileGrid, "profile_grid"),
        (LocalOperation::PostNavigation, "post_navigation"),
        (LocalOperation::Publication, "publication"),
        (LocalOperation::MediaObservation, "media_observation"),
        (LocalOperation::CarouselHistory, "carousel_history"),
        (LocalOperation::CarouselSeal, "carousel_seal"),
        (LocalOperation::PhotoDownload, "photo_download"),
        (LocalOperation::OriginalValidation, "original_validation"),
        (LocalOperation::ImageAnalysis, "image_analysis"),
        (LocalOperation::ReceiptVerification, "receipt_verification"),
        (LocalOperation::RuntimeReadiness, "runtime_readiness"),
        (LocalOperation::RecoveryScan, "recovery_scan"),
    ];
    for kind in [
        Kind::Bootstrap,
        Kind::Protocol,
        Kind::Validation,
        Kind::Conflict,
        Kind::Grid,
        Kind::Media,
        Kind::Transport,
        Kind::Busy,
        Kind::Service,
        Kind::Cancelled,
        Kind::LeaseLost,
        Kind::PostFailureCeiling,
        Kind::IncompleteWork,
    ] {
        for (operation, label) in operations {
            let original = Error::new(kind);
            let contextual = original
                .clone()
                .at_local_operation(operation)
                .at_local_operation(LocalOperation::PostNavigation);
            assert_eq!(contextual.kind, original.kind);
            assert_eq!(contextual.status, original.status);
            assert_eq!(contextual.code, original.code);
            assert_eq!(contextual.retryable(), original.retryable());
            assert_eq!(contextual.definite(), original.definite());
            assert_eq!(
                contextual.diagnostic(),
                format!("Local operation {label} failed. {}", original.message())
            );
            assert!(contextual.diagnostic().len() < 512);
        }
    }
}

#[test]
fn api_context_takes_precedence_over_local_operation_in_either_order() {
    for original in [
        Error::http(422, "invalid_request".into()).at_operation("asset.analysis"),
        Error::http(503, "service_unavailable".into()).at_operation("asset.analysis"),
        Error::http(409, "PRIVATE_RESPONSE_BODY".into()),
        Error::new(Kind::Protocol)
            .at_operation("asset.analysis")
            .at_stage(ApiStage::Acknowledgement),
        Error::new(Kind::Transport)
            .at_operation("upload.content")
            .at_stage(ApiStage::Transport),
    ] {
        for operation in [
            LocalOperation::ImageAnalysis,
            LocalOperation::ReceiptVerification,
            LocalOperation::RuntimeReadiness,
            LocalOperation::RecoveryScan,
        ] {
            let contextual = original.clone().at_local_operation(operation);
            assert_eq!(contextual.diagnostic(), original.diagnostic());
            assert_eq!(contextual.kind, original.kind);
            assert_eq!(contextual.status, original.status);
            assert_eq!(contextual.code, original.code);
            assert_eq!(contextual.retryable(), original.retryable());
            assert_eq!(contextual.definite(), original.definite());
            assert!(contextual.diagnostic().len() < 512);
            assert!(!contextual.diagnostic().contains(operation.label()));
            assert!(!format!("{contextual:?}").contains("PRIVATE_RESPONSE_BODY"));
        }
    }
    let local_first = Error::new(Kind::Protocol)
        .at_local_operation(LocalOperation::CarouselSeal)
        .at_operation("post.seal")
        .at_stage(ApiStage::Acknowledgement);
    assert_eq!(
        local_first.diagnostic(),
        Error::new(Kind::Protocol)
            .at_operation("post.seal")
            .at_stage(ApiStage::Acknowledgement)
            .diagnostic()
    );
}

#[test]
fn local_context_does_not_retain_underlying_validation_payloads() {
    let error = Error::from(muselens_core::Error::invalid(
        "https://private.invalid/?token=PRIVATE_TOKEN /PRIVATE_PATH SHA256_PRIVATE_BODY",
    ))
    .at_local_operation(LocalOperation::OriginalValidation);
    for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
        assert!(!output.contains("https://"));
        assert!(!output.contains("PRIVATE"));
        assert!(!output.contains("token="));
        assert!(output.len() < 512);
    }
    assert!(
        error
            .diagnostic()
            .starts_with("Local operation original_validation failed.")
    );
}
