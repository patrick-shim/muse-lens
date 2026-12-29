//! How long to wait before trying again. Callers decide what may be tried again and
//! when to stop; Instagram's own pace is `pace`, never this.
use std::time::Duration;

/// The wait after a failure that had `before` others in a row before it.
pub fn doubled(first: Duration, longest: Duration, before: u32) -> Duration {
    let factor = 1_u32.checked_shl(before).unwrap_or(u32::MAX);
    first.saturating_mul(factor).min(longest)
}

/// Waits that double with every failure in a row, up to a longest one.
#[derive(Clone, Debug)]
pub struct Backoff {
    first: Duration,
    longest: Duration,
    failures: u32,
}

impl Backoff {
    pub fn new(first: Duration, longest: Duration) -> Self {
        Self {
            first,
            longest,
            failures: 0,
        }
    }
    /// Count one more failure and tell how long to wait after it.
    pub fn next_delay(&mut self) -> Duration {
        let delay = doubled(self.first, self.longest, self.failures);
        self.failures = self.failures.saturating_add(1);
        delay
    }
    pub fn failures(&self) -> u32 {
        self.failures
    }
    /// The work succeeded: the next failure is a first one again.
    pub fn reset(&mut self) {
        self.failures = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(first: u64, longest: u64) -> Backoff {
        Backoff::new(Duration::from_secs(first), Duration::from_secs(longest))
    }

    #[test]
    fn waits_double_up_to_the_longest_and_begin_again_after_success() {
        let mut backoff = seconds(2, 10);
        let waits: Vec<_> = (0..5).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 10, 10]);
        assert_eq!(backoff.failures(), 5);
        backoff.reset();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_delay(), Duration::from_secs(2));
    }

    #[test]
    fn the_longest_wait_also_bounds_a_larger_first_one() {
        let mut backoff = seconds(60, 5);
        assert_eq!(backoff.next_delay(), Duration::from_secs(5));
        assert_eq!(backoff.next_delay(), Duration::from_secs(5));
    }

    #[test]
    fn failures_without_end_stay_at_the_longest_wait() {
        let mut backoff = seconds(1, u64::MAX);
        backoff.failures = u32::MAX - 1;
        for _ in 0..3 {
            assert!(backoff.next_delay() >= Duration::from_secs(u64::from(u32::MAX)));
        }
        let mut backoff = seconds(3, 7);
        for _ in 0..100 {
            assert!(backoff.next_delay() <= Duration::from_secs(7));
        }
        assert_eq!(backoff.next_delay(), Duration::from_secs(7));
    }
}
