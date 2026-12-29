//! What ends a wait early: the owner stops, or the lease of the job is over.
use crate::{
    base::error::{Error, Kind, Result},
    waiting::wake::{self, Instant},
};
use chrono::{DateTime, Utc};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI64, Ordering},
};
use tokio::time::Duration;

#[derive(Clone)]
pub struct Cancellation {
    flag: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
    parent: Option<Arc<Cancellation>>,
    expiry: Option<Arc<AtomicI64>>,
}
impl Default for Cancellation {
    fn default() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
            parent: None,
            expiry: None,
        }
    }
}
impl Cancellation {
    pub(crate) fn fenced(parent: Cancellation, expiry: i64) -> Self {
        Self {
            parent: Some(Arc::new(parent)),
            expiry: Some(Arc::new(AtomicI64::new(expiry))),
            ..Self::default()
        }
    }
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
    pub async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.check().is_err() {
                return;
            }
            if let Some(parent) = &self.parent {
                tokio::select! {_=notified=>{},_=Box::pin(parent.cancelled())=>{},_=tokio::time::sleep(Duration::from_millis(100))=>{}}
            } else {
                notified.await;
            }
        }
    }
    pub fn check(&self) -> Result<()> {
        if let Some(parent) = &self.parent {
            parent.check()?;
        }
        if self.flag.load(Ordering::SeqCst)
            || self.expiry.as_ref().is_some_and(|expiry| {
                wake::now().timestamp_millis() >= expiry.load(Ordering::SeqCst)
            })
        {
            return Err(Error::new(if self.expiry.is_some() {
                Kind::LeaseLost
            } else {
                Kind::Stopped
            }));
        }
        Ok(())
    }
    pub async fn wait(&self, seconds: f64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(Duration::from_millis(100))).await;
        }
    }
    pub(crate) fn renew(&self, expiry: DateTime<Utc>) {
        if let Some(confirmed) = &self.expiry {
            confirmed.store(expiry.timestamp_millis(), Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn fence_expiry_and_operator_stop_interrupt_cooperative_backoff() {
        let operator = Cancellation::default();
        let fence = Cancellation::fenced(operator.clone(), Utc::now().timestamp_millis() + 50);
        let error = fence.wait(1.0).await.unwrap_err();
        assert_eq!(error.kind, Kind::LeaseLost);
        let fence = Cancellation::fenced(operator.clone(), Utc::now().timestamp_millis() + 60000);
        operator.cancel();
        assert_eq!(fence.check().unwrap_err().kind, Kind::Stopped);
    }
}
