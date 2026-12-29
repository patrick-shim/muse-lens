//! Composing the service again until everything it needs is there.
use super::*;

/// First delay before composing again, and the longest one.
pub(super) const RECOVERY_FIRST_DELAY: Duration = Duration::from_secs(2);
pub(super) const RECOVERY_MAX_DELAY: Duration = Duration::from_secs(10);
/// One attempt may not hold the next one back for longer than this.
const RECOVERY_ATTEMPT: Duration = Duration::from_secs(30);
async fn attempt<F>(composition: F) -> Result<axum::Router>
where
    F: Future<Output = Result<axum::Router>>,
{
    tokio::time::timeout(RECOVERY_ATTEMPT, composition)
        .await
        .map_err(|_| Error::unavailable("A required service did not answer in time."))?
}
async fn forward(
    State(current): State<watch::Receiver<axum::Router>>,
    request: Request,
) -> Response {
    let router = current.borrow().clone();
    match router.oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}
/// The router to serve and, while dependencies are missing, the task that replaces it.
pub(super) struct Service {
    pub(super) router: axum::Router,
    pub(super) recovery: Option<tokio::task::JoinHandle<()>>,
}
/// Serve the composed application. While composition fails, serve `waiting`, which
/// admits no business request and says why, and compose again until it succeeds. A
/// composed application stays: its connection pool reconnects by itself.
pub(super) async fn recovering<C, F, W>(
    mut compose: C,
    waiting: W,
    mut backoff: Backoff,
) -> Result<Service>
where
    C: FnMut() -> F + Send + 'static,
    F: Future<Output = Result<axum::Router>> + Send,
    W: Fn(&Error) -> Result<axum::Router> + Send + 'static,
{
    let mut reason = match attempt(compose()).await {
        Ok(router) => {
            return Ok(Service {
                router,
                recovery: None,
            });
        }
        Err(error) => error,
    };
    tracing::warn!(event="composition_waiting",error_type=%reason.code,detail=%reason.message);
    let (current, receiver) = watch::channel(waiting(&reason)?);
    let recovery = tokio::spawn(async move {
        loop {
            tokio::time::sleep(backoff.next_delay()).await;
            match attempt(compose()).await {
                Ok(router) => {
                    tracing::info!(event = "composition_recovered");
                    drop(current.send_replace(router));
                    break;
                }
                Err(error) if error.message != reason.message => {
                    reason = error;
                    tracing::warn!(event="composition_waiting",error_type=%reason.code,detail=%reason.message);
                    if let Ok(router) = waiting(&reason) {
                        drop(current.send_replace(router));
                    }
                }
                Err(_) => {}
            }
        }
        // Keep the channel open: requests read the last router through it.
        current.closed().await;
    });
    Ok(Service {
        router: axum::Router::new().fallback(forward).with_state(receiver),
        recovery: Some(recovery),
    })
}
