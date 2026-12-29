//! Pauses for updates. Between two posts a run asks whether the server or the app wants to
//! be replaced by a new version, and then stops there. Its job stays, and goes on later.
use crate::{
    api::ApiClient,
    error::{Error, Kind, Result},
    pipe::NativePipe,
    wake::Instant,
};
use muselens_core::{
    contract::{Behind, Contract, behind},
    contracts::updates::AppUpdates,
};
use std::time::Duration;
use tokio::sync::Mutex;

/// The server is asked no more often.
const EVERY: Duration = Duration::from_secs(60);

pub(crate) struct MakeWay {
    asked: Mutex<Option<Instant>>,
    agreed: Mutex<Option<Instant>>,
    speaks: Contract,
}
impl Default for MakeWay {
    fn default() -> Self {
        Self {
            asked: Mutex::default(),
            agreed: Mutex::default(),
            speaks: Contract::CLIENT,
        }
    }
}
impl MakeWay {
    /// Before a claim: an error when the server is too old for this app, or did not answer. The
    /// server says itself when the app is too old for it.
    pub async fn agree(&self, api: &ApiClient) -> Result<()> {
        // Every server speaks this one, so there is nothing to ask.
        if self.speaks.accepts_from <= Contract::default().number {
            return Ok(());
        }
        let mut agreed = self.agreed.lock().await;
        if agreed.is_some_and(|agreed| agreed.elapsed() < EVERY) {
            return Ok(());
        }
        let server = match updates(api).await {
            Ok(updates) => updates.contract,
            Err(error) if error.is_missing_route() => Contract::default(),
            // It is there. The claim shows whether the two understand each other.
            Err(error) if error.is_unread() => return Ok(()),
            Err(error) => return Err(error),
        };
        match behind(self.speaks, server) {
            Some(Behind::Server) => Err(Error::new(Kind::ServerTooOld)),
            Some(Behind::Client) | None => {
                *agreed = Some(Instant::now());
                Ok(())
            }
        }
    }
    /// An app that every claim has to ask the server for its version.
    #[cfg(all(test, unix))]
    pub fn asking() -> Self {
        Self {
            speaks: Contract {
                number: 3,
                accepts_from: 2,
            },
            ..Self::later()
        }
    }
    /// Asks nothing for a while, for a test whose server has prepared answers.
    #[cfg(all(test, unix))]
    pub fn later() -> Self {
        Self {
            asked: Mutex::new(Some(Instant::now())),
            ..Self::default()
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
    let read = muselens_core::contracts::read_answer;
    api.ask(reqwest::Method::GET, "/api/v1/updates", None, None, read)
        .await
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_http::{Peer, Reply};
    use serde_json::json;

    #[tokio::test]
    async fn an_app_that_needs_a_newer_server_says_so_before_it_begins() {
        let asks = |accepts_from| MakeWay {
            speaks: Contract {
                number: 3,
                accepts_from,
            },
            ..MakeWay::default()
        };
        let speaks = |number| {
            Reply::Json(
                200,
                json!({"make_way":false,"contract":{"number":number,"accepts_from":1}}),
            )
        };
        let peer = Peer::start(
            vec![
                speaks(2),
                speaks(1),
                // From before the number, and from before the question.
                Reply::Json(200, json!({"make_way":false})),
                Reply::Json(404, json!({"code":"route_not_found","message":"x"})),
                Reply::Json(503, json!({"code":"service_unavailable","message":"x"})),
            ],
            uuid::Uuid::new_v4(),
        )
        .await;
        assert!(asks(1).agree(&peer.client).await.is_ok(), "asks nothing");
        let agreed = asks(2);
        for _ in 0..2 {
            assert!(agreed.agree(&peer.client).await.is_ok(), "asks once");
        }
        for _ in 0..3 {
            let error = asks(2).agree(&peer.client).await.unwrap_err();
            assert_eq!(error.kind, Kind::ServerTooOld);
        }
        let error = asks(2).agree(&peer.client).await.unwrap_err();
        assert_ne!(error.kind, Kind::ServerTooOld, "no answer");
        assert_eq!(peer.finish().await.len(), 5);
    }
}
