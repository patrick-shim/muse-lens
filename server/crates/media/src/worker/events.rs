//! The one line that tells why the program ended, and what it was started with.
use super::*;

pub(super) const SERVICE: &str = "muselens-worker";

pub fn invalid_command_event() -> String {
    muselens_logs::Origin::here(SERVICE).failure("invalid_command")
}
pub fn runtime_failure_event(error: &Error) -> String {
    muselens_logs::Origin::here(SERVICE).failure(&error.code)
}
