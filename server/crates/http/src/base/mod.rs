//! What every address shares: refusals, the lists of addresses, and that no work is handed out before an update.
pub(crate) mod errors;
pub(crate) mod former;
pub(crate) mod routers;
#[cfg(test)]
pub(crate) mod test_log;
pub mod updates;
