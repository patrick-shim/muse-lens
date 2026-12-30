//! Client API and administration applications composed from narrow domain ports.
pub mod api;
pub mod base;
pub mod boundary;
pub mod door;
mod health;
mod phones;
pub mod sign_in;
mod speech;
pub mod startup;
pub mod web;
pub mod web_v1;

pub(crate) use base::errors::Refused;
pub use base::errors::{HttpError, HttpResult};
