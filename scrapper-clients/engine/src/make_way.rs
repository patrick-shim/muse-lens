//! Pauses for updates. Between two posts a run asks whether the server or the app wants to
//! be replaced by a new version, and then stops there. Its job stays, and goes on later.
use crate::{
    api::ApiClient,
    error::{Error, Kind, Result},
    pipe::NativePipe,
    wake::Instant,
};
use scrapper_core::contracts::updates::AppUpdates;
use std::time::Duration;
use tokio::sync::Mutex;

/// The server is asked no more often.
const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct MakeWay {
    asked: Mutex<Option<Instant>>,
}
impl MakeWay {
    /// Asks nothing for a while, for a test whose server has prepared answers.
    #[cfg(all(test, unix))]
    pub fn later() -> Self {
        Self {
            asked: Mutex::new(Some(Instant::now())),
        }
    }
    /// Seconds for the server to see that nothing runs any more.
    pub const PAUSE: f64 = if cfg!(test) { 0.001 } else { 5.0 };

    /// An error when the run has to pause here.
    pub async fn check(&self, api: &ApiClient, pipe: &NativePipe) -> Result<()> {
        if pipe.app_waits() {
            return Err(Error::new(Kind::AppUpdate));
        }
        let mut asked = self.asked.lock().await;
        if asked.is_some_and(|asked| asked.elapsed() < EVERY) {
            return Ok(());
        }
        *asked = Some(Instant::now());
        // An older server does not know the question, and a lost answer costs nothing.
        match updates(api).await {
            Ok(updates) if updates.make_way => Err(Error::new(Kind::ServerUpdate)),
            _ => Ok(()),
        }
    }
}

/// What the server says about new versions.
pub(crate) async fn updates(api: &ApiClient) -> Result<AppUpdates> {
    let answer = api
        .request(reqwest::Method::GET, "/api/v1/updates", None, None, false)
        .await?
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    serde_json::from_value(answer).map_err(crate::error::protocol)
}
