//! Portable client orchestration; native browser and inference are explicit IPC ports.
pub mod alive;
pub mod api;
pub mod bootstrap;
pub mod browser;
pub mod campaign;
pub mod caption_home;
pub mod caption_routing;
pub mod caption_server;
pub mod captions;
pub mod cooldown;
pub mod detector;
pub mod error;
pub mod former;
pub mod host_files;
pub mod journal;
#[cfg(unix)]
pub mod launchd;
pub mod lease;
pub mod machine;
mod make_way;
pub mod media;
pub mod pace;
pub mod pacing;
mod person;
pub mod photo_trial;
pub mod pipe;
pub mod platform;
pub mod power;
pub mod profile_admin;
pub mod progress;
pub mod recovery;
pub mod runtime;
pub mod saved_runs;
pub mod server_address;
pub mod shown;
pub mod strict_json;
// Most of its users are tests that need Unix sockets.
#[cfg(test)]
#[cfg_attr(windows, allow(dead_code))]
pub(crate) mod test_http;
pub mod trace;
pub mod update;
pub mod wake;
