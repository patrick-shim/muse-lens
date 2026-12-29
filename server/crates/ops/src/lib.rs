//! Native deployment operations. Secrets stay in protected files and failures are bounded.
pub mod base;
pub mod readiness;

pub mod backup;
#[cfg(feature = "library-sync")]
pub mod library_sync;
pub mod observation;
pub mod update;
