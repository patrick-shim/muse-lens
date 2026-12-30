//! The steps from an accepted upload to a photo in the archive, without how each is done.
#[cfg(feature = "decoders")]
pub(crate) mod admission;
pub(crate) mod steps;
pub mod workflow;
