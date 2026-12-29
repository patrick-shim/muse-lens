//! Durable discovery and complete scoped worklists before post traversal.
mod batches;
mod closing;
mod ending;
mod observed;
mod pass;
mod reading;
mod worklist;
use super::{
    Browser, Grid, GridMotion, Observation, ReadinessDeadline, address, settings::Settings,
    way_down::WayDown,
};
use crate::wake::Instant;
use crate::{
    api::{ApiClient, Mutation},
    error::{Error, Kind, Result},
    journal::{Journal, envelope},
    lease::{Lease, lease_body},
    pipe::NativePipe,
    progress::{AcquisitionSkip, Phase, Update},
};
use batches::*;
use ending::*;
use muselens_core::situations::News;
use muselens_core::{
    contracts::{
        discovery::{DiscoveryResponse, MembershipState},
        jobs::{ClaimResponse, EventBatchResponse, JobWorklistResponse, ResumeDiscoveryMode},
    },
    coverage::{ENOUGH_TO_KNOW, LoadedPost, NextStep, Pin, ScanMode, next_step},
};
use observed::*;
use pass::*;
use reading::Reading;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;
use worklist::*;

pub use batches::mutation;
pub use closing::close;
pub use reading::{Begun, discover, goes_on};
pub use worklist::{checkpoint, known, recheck_finalized_checkpoint, reread_after_skips};

pub struct Discovery {
    pub shortcodes: Vec<String>,
    pub ownership_skip_candidates: Vec<String>,
    pub membership_skip_candidates: Vec<String>,
    pub ownership_skipped: Vec<String>,
    pub acquisition_skipped: Vec<AcquisitionSkip>,
    pub scope_total: i64,
    /// The posts that the profile names, until its list is read.
    pub shown_total: i64,
    pub history_terminal: i64,
    pub coverage_closed: bool,
    pub unresolved_count: i64,
    pub(crate) reached_end: bool,
    pub(crate) passes: Vec<PassClosure>,
}
pub(crate) struct PassClosure {
    pub(crate) mode: String,
    pub(crate) pass: i64,
    pub(crate) reload: Option<Uuid>,
    pub(crate) sequence: i64,
    pub(crate) coverage_incomplete: bool,
}

#[cfg(all(test, unix))]
mod tests;
