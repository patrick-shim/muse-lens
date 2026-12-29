//! Why an app gets no job now, in words that this app knows.
use muselens_core::{Error, base::refusals::Refusal, contracts::jobs::ClaimRequest};

pub(super) fn too_old(message: &str) -> Error {
    Error::refused(Refusal::AppTooOld, message)
}

pub(super) fn claim_conflict(request: &ClaimRequest, why: Refusal, message: &str) -> Error {
    let refused = Error::refused(why, message);
    if request.capabilities["claim_conflict_reasons"] == true {
        refused
    } else {
        refused.with_code(Refusal::PlacesTaken.code())
    }
}

pub(super) fn claim_readiness_conflict(request: &ClaimRequest, reason: &str) -> Error {
    let known = match reason {
        "claim_archive_unavailable" => Some((
            Refusal::ArchiveAway,
            "The job's pinned archive is unavailable.",
        )),
        "claim_archive_disabled" => {
            Some((Refusal::ArchiveOff, "The job's pinned archive is disabled."))
        }
        "claim_profile_unavailable" => Some((
            Refusal::ProfileOff,
            "The job's profile is unavailable or disabled.",
        )),
        "claim_processing" => Some((
            Refusal::JobSettling,
            "The job is waiting for server processing.",
        )),
        "claim_not_due" => Some((Refusal::JobNotDue, "The queued job is not due yet.")),
        "claim_paused" => Some((Refusal::JobPaused, "The job is paused.")),
        _ => None,
    };
    let waiting = claim_conflict(
        request,
        Refusal::RunWaiting,
        "The campaign still has unfinished work; retry this claim later.",
    );
    match known {
        Some((why, message)) if request.speaks("claim_readiness_contracts", 1) => {
            Error::refused(why, message)
        }
        Some((why, _)) => waiting.because(why),
        None => waiting,
    }
}

#[cfg(test)]
mod claim_readiness_tests {
    use super::*;
    use muselens_core::contracts::Validate;
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn readiness_reasons_are_negotiated_and_closed() {
        let mut request = ClaimRequest::decode(json!({
            "campaign_id":Uuid::new_v4(),"capabilities":{}
        }))
        .unwrap();
        for reason in [
            "claim_archive_unavailable",
            "claim_archive_disabled",
            "claim_profile_unavailable",
            "claim_processing",
            "claim_not_due",
            "claim_paused",
        ] {
            let refused = claim_readiness_conflict(&request, reason);
            assert_eq!(refused.code, "browser_busy");
            // The reason goes beside the code, so an app that does not know the code has it too.
            assert_eq!(refused.reason().unwrap().code(), reason);
            request.capabilities["claim_conflict_reasons"] = json!(true);
            assert_eq!(
                claim_readiness_conflict(&request, reason).code,
                "campaign_waiting"
            );
            request.capabilities["claim_readiness_contracts"] = json!([2, 1]);
            assert_eq!(claim_readiness_conflict(&request, reason).code, reason);
            assert_eq!(
                claim_readiness_conflict(&request, "private_unknown_reason").code,
                "campaign_waiting"
            );
            request.capabilities = json!({});
        }
        request.capabilities = json!({"claim_readiness_contracts":true});
        assert_eq!(
            claim_readiness_conflict(&request, "claim_paused").code,
            "browser_busy"
        );
    }
}
