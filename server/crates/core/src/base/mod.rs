//! What everything here uses: errors and refusals with their words, time, limits and exact JSON.
pub mod canonical;
pub mod contract;
pub mod error;
pub mod features;
pub mod hours;
pub(crate) mod identity;
pub mod limits;
pub(crate) mod misfit;
pub(crate) mod product;
pub mod reasons;
pub mod refusals;
pub mod retry;
pub mod security;
pub mod situations;
pub(crate) mod timestamp;
pub mod zone;
