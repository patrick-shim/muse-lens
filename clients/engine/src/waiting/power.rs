//! Keeps the computer awake while there is work, and only then. The screen may turn off.
use crate::{
    base::error::Result,
    platform::{Current, KeepAwake, Platform},
    waiting::{cancellation::Cancellation, wake::Instant},
};
use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// The name that the system shows, for example in `pmset -g assertions`.
const REASON: &str = "Saving photos";
/// Waiting this long is no work any more. Shorter waits are between two pieces of it.
const REST_AFTER: Duration = Duration::from_secs(45);

#[derive(Default)]
struct State {
    request: Option<<Current as Platform>::Awake>,
    working: bool,
    waiting: Option<Instant>,
}
/// The request ends with this value, and with the process.
#[derive(Default)]
pub struct Awake(Mutex<State>);
impl Awake {
    /// For work that lasts as long as the value.
    pub fn working() -> Self {
        let awake = Self::default();
        awake.work();
        awake
    }
    pub fn work(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.waiting = None;
        state.working = true;
        if state.request.is_none() {
            // Without it the work goes on, and continues after a sleep.
            state.request = <Current as Platform>::Awake::hold(REASON);
        }
    }
    /// For waits where only the network, the server or a free place is missing.
    pub async fn wait(&self, seconds: f64, cancel: &Cancellation) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        loop {
            cancel.check()?;
            self.waiting();
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(Duration::from_millis(250))).await;
        }
    }
    fn waiting(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.waiting.get_or_insert_with(Instant::now).elapsed() >= REST_AFTER {
            state.working = false;
            state.request = None;
        }
    }
    #[cfg(test)]
    pub(crate) fn held(&self) -> bool {
        self.0.lock().unwrap().working
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_long_wait_lets_the_computer_sleep_within_a_minute() {
        let awake = Awake::default();
        assert!(!awake.held());
        awake.work();
        for _ in 0..REST_AFTER.as_secs() {
            awake.waiting();
            assert!(awake.held());
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        awake.waiting();
        assert!(!awake.held());
        awake.work();
        assert!(awake.held());
        // The next wait starts from the beginning.
        awake.waiting();
        assert!(awake.held());
        assert!(REST_AFTER < Duration::from_secs(60));
    }
    #[test]
    fn this_system_accepts_the_request() {
        assert!(<Current as Platform>::Awake::hold(REASON).is_some());
    }
}
