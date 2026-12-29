//! The one failed job that may be tried again.
use super::State;
use crate::base::error::{Error, Kind, Result};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryIdentity {
    pub campaign_id: Uuid,
    pub job_id: Uuid,
}

pub fn retry_target(state: &State, expected: RetryIdentity) -> Result<&str> {
    let campaign = state
        .campaign
        .as_ref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))?;
    let job = campaign
        .job
        .as_ref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))?;
    if campaign.campaign_id != expected.campaign_id
        || job.job_id != expected.job_id
        || campaign.exhausted
        || job.resolution_intent.is_some()
    {
        return Err(Error::new(Kind::RetryRefused));
    }
    campaign
        .profile_username
        .as_deref()
        .ok_or_else(|| Error::new(Kind::RetryRefused))
}
