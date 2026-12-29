//! Portable client orchestration; native browser and inference are explicit IPC ports.
pub mod app;
pub mod base;
pub mod campaign;
pub mod captions;
pub mod instagram;
pub mod pace;
pub mod photos;
pub mod platform;
pub mod records;
pub mod server;
pub mod upkeep;
pub mod waiting;
// Most of its users are tests that need Unix sockets.
#[cfg(test)]
#[cfg_attr(windows, allow(dead_code))]
pub(crate) mod test_http;
