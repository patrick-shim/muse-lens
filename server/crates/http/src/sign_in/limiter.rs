//! Holds back a guesser of the password, and nobody else for long.
use muselens_core::Error;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(crate) struct LoginLimiter {
    state: Mutex<LoginLimitState>,
    attempt_limit: u32,
    window: Duration,
    block: Duration,
}
#[derive(Debug, Default)]
struct LoginLimitState {
    window_started: Option<Instant>,
    attempts: u32,
    blocked_until: Option<Instant>,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct LoginPermit {
    pub(crate) reaches_limit: bool,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum LoginAdmission {
    Allowed(LoginPermit),
    Blocked {
        retry_after: Duration,
        newly_blocked: bool,
    },
}
impl LoginLimiter {
    /// The service has one configured administrator. One process-wide bucket prevents
    /// username/address rotation and keeps attacker-controlled state at constant size.
    pub(crate) fn new(
        attempt_limit: u32,
        window: Duration,
        block: Duration,
    ) -> Result<Self, Error> {
        if attempt_limit < 2 || window.is_zero() || block.is_zero() {
            return Err(Error::invalid("The administration login limit is invalid."));
        }
        Ok(Self {
            state: Mutex::new(LoginLimitState::default()),
            attempt_limit,
            window,
            block,
        })
    }
    fn state(&self) -> Result<std::sync::MutexGuard<'_, LoginLimitState>, Error> {
        self.state
            .lock()
            .map_err(|_| Error::internal("The administration login limit is unavailable."))
    }
    pub(crate) fn admit(&self, now: Instant) -> Result<LoginAdmission, Error> {
        let mut state = self.state()?;
        if let Some(until) = state.blocked_until {
            if until > now {
                return Ok(LoginAdmission::Blocked {
                    retry_after: until.duration_since(now),
                    newly_blocked: false,
                });
            }
            *state = LoginLimitState::default();
        }
        if state
            .window_started
            .is_none_or(|started| now.saturating_duration_since(started) >= self.window)
        {
            state.window_started = Some(now);
            state.attempts = 0;
        }
        if state.attempts >= self.attempt_limit {
            let until = now
                .checked_add(self.block)
                .ok_or_else(|| Error::internal("The administration login limit overflowed."))?;
            state.attempts = 0;
            state.blocked_until = Some(until);
            return Ok(LoginAdmission::Blocked {
                retry_after: self.block,
                newly_blocked: true,
            });
        }
        state.attempts += 1;
        Ok(LoginAdmission::Allowed(LoginPermit {
            reaches_limit: state.attempts == self.attempt_limit,
        }))
    }
    pub(crate) fn failed(
        &self,
        permit: LoginPermit,
        now: Instant,
    ) -> Result<Option<Duration>, Error> {
        if !permit.reaches_limit {
            return Ok(None);
        }
        let mut state = self.state()?;
        if state.attempts < self.attempt_limit
            || state.blocked_until.is_some_and(|until| until > now)
        {
            return Ok(None);
        }
        let until = now
            .checked_add(self.block)
            .ok_or_else(|| Error::internal("The administration login limit overflowed."))?;
        state.attempts = 0;
        state.blocked_until = Some(until);
        Ok(Some(self.block))
    }
    pub(crate) fn succeeded(&self) -> Result<(), Error> {
        *self.state()? = LoginLimitState::default();
        Ok(())
    }
}
pub(crate) fn retry_after_seconds(duration: Duration) -> u64 {
    duration
        .as_secs()
        .saturating_add(u64::from(duration.subsec_nanos() != 0))
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_limit_is_bounded_resets_and_blocks_at_the_configured_threshold() {
        let limiter = LoginLimiter::new(3, Duration::from_secs(10), Duration::from_secs(20))
            .expect("login limiter");
        let now = Instant::now();
        for offset in [0, 1] {
            let LoginAdmission::Allowed(permit) = limiter
                .admit(now + Duration::from_secs(offset))
                .expect("admission")
            else {
                panic!("attempt below the limit must be admitted");
            };
            assert!(
                limiter
                    .failed(permit, now + Duration::from_secs(offset))
                    .expect("failed attempt")
                    .is_none()
            );
        }
        let LoginAdmission::Allowed(threshold) = limiter
            .admit(now + Duration::from_secs(2))
            .expect("threshold admission")
        else {
            panic!("the threshold attempt must be evaluated");
        };
        assert_eq!(
            limiter
                .failed(threshold, now + Duration::from_secs(2))
                .expect("threshold failure"),
            Some(Duration::from_secs(20))
        );
        let LoginAdmission::Blocked {
            retry_after,
            newly_blocked,
        } = limiter
            .admit(now + Duration::from_secs(3))
            .expect("blocked admission")
        else {
            panic!("attempts during the block must be rejected");
        };
        assert!(!newly_blocked);
        assert_eq!(retry_after, Duration::from_secs(19));

        let LoginAdmission::Allowed(permit) = limiter
            .admit(now + Duration::from_secs(23))
            .expect("post-block admission")
        else {
            panic!("attempt after the block must be admitted");
        };
        assert!(!permit.reaches_limit);
        limiter.succeeded().expect("successful login resets limit");
        let LoginAdmission::Allowed(permit) = limiter
            .admit(now + Duration::from_secs(24))
            .expect("post-success admission")
        else {
            panic!("attempt after success must be admitted");
        };
        assert!(!permit.reaches_limit);
    }
}
