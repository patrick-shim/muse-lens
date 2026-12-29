//! Pure worker timing policy; database and archive state remain owned by their callers.
use muselens_core::{Error, ErrorKind, Result};
use std::time::{Duration, Instant};

pub(crate) fn transient_worker_failure(error: &Error) -> bool {
    matches!(error.kind, ErrorKind::Unavailable)
}

pub(crate) fn lease_lost(error: &Error) -> bool {
    error.code == "worker_lease_lost"
}

pub(crate) fn lease_guarded<T>(work: Result<T>, heartbeat: Result<()>) -> Result<T> {
    heartbeat.and(work)
}

pub(crate) fn fenced_transition<T>(transition: Result<T>) -> Result<Option<T>> {
    match transition {
        Ok(value) => Ok(Some(value)),
        Err(error) if lease_lost(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Debug)]
pub(crate) struct BindingCheckSchedule {
    interval: Duration,
    due_at: Option<Instant>,
}
impl BindingCheckSchedule {
    pub(crate) fn new(seconds: u32) -> Self {
        Self {
            interval: Duration::from_secs(u64::from(seconds)),
            due_at: None,
        }
    }
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.due_at.is_none_or(|due_at| now >= due_at)
    }
    pub(crate) fn record_success(&mut self, now: Instant) {
        self.due_at = Some(now + self.interval);
    }
    /// Something failed there, so the next step looks again first.
    #[cfg(feature = "decoders")]
    pub(crate) fn ask(&mut self) {
        self.due_at = None;
    }
}

#[derive(Debug)]
pub(crate) struct LeaseRecoverySchedule {
    safety_delay: Duration,
    due_at: Option<Instant>,
}
impl LeaseRecoverySchedule {
    pub(crate) fn new(lease_seconds: u32, poll_seconds: u32) -> Self {
        Self {
            safety_delay: Duration::from_secs(u64::from(
                lease_seconds.saturating_add(poll_seconds),
            )),
            due_at: None,
        }
    }
    pub(crate) fn record_success(&mut self, now: Instant) {
        self.due_at = Some(now + self.safety_delay);
    }
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.due_at.is_some_and(|due_at| now >= due_at)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BindingCheckSchedule, LeaseRecoverySchedule, fenced_transition, lease_guarded, lease_lost,
        transient_worker_failure,
    };
    use muselens_core::{Error, ErrorKind};
    use std::time::{Duration, Instant};

    #[test]
    fn binding_checks_are_due_initially_and_rearm_only_after_success() {
        let mut schedule = BindingCheckSchedule::new(60);
        let started = Instant::now();
        assert!(schedule.is_due(started));

        schedule.record_success(started);
        assert!(!schedule.is_due(started + Duration::from_secs(59)));
        assert!(schedule.is_due(started + Duration::from_secs(60)));

        assert!(schedule.is_due(started + Duration::from_secs(90)));
        schedule.record_success(started + Duration::from_secs(90));
        assert!(!schedule.is_due(started + Duration::from_secs(149)));
        assert!(schedule.is_due(started + Duration::from_secs(150)));
    }

    #[test]
    fn lease_recovery_rearms_after_startup_and_each_successful_reconciliation() {
        let mut recovery = LeaseRecoverySchedule::new(300, 2);
        let restarted = Instant::now();
        assert!(!recovery.is_due(restarted));
        recovery.record_success(restarted);
        assert!(!recovery.is_due(restarted + Duration::from_secs(301)));
        assert!(recovery.is_due(restarted + Duration::from_secs(302)));

        // An unsuccessful reconciliation leaves the deadline due.
        let recovered = restarted + Duration::from_secs(320);
        assert!(recovery.is_due(recovered));
        recovery.record_success(recovered);
        assert!(!recovery.is_due(recovered + Duration::from_secs(301)));
        assert!(recovery.is_due(recovered + Duration::from_secs(302)));
    }

    #[test]
    fn only_transient_cycle_failures_retry_in_process() {
        assert!(transient_worker_failure(&Error::unavailable("temporary")));
        for code in ["internal", "database_invariant"] {
            assert!(!transient_worker_failure(&Error::new(
                ErrorKind::Internal,
                code,
                "deterministic",
            )));
        }
        for kind in [
            ErrorKind::Invalid,
            ErrorKind::Unauthorized,
            ErrorKind::NotFound,
            ErrorKind::Conflict,
        ] {
            assert!(!transient_worker_failure(&Error::new(
                kind,
                "permanent",
                "permanent"
            )));
        }
    }

    #[test]
    fn heartbeat_failure_wins_when_work_and_heartbeat_both_fail() {
        let work = Err::<(), _>(Error::unavailable("work failed"));
        let heartbeat = Err(Error::lease("worker_lease_lost", "lease expired"));
        let error = lease_guarded(work, heartbeat).unwrap_err();
        assert!(lease_lost(&error));
    }

    #[test]
    fn stale_fence_ends_only_the_superseded_transition() {
        let stale = Err::<String, _>(Error::lease("worker_lease_lost", "stale fence"));
        assert_eq!(fenced_transition(stale).unwrap(), None);

        let deterministic = Err::<String, _>(Error::conflict("bad transition"));
        assert_eq!(
            fenced_transition(deterministic).unwrap_err().kind,
            ErrorKind::Conflict
        );
    }
}
