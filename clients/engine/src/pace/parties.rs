//! Whom the pace talks with: the server that keeps it, and the app that shows it.
use super::*;

/// The routes of the server. The key names one question, also when it is repeated.
pub(crate) trait Server: Send + Sync {
    fn ask(&self, key: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>>;
    fn slow_down(
        &self,
        key: Uuid,
        request: PaceSlowDownRequest,
    ) -> BoxFuture<'_, Result<PaceAnswer>>;
    fn go_on(&self, key: Uuid, request: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>>;
    /// Whether the server wants every job to pause, so that it can be replaced.
    fn updates(&self) -> BoxFuture<'_, bool>;
    /// A name for a login that nobody can turn back into its number without the
    /// credential of this app. Only this name is stored.
    fn mark(&self, login: &str) -> Result<String>;
}
/// What only the app around the engine sees.
pub(crate) trait Host: Send + Sync {
    fn facts(&self) -> BoxFuture<'_, Result<Facts>>;
    fn tell<'a>(&'a self, news: News, message: &'a str, warning: bool)
    -> BoxFuture<'a, Result<()>>;
    /// Whether the app wants to be replaced.
    fn updates(&self) -> bool;
    /// The screen counts this wait down.
    fn rest(&self, reason: WaitReason, wants: Wanted, seconds: u64) -> BoxFuture<'_, ()>;
}
/// Totals since the app was opened. A new `session` starts them again.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Facts {
    pub v: u8,
    pub session: Uuid,
    /// Number of the signed-in account. None when nobody is signed in.
    pub login: Option<String>,
    pub requests: u64,
    /// Pages and their data that were refused or got no answer. Photos and statistics are
    /// not among them. None when this app does not count them.
    #[serde(default)]
    pub failed: Option<u64>,
    pub by_hand: u64,
    pub slow_down: Option<SeenSlowDown>,
    /// The last page got no answer at all, and nothing did since.
    #[serde(default)]
    pub unreachable: bool,
    /// A page broke down since this run began, or the one that is open did not get all it asked
    /// for, so what it shows may be no word about its post.
    #[serde(default)]
    pub page_lost: bool,
}
/// The last 429 that a page of the app's browser received, by hand or not.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeenSlowDown {
    pub at_ms: u64,
    pub retry_after_at_ms: Option<u64>,
}
impl ApiClient {
    pub(super) async fn pace(&self, route: &str, key: Uuid, body: Value) -> Result<PaceAnswer> {
        self.ask(
            Method::POST,
            &format!("/api/v1/pace/{route}"),
            Some(&body),
            Some(key),
            PaceAnswer::decode,
        )
        .await
        .map_err(|error| {
            error.at_operation(match route {
                "ask" => "pace.ask",
                "slow-down" => "pace.slow_down",
                _ => "pace.go_on",
            })
        })
    }
}
fn encoded(request: impl Serialize) -> Result<Value> {
    serde_json::to_value(request).map_err(crate::error::protocol)
}
impl Server for ApiClient {
    fn ask(&self, key: Uuid, request: PaceAskRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("ask", key, encoded(request)?).await })
    }
    fn slow_down(
        &self,
        key: Uuid,
        request: PaceSlowDownRequest,
    ) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("slow-down", key, encoded(request)?).await })
    }
    fn go_on(&self, key: Uuid, request: PaceGoOnRequest) -> BoxFuture<'_, Result<PaceAnswer>> {
        Box::pin(async move { self.pace("go-on", key, encoded(request)?).await })
    }
    fn updates(&self) -> BoxFuture<'_, bool> {
        // An older server does not know the question, and a lost answer costs nothing.
        Box::pin(async move {
            let updates = crate::make_way::updates(self).await;
            updates.is_ok_and(|updates| updates.make_way)
        })
    }
    fn mark(&self, login: &str) -> Result<String> {
        self.login_mark(login)
    }
}
impl Host for NativePipe {
    fn facts(&self) -> BoxFuture<'_, Result<Facts>> {
        Box::pin(async move {
            let reply = self.request(0, "pace_facts", json!({}), 15.0).await?;
            let facts: Facts = serde_json::from_value(strict_json::parse(reply.as_bytes(), 4096)?)
                .map_err(crate::error::protocol)?;
            let number = |login: &String| {
                (1..=20).contains(&login.len())
                    && !login.starts_with('0')
                    && login.bytes().all(|byte| byte.is_ascii_digit())
            };
            if facts.v != 1 || facts.login.as_ref().is_some_and(|login| !number(login)) {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(facts)
        })
    }
    fn tell<'a>(
        &'a self,
        news: News,
        message: &'a str,
        warning: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.news(news, None, message, warning))
    }
    fn updates(&self) -> bool {
        self.app_waits()
    }
    fn rest(&self, reason: WaitReason, wants: Wanted, seconds: u64) -> BoxFuture<'_, ()> {
        let list = wants == Wanted::List;
        Box::pin(self.show_pause(reason.into(), list, Duration::from_secs(seconds)))
    }
}
