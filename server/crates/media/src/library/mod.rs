//! The archive and the records made to agree: the check before a collection, that of the whole archive, and the chores of the server.
#[cfg(feature = "decoders")]
pub mod checks;
pub mod chores;
#[cfg(feature = "decoders")]
pub mod inventory;
#[cfg(feature = "decoders")]
pub mod library_check;
#[cfg(feature = "decoders")]
pub mod library_runs;
#[cfg(feature = "decoders")]
pub(crate) mod nas;
#[cfg(feature = "decoders")]
pub mod profile_check;
#[cfg(feature = "decoders")]
pub mod watch;
