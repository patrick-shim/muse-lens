//! What a file shows: read, turned upright, and what makes it look like another.
#[cfg(feature = "decoders")]
pub mod decoder;
#[cfg(feature = "decoders")]
pub mod perceptual;
#[cfg(feature = "pictures")]
pub(crate) mod picture;
