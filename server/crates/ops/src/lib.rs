//! Native deployment operations. Secrets stay in protected files and failures are bounded.

pub mod backup;
pub mod config;
pub mod contracts;
pub mod filesystem;
#[cfg(feature = "library-sync")]
pub mod library_sync;
pub mod observation;
pub mod probes;
pub mod process;
pub mod secrets;
pub mod update;
