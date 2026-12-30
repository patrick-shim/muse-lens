//! Why an app gets no job now.
use muselens_core::{Error, base::refusals::Refusal};

pub(super) fn claim_readiness_conflict(reason: &str) -> Error {
    let (why, message) = match reason {
        "claim_archive_unavailable" => (
            Refusal::ArchiveAway,
            "The job's pinned archive is unavailable.",
        ),
        "claim_archive_disabled" => (Refusal::ArchiveOff, "The job's pinned archive is disabled."),
        "claim_profile_unavailable" => (
            Refusal::ProfileOff,
            "The job's profile is unavailable or disabled.",
        ),
        "claim_processing" => (
            Refusal::JobSettling,
            "The job is waiting for server processing.",
        ),
        "claim_not_due" => (Refusal::JobNotDue, "The queued job is not due yet."),
        "claim_paused" => (Refusal::JobPaused, "The job is paused."),
        _ => (
            Refusal::RunWaiting,
            "The campaign still has unfinished work; retry this claim later.",
        ),
    };
    Error::refused(why, message)
}

#[cfg(test)]
#[test]
fn a_reason_that_is_not_known_says_only_that_the_run_waits() {
    for reason in [
        "claim_archive_unavailable",
        "claim_archive_disabled",
        "claim_profile_unavailable",
        "claim_processing",
        "claim_not_due",
        "claim_paused",
    ] {
        assert_eq!(claim_readiness_conflict(reason).code, reason);
    }
    let private = claim_readiness_conflict("private_unknown_reason");
    assert_eq!(private.code, "campaign_waiting");
}
