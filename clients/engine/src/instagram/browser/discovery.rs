//! Durable discovery and complete scoped worklists before post traversal.
mod batches;
mod closing;
mod ending;
mod observed;
mod pass;
mod reading;
mod worklist;
use super::{
    Browser, Grid, GridMotion, Observation, ReadinessDeadline, address, way_down::WayDown,
};
use crate::waiting::wake::Instant;
use crate::{
    app::{
        pipe::NativePipe,
        progress::{AcquisitionSkip, Phase, Update},
    },
    base::error::{Error, Kind, Result},
    pace::{
        permits::Leaves,
        settings::{Settings, mutation},
    },
    records::journal::{Journal, envelope},
    server::{
        api::ApiClient,
        lease::{Lease, lease_body},
    },
};
use batches::*;
use ending::*;
use muselens_core::base::situations::News;
use muselens_core::{
    collection::{
        coverage::{ENOUGH_TO_KNOW, LoadedPost, NextStep, Pin, ScanMode, next_step},
        pace::LISTS_A_DAY,
    },
    contracts::{
        discovery::{DiscoveryResponse, MembershipState},
        jobs::{ClaimResponse, EventBatchResponse, JobWorklistResponse, ResumeDiscoveryMode},
    },
};
use observed::*;
use pass::*;
use reading::Reading;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;
use worklist::*;

pub use closing::close;
pub use pass::{FIRST_POSTS, is_half_a_day, loads};
pub(crate) use reading::may_leave;
pub use reading::{Begun, discover, goes_on};
pub use worklist::{checkpoint, known, recheck_finalized_checkpoint, reread_after_skips};

pub struct Discovery {
    pub shortcodes: Vec<String>,
    pub membership_skip_candidates: Vec<String>,
    pub ownership_skipped: Vec<String>,
    pub acquisition_skipped: Vec<AcquisitionSkip>,
    /// Those of the shortcodes with which the job was through when the list was read.
    pub finished: Vec<String>,
    pub scope_total: i64,
    /// The posts that the profile names, until its list is read.
    pub shown_total: i64,
    pub history_terminal: i64,
    pub coverage_closed: bool,
    pub unresolved_count: i64,
    pub(crate) reached_end: bool,
    /// The visit ends without the rest of the list, which stays open.
    pub(crate) left: bool,
    pub(crate) passes: Vec<PassClosure>,
}
pub(crate) struct PassClosure {
    pub(crate) mode: String,
    pub(crate) pass: i64,
    pub(crate) reload: Option<Uuid>,
    pub(crate) sequence: i64,
    pub(crate) coverage_incomplete: bool,
}

#[cfg(test)]
mod several;
#[cfg(all(test, unix))]
mod tests;
