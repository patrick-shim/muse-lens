//! Native deployment operations. Secrets stay in protected files and failures are bounded.
pub mod base;
pub mod beginning;
pub mod readiness;

pub mod archive_owner;
pub mod backup;
pub mod observation;
pub mod update;
