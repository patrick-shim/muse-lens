//! Independent fenced heartbeats. Browser/inference waits never own this task.
use crate::{
    base::error::{Error, Kind, Result},
    records::journal::{Journal, envelope},
    server::api::{ApiClient, Holds, Mutation},
    waiting::{
        cancellation::Cancellation,
        wake::{self, Instant},
    },
};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use muselens_core::contracts::jobs::{ClaimResponse, JobHeartbeatResponse};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::{sync::Mutex, task::JoinHandle, time::Duration};
#[derive(Clone, Copy)]
struct HeartbeatRetry {
    retries: u32,
    backoff: f64,
    max_backoff: f64,
}
struct State {
    expiry: DateTime<Utc>,
    fatal: Option<Error>,
    progress: Value,
    pending: Option<Value>,
    /// The last heartbeat got no answer yet, or none at all.
    unanswered: bool,
}
impl Holds for Lease {
    fn check(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(Lease::check(self))
    }
    fn wait(&self, seconds: f64) -> BoxFuture<'_, Result<()>> {
        Box::pin(Lease::wait(self, seconds))
    }
}
pub struct Lease {
    state: Arc<Mutex<State>>,
    stop: Cancellation,
    operator: Cancellation,
    fence: Cancellation,
    task: Option<JoinHandle<()>>,
}
impl Lease {
    pub async fn start(
        api: ApiClient,
        job: ClaimResponse,
        journal: Arc<Journal>,
        operator: Cancellation,
        retries: u32,
        backoff: f64,
        max_backoff: f64,
    ) -> Result<Self> {
        let state = Arc::new(Mutex::new(State {
            expiry: job.lease_expires_at.utc(),
            fatal: None,
            progress: json!({}),
            pending: None,
            unanswered: false,
        }));
        let stop = Cancellation::default();
        let fence = Cancellation::fenced(
            operator.clone(),
            job.lease_expires_at.utc().timestamp_millis(),
        );
        let retry = HeartbeatRetry {
            retries,
            backoff,
            max_backoff,
        };
        let remaining = (job.lease_expires_at.utc() - wake::now())
            .num_milliseconds()
            .max(1000) as f64
            / 1000.0;
        let interval = Duration::from_secs_f64((remaining / 3.0).clamp(1.0, 15.0));
        pulse(&api, &job, &journal, &state, &fence, retry).await?;
        let task_state = state.clone();
        let task_stop = stop.clone();
        let task_operator = operator.clone();
        let task_fence = fence.clone();
        let task = tokio::spawn(async move {
            loop {
                // At once after a sleep: is the lease still ours, and is the server there?
                let (next, slept) = (Instant::now() + interval, wake::mark());
                loop {
                    let left = next.saturating_duration_since(Instant::now());
                    if left.is_zero() || wake::since(slept) {
                        break;
                    }
                    let pause = left.min(Duration::from_secs(1));
                    tokio::select! {_=tokio::time::sleep(pause)=>{},_=task_stop.cancelled()=>return,_=task_operator.cancelled()=>return};
                }
                if task_stop.check().is_err() || task_operator.check().is_err() {
                    return;
                }
                if let Err(error) =
                    pulse(&api, &job, &journal, &task_state, &task_fence, retry).await
                {
                    let fatal = !error.retryable() || wake::now() >= task_state.lock().await.expiry;
                    if fatal {
                        let error = if wake::now() >= task_state.lock().await.expiry {
                            Error::new(Kind::LeaseLost)
                        } else {
                            error
                        };
                        task_state.lock().await.fatal = Some(error);
                        task_fence.cancel();
                        return;
                    }
                }
            }
        });
        let lease = Self {
            state,
            stop,
            operator,
            fence,
            task: Some(task),
        };
        lease.check().await?;
        Ok(lease)
    }
    /// After a sleep this first waits until the server answered again. The heartbeat asks
    /// it, and learns whether the lease still counts.
    pub async fn check(&self) -> Result<()> {
        loop {
            self.operator.check()?;
            {
                let state = self.state.lock().await;
                if let Some(error) = &state.fatal {
                    return Err(error.clone());
                }
                if wake::now() >= state.expiry {
                    return Err(Error::new(Kind::LeaseLost));
                }
            }
            if !wake::away() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    pub fn browser_cancellation(&self) -> Cancellation {
        self.fence.clone()
    }
    pub async fn can_resolve(&self) -> bool {
        let s = self.state.lock().await;
        wake::now() < s.expiry && !s.fatal.as_ref().is_some_and(|e| e.kind == Kind::LeaseLost)
    }
    /// Work that saw the end of the lease first knows only that it ended. This tells why, when
    /// the server gave another reason than that the job is somebody else's.
    pub async fn reason(&self, error: Error) -> Error {
        if error.kind != Kind::LeaseLost {
            return error;
        }
        self.state.lock().await.fatal.clone().unwrap_or(error)
    }
    /// Whether the lease ended without an answer of the server, so nobody took the job over.
    pub async fn unanswered(&self) -> bool {
        self.state.lock().await.unanswered
    }
    /// What the next heartbeat tells of the work. The server keeps only the last word of a run, so
    /// how far the posts are stays in it while an album or the list is read.
    pub async fn progress(&self, mut value: Value) -> Result<()> {
        self.check().await?;
        muselens_core::base::security::reject_sensitive_json(&value)?;
        let mut state = self.state.lock().await;
        for name in ["post", "total"] {
            if value.get(name).is_none()
                && let Some(known) = state.progress.get(name)
            {
                value[name] = known.clone();
            }
        }
        state.progress = value;
        Ok(())
    }
    pub async fn wait(&self, seconds: f64) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        loop {
            self.check().await?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(remaining.min(Duration::from_millis(250))).await;
        }
    }
    pub async fn stop(&mut self) -> Result<()> {
        self.stop.cancel();
        if let Some(mut task) = self.task.take() {
            match tokio::time::timeout(Duration::from_secs(5), &mut task).await {
                Ok(_) => {}
                Err(_) => {
                    task.abort();
                    let _ = task.await;
                    return Err(Error::new(Kind::Transport));
                }
            }
        }
        Ok(())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.stop.cancel();
        self.fence.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
async fn pulse(
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    state: &Mutex<State>,
    fence: &Cancellation,
    retry: HeartbeatRetry,
) -> Result<()> {
    fence.check()?;
    let HeartbeatRetry {
        retries,
        backoff,
        max_backoff,
    } = retry;
    let body = {
        let mut s = state.lock().await;
        s.unanswered = true;
        if s.pending.is_none() {
            s.pending = Some(s.progress.clone());
        }
        let mut b = lease_body(job);
        b["progress"] = s.pending.clone().unwrap_or_else(|| json!({}));
        b
    };
    let receipt = envelope(job.job_id, None, None, &body)?;
    let policy = Mutation {
        journal,
        run: job.run_id,
        operation: "job.heartbeat",
        receipt: &receipt,
        attempts: retries + 1,
        backoff,
        max_backoff,
        guard: None,
        response_binding: None,
    }
    .fenced(fence);
    let heartbeat: Result<JobHeartbeatResponse> = api
        .mutation(
            &policy,
            &format!("/api/v1/jobs/{}/heartbeat", job.job_id),
            &body,
            false,
            crate::server::api::typed,
        )
        .await;
    let mut s = state.lock().await;
    // The lease may also end during the pause before the next try.
    s.unanswered = heartbeat
        .as_ref()
        .is_err_and(|error| error.retryable() || fence.check().is_err());
    let heartbeat = heartbeat?;
    s.expiry = heartbeat.lease_expires_at.utc();
    fence.renew(s.expiry);
    s.pending = None;
    if heartbeat.cancel_requested {
        let error = Error::new(Kind::Cancelled);
        s.fatal = Some(error.clone());
        return Err(error);
    }
    Ok(())
}
pub fn lease_body(job: &ClaimResponse) -> Value {
    json!({"run_id":job.run_id,"lease_token":job.lease_token,"fence_generation":job.fence_generation})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn renewed_fence_uses_latest_confirmed_expiry() {
        let fence =
            Cancellation::fenced(Cancellation::default(), Utc::now().timestamp_millis() + 20);
        fence.renew(Utc::now() + chrono::Duration::seconds(1));
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(fence.check().is_ok());
        fence.cancel();
        assert_eq!(fence.check().unwrap_err().kind, Kind::LeaseLost);
    }
}
