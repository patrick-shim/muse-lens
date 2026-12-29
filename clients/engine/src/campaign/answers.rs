//! What an answer of the server has to be before the journal counts it.
use super::*;

pub(super) fn accept_terminal_state(state: &str) -> Result<()> {
    if state == "cancelled" {
        return Err(Error::new(Kind::Cancelled));
    }
    if state != "succeeded" {
        return Err(Error::new(Kind::FailedRecovery));
    }
    Ok(())
}
pub(super) fn accept_status(value: Option<Value>, allowed: &[&str]) -> Result<JobStatusResponse> {
    let result: JobStatusResponse = crate::server::api::typed(value)?;
    if !allowed.contains(&result.status.as_str()) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(result)
}
pub(super) fn validate_receipt(
    record: &crate::records::journal::Record,
    body: Value,
) -> Result<()> {
    use muselens_core::contracts::{
        agents::AgentHeartbeatResponse,
        discovery::{DiscoveryResponse, PostInspectionResponse, PostResumeResponse},
        jobs::{EventBatchResponse, JobHeartbeatResponse, JobStatusResponse},
        media::{UploadContentResponse, UploadInitResponse},
    };
    match record.operation.as_str() {
        "agent.heartbeat" => {
            AgentHeartbeatResponse::decode(body)?;
        }
        "job.heartbeat" => {
            JobHeartbeatResponse::decode(body)?;
        }
        "job.discoveries" => {
            DiscoveryResponse::decode(body)?;
        }
        "post.inspect" => {
            PostInspectionResponse::decode(body)?;
        }
        "post.resume" => {
            PostResumeResponse::decode(body)?;
        }
        "post.seal" => {
            record
                .response_binding
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .validate_response(&body)?;
        }
        "post.defer" => {
            if let Some(binding) = &record.response_binding {
                binding.validate_response(&body)?;
            } else if PostDeferResponse::decode(body)?.state
                != PostDeferResponseState::DeferredError
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        "post.skip" => {
            record
                .response_binding
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .validate_response(&body)?;
        }
        "upload.initialize" => {
            UploadInitResponse::decode(body)?;
        }
        "upload.content" => {
            UploadContentResponse::decode(body)?;
        }
        "job.browser_seal" | "job.fail" | "job.release" => {
            JobStatusResponse::decode(body)?;
        }
        "job.events" => {
            EventBatchResponse::decode(body)?;
        }
        "asset.preflight" | "asset.analysis" => {
            let r: muselens_core::photos::media::AssetReceiptSnapshot =
                muselens_core::contracts::read_answer(body)?;
            r.validate()?;
        }
        _ => return Err(Error::new(Kind::Protocol)),
    }
    Ok(())
}
