//! A change on the server that is asked for once, however often it has to be sent.
use super::*;
use futures_util::future::BoxFuture;

pub struct Mutation<'a> {
    pub journal: &'a Journal,
    pub run: Uuid,
    pub operation: &'a str,
    pub receipt: &'a Value,
    pub attempts: u32,
    pub backoff: f64,
    pub max_backoff: f64,
    pub guard: Option<MutationGuard<'a>>,
    pub response_binding: Option<ReceiptBinding>,
}
/// Holds the job that a change belongs to. Without it, no change of the job may go out.
pub trait Holds: Sync {
    fn check(&self) -> BoxFuture<'_, Result<()>>;
    /// Ends early when it holds the job no longer.
    fn wait(&self, seconds: f64) -> BoxFuture<'_, Result<()>>;
}
pub enum MutationGuard<'a> {
    Lease(&'a dyn Holds),
    Fence(&'a crate::waiting::cancellation::Cancellation),
}
/// Attempts that a sleep of the computer cost do not count. Only a request that can be
/// called off waits longer for them.
pub(super) struct AfterSleep {
    pauses: wake::Pauses,
    waited: f64,
}
impl AfterSleep {
    /// Without a lease that ends, the caller decides about longer waits.
    const PATIENCE: f64 = 60.0;
    pub(super) fn new() -> Self {
        Self {
            pauses: wake::Pauses::new(),
            waited: 0.0,
        }
    }
    pub(super) fn pause(
        &mut self,
        sent: wake::Mark,
        error: &Error,
        policy: &Mutation,
    ) -> Option<f64> {
        let leased = matches!(policy.guard, Some(MutationGuard::Lease(_)));
        if policy.guard.is_none()
            || !matches!(error.kind, Kind::Transport | Kind::Service)
            || !wake::explains(sent, error)
            || (!leased && self.waited >= Self::PATIENCE)
        {
            return None;
        }
        let pause = self.pauses.next();
        self.waited += pause;
        Some(pause)
    }
}
impl<'a> Mutation<'a> {
    pub(super) fn validate(&self) -> Result<()> {
        if !(1..=11).contains(&self.attempts)
            || !self.backoff.is_finite()
            || !self.max_backoff.is_finite()
            || self.backoff < 0.0
            || self.max_backoff < self.backoff
            || self.max_backoff > 86400.0
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn guarded(mut self, lease: &'a dyn Holds) -> Self {
        self.guard = Some(MutationGuard::Lease(lease));
        self
    }
    pub fn expect_post_seal(mut self, expected: PostSealExpectation) -> Self {
        self.response_binding = Some(ReceiptBinding::PostSeal(expected));
        self
    }
    pub fn fenced(mut self, fence: &'a crate::waiting::cancellation::Cancellation) -> Self {
        self.guard = Some(MutationGuard::Fence(fence));
        self
    }
    /// Nothing is left to ask with the same number. A post that is passed over is asked about anew
    /// later, and a run could not end while its record stays.
    fn is_over(&self, error: &Error) -> bool {
        error.definite() || error.clone().at_operation(self.operation).is_refused_post()
    }
    pub(super) async fn check(&self) -> Result<()> {
        match self.guard {
            Some(MutationGuard::Lease(lease)) => lease.check().await,
            Some(MutationGuard::Fence(fence)) => fence.check(),
            None => Ok(()),
        }
    }
    pub(super) async fn wait(&self, seconds: f64) -> Result<()> {
        match self.guard {
            Some(MutationGuard::Lease(lease)) => lease.wait(seconds).await,
            Some(MutationGuard::Fence(fence)) => fence.wait(seconds).await,
            None => {
                // In short pieces, as every wait: see `pipe/alive.rs`.
                let end = crate::waiting::wake::Instant::now() + Duration::from_secs_f64(seconds);
                loop {
                    let left = end.saturating_duration_since(crate::waiting::wake::Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    tokio::time::sleep(left.min(Duration::from_millis(250))).await;
                }
                Ok(())
            }
        }
    }
}

impl ApiClient {
    pub async fn mutation<T>(
        &self,
        policy: &Mutation<'_>,
        path: &str,
        body: &Value,
        allow_empty: bool,
        accept: impl Fn(Option<Value>) -> Result<T>,
    ) -> Result<T> {
        self.mutation_inner(policy, path, body, allow_empty, accept)
            .await
            .map_err(|error| error.at_operation(policy.operation))
    }
    async fn mutation_inner<T>(
        &self,
        policy: &Mutation<'_>,
        path: &str,
        body: &Value,
        allow_empty: bool,
        accept: impl Fn(Option<Value>) -> Result<T>,
    ) -> Result<T> {
        policy
            .validate()
            .map_err(|error| error.at_stage(ApiStage::Preparation))?;
        policy.check().await?;
        if let Some(binding) = &policy.response_binding {
            if allow_empty {
                return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Preparation));
            }
            binding
                .validate_dispatch(path, body, policy.receipt)
                .map_err(|error| error.at_stage(ApiStage::Preparation))?;
        }
        let key = policy
            .journal
            .bound_key(
                policy.run,
                policy.operation,
                policy.receipt,
                policy.response_binding.as_ref(),
            )
            .map_err(|error| error.at_stage(ApiStage::Recovery))?;
        self.trace("begin",json!({"mutation_id":key}),json!({"operation":trace_operation(path,Some(body)),"phase":"request","outcome":"pending"}),None);
        let mut attempt = 0;
        let mut slept = AfterSleep::new();
        loop {
            policy.check().await?;
            let sent = wake::mark();
            match self
                .request(Method::POST, path, Some(body), Some(key), allow_empty)
                .await
            {
                Ok(value) => {
                    let refused = |error| {
                        let error = self
                            .unread(error, trace_operation(path, Some(body)), key)
                            .at_stage(ApiStage::Acknowledgement);
                        if policy.is_over(&error)
                            && let Err(kept) = policy.journal.complete(key)
                        {
                            return kept.at_stage(ApiStage::Recovery);
                        }
                        error
                    };
                    if let Some(binding) = &policy.response_binding {
                        let value = value
                            .as_ref()
                            .ok_or_else(|| refused(Error::new(Kind::Protocol)))?;
                        binding.validate_response(value).map_err(refused)?;
                    }
                    let accepted = accept(value).map_err(refused)?;
                    policy
                        .journal
                        .complete(key)
                        .map_err(|error| error.at_stage(ApiStage::Recovery))?;
                    self.trace(
                        "end",
                        json!({"mutation_id":key}),
                        json!({"operation":trace_operation(path,Some(body)),"outcome":"accepted"}),
                        None,
                    );
                    return Ok(accepted);
                }
                Err(error) => {
                    if !error.retryable() {
                        if policy.is_over(&error) {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    if let Some(pause) = slept.pause(sent, &error, policy) {
                        policy.wait(pause).await?;
                        continue;
                    }
                    if attempt + 1 >= policy.attempts {
                        if policy.is_over(&error) {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    let delay = wake::retry_after(policy.backoff, policy.max_backoff, attempt);
                    self.trace("retry",json!({"mutation_id":key}),json!({"operation":trace_operation(path,Some(body)),"attempt":attempt+1,"kind":crate::base::trace::kind(error.kind),"unknown_ack":!error.definite()}),None);
                    policy.wait(delay).await?;
                    attempt += 1;
                }
            }
        }
    }
}
