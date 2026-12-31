//! Opening an address, and whether the page that came is the one that was asked for.
use super::*;

pub(super) struct ReadinessDeadline {
    pub(super) end: Instant,
    pause_mark: Duration,
}
impl ReadinessDeadline {
    pub(super) fn new(seconds: f64, pause_mark: Duration) -> Self {
        Self {
            end: Instant::now() + Duration::from_secs_f64(seconds),
            pause_mark,
        }
    }
    pub(super) fn expired(&mut self, pauses: Duration) -> bool {
        self.remaining(pauses).is_zero()
    }
    pub(super) fn remaining(&mut self, pauses: Duration) -> Duration {
        self.end += pauses.saturating_sub(self.pause_mark);
        self.pause_mark = pauses;
        self.end.saturating_duration_since(Instant::now())
    }
}
pub(super) enum NavigationObservation {
    Ready,
    Empty,
    TimedOut {
        route_matches: bool,
    },
    /// Another page came than the one asked for, and it stays.
    Elsewhere {
        passes_by: bool,
    },
}
pub(super) fn browser_rate_limit(status: &Value) -> Error {
    let error = Error::new(Kind::RateLimited);
    if status["origin"] != address::ORIGIN {
        return error;
    }
    match status["reason"].as_str() {
        Some("rate_limit_response") => {
            error.with_rate_limit_source(RateLimitSource::BrowserResponse)
        }
        Some("rate_limit_notice") => error.with_rate_limit_source(RateLimitSource::PageNotice),
        Some("rate_limit_unclear") => Error::unclear_notice(),
        _ => error,
    }
}
pub(super) fn validate_status(v: &Value) -> Result<()> {
    if !matches!(
        v["ready"].as_str(),
        Some("loading" | "interactive" | "complete")
    ) || !matches!(
        v["state"].as_str(),
        Some("ok" | "login" | "challenge" | "rate_limited" | "language")
    ) || !matches!(
        v["visibility"].as_str(),
        Some("visible" | "hidden" | "prerender" | "unloaded" | "unknown")
    ) {
        return Err(Error::new(Kind::Protocol));
    }
    for key in ["hasMain", "hasArticle", "asksAlone", "bodyPresent"] {
        if !v[key].is_boolean() {
            return Err(Error::new(Kind::Protocol));
        }
    }
    for key in [
        "bodyChildCount",
        "bodyNodeCount",
        "scriptCount",
        "styleSheetCount",
        "resourceCount",
        "htmlLength",
    ] {
        if v[key].as_u64().is_none_or(|n| n > 1_000_000) {
            return Err(Error::new(Kind::Protocol));
        }
    }
    if v["origin"] != "" && v["origin"] != address::ORIGIN {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(())
}
pub(super) fn status_route(v: &Value) -> Option<String> {
    canonical_url(
        &format!("{}{}", v["origin"].as_str()?, v["path"].as_str()?),
        true,
    )
    .ok()
}

impl Browser {
    /// So many looks at a page that is not the one asked for. A page that goes on by itself is
    /// gone before.
    const STAYS: u32 = 6;
    /// So many at one that only asks for something, at an address like that of a profile.
    const STANDS: u32 = 3;

    pub async fn status(&mut self) -> Result<Value> {
        self.retained_document_available
            .store(false, Ordering::Relaxed);
        self.status_for_worklist_entry(false).await
    }
    pub async fn navigate(&mut self, url: &str) -> Result<()> {
        let result = async {
            let expected = canonical_url(url, false)?;
            if expected.contains("/p/") {
                // Generic navigation never grants managed post-entry authority.
                // The separate worklist capability retains its own admission.
                return Err(Error::new(Kind::Validation));
            }
            let exact_profile = expected == address::profile(&self.settings.profile);
            self.provenance = None;
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            self.expect("navigate", json!({"url":expected}), "started")
                .await?;
            let mut empty_reload = false;
            let mut replacement = false;
            let mut ordinary_retries = 0;
            let mut elsewhere = false;
            loop {
                let observation = match self.observe_navigation(&expected).await {
                    Ok(observation) => observation,
                    Err(error)
                        if exact_profile
                            && !replacement
                            && matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) =>
                    {
                        // Only the readiness read failed. Mutation acknowledgments
                        // remain outside this recovery, and replacement must still
                        // be admitted by the settled host under its existing guard.
                        replacement = true;
                        self.recovery_backoff(2).await?;
                        self.replace().await?;
                        self.expect("navigate", json!({"url":expected}), "started")
                            .await?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                match observation {
                    NavigationObservation::Ready => return self.remaining_dwell(dwell_end).await,
                    NavigationObservation::Empty if !empty_reload => {
                        empty_reload = true;
                        self.recovery_backoff(1).await?;
                        self.guarded_reload(&expected).await?;
                    }
                    NavigationObservation::Empty if !replacement => {
                        replacement = true;
                        self.recovery_backoff(2).await?;
                        self.replace().await?;
                        self.expect("navigate", json!({"url":expected}), "started")
                            .await?;
                    }
                    NavigationObservation::Empty => {
                        self.unhealthy = true;
                        return Err(Error::new(Kind::EmptyDocument));
                    }
                    NavigationObservation::TimedOut { route_matches }
                        if ordinary_retries < self.settings.navigation_retries =>
                    {
                        ordinary_retries += 1;
                        self.recovery_backoff(ordinary_retries).await?;
                        if route_matches {
                            self.guarded_reload(&expected).await?;
                        } else {
                            self.expect("navigate", json!({"url":expected}), "started")
                                .await?;
                        }
                    }
                    NavigationObservation::TimedOut { .. } => {
                        return Err(Error::new(Kind::Navigation));
                    }
                    // Instagram opens its front page now and then. Twice is an answer.
                    NavigationObservation::Elsewhere { passes_by: true } if !elsewhere => {
                        elsewhere = true;
                        self.recovery_backoff(1).await?;
                        self.expect("navigate", json!({"url":expected}), "started")
                            .await?;
                    }
                    NavigationObservation::Elsewhere { .. } => {
                        return Err(self.review_asked("other_page").await);
                    }
                }
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub async fn reload(&mut self, url: &str) -> Result<()> {
        self.provenance = None;
        let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
        self.reload_document(url).await?;
        self.remaining_dwell(dwell_end).await
    }
    pub(super) async fn reload_document(&mut self, url: &str) -> Result<()> {
        let result = async {
            let expected = canonical_url(url, false)?;
            self.guarded_reload(&expected).await?;
            self.ready(&expected).await
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    pub async fn restart_post_from_first(&mut self, shortcode: &str) -> Result<()> {
        scripts::anchor(&self.settings.profile, shortcode, false)
            .map_err(|error| error.at_local_operation(LocalOperation::PostNavigation))?;
        if self.proven_shortcode() != Some(shortcode) {
            return Err(
                Error::new(Kind::Validation).at_local_operation(LocalOperation::PostNavigation)
            );
        }
        // A profile-link click can retain SPA carousel position or display query.
        // Native reload acknowledges only a new document at this query-free route;
        // an ambiguous acknowledgment propagates without another mutation.
        if let Some(proof) = self.provenance.as_mut() {
            // Only the original, independently inspected profile-click view can
            // establish an association. A canonical recovery cannot recapture it.
            proof.association_capture_pending = false;
        }
        let result = self.reload_document(&address::post(shortcode)).await;
        if result.is_err() {
            self.provenance = None;
        }
        result
    }
    async fn guarded_reload(&self, expected: &str) -> Result<()> {
        let result = self.command("reload", json!({"url":expected})).await?;
        if result != "reload_scheduled" {
            return Err(Error::new(if result == "wrong_page" {
                Kind::Validation
            } else {
                Kind::Protocol
            }));
        }
        Ok(())
    }
    pub(super) async fn recovery_backoff(&self, attempt: u32) -> Result<()> {
        self.wait(
            crate::waiting::wake::retry_after(
                self.settings.backoff,
                self.settings.max_backoff,
                attempt.saturating_sub(1),
            ) * self.settings.action_pacing.factor(),
        )
        .await
    }
    pub(super) async fn ready(&mut self, expected: &str) -> Result<()> {
        match self.observe_navigation(expected).await? {
            NavigationObservation::Ready => Ok(()),
            NavigationObservation::Empty => Err(Error::new(Kind::EmptyDocument)),
            NavigationObservation::TimedOut { .. } => Err(Error::new(Kind::Navigation)),
            NavigationObservation::Elsewhere { .. } => Err(self.review_asked("other_page").await),
        }
    }
    pub(super) async fn reconcile_navigation(
        &mut self,
        expected: &str,
        ambiguous: Error,
    ) -> Result<()> {
        self.ready(expected).await.map_err(|error| {
            if matches!(error.kind, Kind::Navigation | Kind::EmptyDocument) {
                ambiguous
            } else {
                error
            }
        })
    }
    pub(super) async fn observe_navigation(
        &mut self,
        expected: &str,
    ) -> Result<NavigationObservation> {
        let mut ready = None;
        let outcome = self.observe_readiness(expected, &mut ready).await;
        match &outcome {
            Ok(NavigationObservation::Ready) => {
                let end = ready.unwrap_or_else(Instant::now);
                self.finish_load(Loaded::Ready(end)).await;
            }
            Ok(NavigationObservation::Empty) => self.finish_load(Loaded::Blank).await,
            Ok(
                NavigationObservation::TimedOut { .. } | NavigationObservation::Elsewhere { .. },
            ) => self.finish_load(Loaded::Late).await,
            Err(_) => {
                self.take_load();
            }
        }
        outcome
    }
    /// The address could be one of another profile, but the page only asks for something.
    fn shows_unknown(&self, s: &Value) -> bool {
        s["origin"] == address::ORIGIN
            && s["ready"] == "complete"
            && s["asksAlone"] == true
            && s["path"].as_str().is_some_and(|path| {
                let name = path.trim_matches('/');
                !name.contains('/')
                    && !address::passes_by(path)
                    && !name.eq_ignore_ascii_case(&self.settings.profile)
            })
    }
    /// The page is not what was asked for. If it stays one that nobody knows, it ends here,
    /// before anything else is asked of Instagram.
    pub(super) async fn unless_unknown(&mut self) -> Result<()> {
        let mut looks = 0;
        loop {
            let status = self.status().await?;
            if !self.shows_unknown(&status) {
                return Ok(());
            }
            looks += 1;
            if looks >= Self::STANDS {
                return Err(self.review_asked("other_page").await);
            }
            self.wait(self.settings.poll).await?;
        }
    }
    async fn observe_readiness(
        &mut self,
        expected: &str,
        ready: &mut Option<Instant>,
    ) -> Result<NavigationObservation> {
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        let mut empty = 0;
        let mut stable_ready = 0;
        let mut elsewhere = 0;
        let mut unknown = 0;
        let post = expected.contains("/p/");
        loop {
            let s = self.status().await?;
            let route = status_route(&s);
            let matches = route.as_deref() == Some(expected);
            let target = s["hasMain"] == true || (post && s["hasArticle"] == true);
            if matches && s["ready"] != "loading" && target {
                stable_ready += 1;
                ready.get_or_insert_with(Instant::now);
                if stable_ready >= 2 {
                    return Ok(NavigationObservation::Ready);
                }
            } else {
                stable_ready = 0;
                *ready = None;
            }
            // The host answers only once the new document is there, so this is what came for the
            // list. A post may be shown at an address of its author, which is read elsewhere.
            if !post && !matches && s["origin"] == address::ORIGIN && s["ready"] == "complete" {
                elsewhere += 1;
                if elsewhere >= Self::STAYS {
                    return Ok(NavigationObservation::Elsewhere {
                        passes_by: s["path"].as_str().is_some_and(address::passes_by),
                    });
                }
            } else {
                elsewhere = 0;
            }
            unknown = if self.shows_unknown(&s) {
                unknown + 1
            } else {
                0
            };
            if unknown >= Self::STANDS {
                return Ok(NavigationObservation::Elsewhere { passes_by: false });
            }
            if matches && stable_empty(&s) {
                empty += 1;
                if empty >= 2 {
                    let _ = self.pipe.event(if post {
                        "Browser failure: navigation_readiness; target=post; reason=empty_document."
                    } else {
                        "Browser failure: navigation_readiness; target=profile; reason=empty_document."
                    }, true).await;
                    return Ok(NavigationObservation::Empty);
                }
            } else {
                empty = 0;
            }
            if deadline.expired(self.budget_pauses()) {
                let _ = self.pipe.event(&format!(
                    "Browser failure: navigation_readiness; target={}; route_matches={matches}; document_loading={}; has_main={}; has_article={}.",
                    if post { "post" } else { "profile" }, s["ready"] == "loading",
                    s["hasMain"] == true, s["hasArticle"] == true
                ), true).await;
                return Ok(NavigationObservation::TimedOut {
                    route_matches: matches,
                });
            }
            self.wait(self.settings.poll).await?;
        }
    }
}
