//! The bytes of a file and their digests, and how long work goes on when something fails.
pub mod bytes;
#[cfg(any(feature = "decoders", test))]
pub(crate) mod resilience;
