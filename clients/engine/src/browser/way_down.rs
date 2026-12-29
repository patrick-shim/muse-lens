//! Whether a request of the page failed since it last grew, so that it may only have stopped loading.
use super::*;
use uuid::Uuid;

/// The app that counts, and how many requests of its pages failed.
pub(super) type FailedRequests = Option<(Uuid, u64)>;
async fn failed_requests(browser: &Browser) -> Result<FailedRequests> {
    match browser.settings.action_pacing.pace() {
        Some(pace) => pace.failed_requests().await,
        None => Ok(None),
    }
}
/// Failed requests on one way down since the page last grew. The growth proves that an
/// earlier failure did not stop the page. A deeper last post does not: the page may have
/// loaded it long before it drew it.
pub(super) struct WayDown {
    pub(super) since: FailedRequests,
    /// The counts at the last two reads. The last one may already include the next load.
    recent: [FailedRequests; 2],
    pub(super) height: f64,
}
impl WayDown {
    /// Before the page is opened.
    pub(super) async fn begin(browser: &Browser) -> Result<Self> {
        let now = failed_requests(browser).await?;
        Ok(Self {
            since: now,
            recent: [now; 2],
            height: 0.0,
        })
    }
    pub(super) async fn read(&mut self, browser: &Browser, height: f64) -> Result<()> {
        if height > self.height {
            self.height = height;
            self.since = self.recent[0];
        }
        self.recent = [self.recent[1], failed_requests(browser).await?];
        Ok(())
    }
    /// False when the app does not count or was opened again in between.
    pub(super) async fn failed(&self, browser: &Browser) -> Result<bool> {
        let now = failed_requests(browser).await?;
        Ok(self
            .since
            .zip(now)
            .is_some_and(|((app, before), (same, now))| app == same && now > before))
    }
}
