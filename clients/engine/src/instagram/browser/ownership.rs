//! Whose post it is, asked before anything of it is opened or skipped.
use super::*;

#[derive(Debug, Eq, PartialEq)]
pub(super) enum MembershipCheck {
    Ignored(&'static str),
    Refused(&'static str),
}
impl MembershipCheck {
    pub(super) fn reply(value: &str) -> Result<Self> {
        Ok(match value {
            "membership_unverified" => Self::Ignored("membership_unverified"),
            "membership_unavailable" => Self::Ignored("membership_unavailable"),
            "membership_refusal_authentication" => Self::Refused("authentication"),
            "membership_refusal_missing" | "owner_missing" => Self::Refused("missing"),
            "membership_refusal_missing_main" => Self::Refused("membership_main_missing"),
            "membership_refusal_missing_metadata" => Self::Refused("membership_metadata_missing"),
            "membership_refusal_missing_exact_marker" => Self::Refused("membership_marker_missing"),
            "membership_refusal_generic_error_surface" => Self::Refused("membership_error_surface"),
            "membership_refusal_ambiguous" => Self::Refused("ambiguous"),
            "membership_refusal_busy" => Self::Refused("busy"),
            "membership_refusal_not_visible" => Self::Refused("not_visible"),
            "membership_refusal_scope_mismatch" | "ownership_document_unavailable" => {
                Self::Refused("scope_mismatch")
            }
            "membership_refusal_context_changed" => Self::Refused("context_changed"),
            "unavailable" => Self::Refused("unavailable"),
            "wrong_page" => Self::Refused("wrong_page"),
            "login" => return Err(Error::new(Kind::Login)),
            "challenge" | "restricted" => return Err(Error::new(Kind::Restriction)),
            "unclear" => return Err(Error::unclear_notice()),
            _ => return Err(Error::new(Kind::Protocol)),
        })
    }
}
#[derive(Default)]
pub(super) struct FirstMembershipRefusal(Option<&'static str>);
impl FirstMembershipRefusal {
    pub(super) fn observe(&mut self, reason: &'static str) -> Option<&'static str> {
        if self.0.is_some() {
            return None;
        }
        self.0 = Some(reason);
        Some(reason)
    }
}
impl Browser {
    /// Answers an error when the page says, with the proof that a post of the profile needs as well,
    /// that somebody else published the post. A page that is not whole says nothing.
    pub(super) async fn refuse_other_author(&mut self, shortcode: &str) -> Result<()> {
        let script = scripts::ownership_check(&self.settings.profile, shortcode)?;
        let expected = address::post(shortcode);
        let status = self.status().await?;
        let raw = if status_route(&status).as_deref() != Some(&expected)
            || status["ready"] == "loading"
        {
            "wrong_page".to_owned()
        } else {
            let entry = if self.profile_link_shortcode() == Some(shortcode) {
                "profile_link"
            } else {
                "direct"
            };
            self.command(
                "evaluate",
                json!({"script":script,"ownership_document":{
                "url":expected,"profile":self.settings.profile,"entry":entry}}),
            )
            .await?
        };
        let (reason, answer) = match raw.as_str() {
            "owned" => ("ownership_skip_owned", Ok(())),
            "other_author" => (
                "ownership_skip_foreign_author",
                Err(Error::other_author(false)),
            ),
            "co_author" => (
                "ownership_skip_possible_collaborator",
                Err(Error::other_author(true)),
            ),
            "ownership_document_unavailable" | "wrong_page" => {
                ("ownership_skip_document_unavailable", Ok(()))
            }
            "unavailable" => ("ownership_skip_probe_unavailable", Ok(())),
            "login" => return Err(Error::new(Kind::Login)),
            "challenge" | "restricted" => return Err(Error::new(Kind::Restriction)),
            "unclear" => return Err(Error::unclear_notice()),
            _ => return Err(Error::new(Kind::Protocol)),
        };
        self.pipe.trace(
            "navigation",
            "decision",
            "info",
            json!({"shortcode":shortcode,"generation":self.generation}),
            json!({"phase":"independent_owner","reason":reason}),
            None,
        );
        answer
    }
    async fn short_browser_request(
        &self,
        deadline: Instant,
        op: &str,
        args: Value,
    ) -> Result<String> {
        self.cancellation.check()?;
        if self.closed {
            return Err(Error::new(Kind::Pipe));
        }
        if self.unhealthy {
            return Err(Error::new(Kind::EmptyDocument));
        }
        let seconds = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .min(self.settings.automation);
        if seconds < 0.1 {
            return Err(Error::new(Kind::Navigation));
        }
        self.pipe.request(self.generation, op, args, seconds).await
    }
    pub(super) async fn short_profile_evaluate(
        &self,
        deadline: Instant,
        expected: &str,
        script: &str,
    ) -> Result<Option<String>> {
        let raw = self
            .short_browser_request(
                deadline,
                "evaluate",
                json!({
                    "script":script,
                    "ownership_document":{
                        "url":expected,
                        "profile":self.settings.profile,
                        "entry":"profile_grid"
                    }
                }),
            )
            .await?;
        Ok((raw != "ownership_document_unavailable").then_some(raw))
    }
    pub(super) async fn short_profile_status(
        &self,
        deadline: Instant,
        expected: &str,
    ) -> Result<bool> {
        let raw = self
            .short_browser_request(deadline, "evaluate", json!({"script":*scripts::STATUS}))
            .await?;
        let status = strict_json::parse(raw.as_bytes(), 1_048_576)?;
        validate_status(&status)?;
        match status["state"].as_str() {
            Some("ok") => {
                if status_route(&status).as_deref() != Some(expected)
                    || status["ready"] == "loading"
                    || status["hasMain"] != true
                {
                    return Ok(false);
                }
                let script = scripts::profile_ownership_health(&self.settings.profile)?;
                let Some(raw) = self
                    .short_profile_evaluate(deadline, expected, &script)
                    .await?
                else {
                    return Ok(false);
                };
                match raw.as_str() {
                    "ready" => Ok(true),
                    "unavailable" | "wrong_page" => Ok(false),
                    "login" => Err(Error::new(Kind::Login)),
                    "challenge" | "restricted" => Err(Error::new(Kind::Restriction)),
                    "unclear" => Err(Error::unclear_notice()),
                    _ => Err(Error::new(Kind::Protocol)),
                }
            }
            Some("login") => Err(Error::new(Kind::Login)),
            Some("language") => Err(Error::new(Kind::PageLanguage)),
            Some("rate_limited") => Err(browser_rate_limit(&status)),
            Some("challenge") => Err(Error::new(Kind::Restriction)),
            _ => Err(Error::new(Kind::Protocol)),
        }
    }
    pub(super) async fn check_unresolved_membership(
        &mut self,
        shortcode: &str,
    ) -> Result<Option<&'static str>> {
        scripts::membership_check(&self.settings.profile, shortcode)?;
        let expected = address::post(shortcode);
        self.provenance = None;
        // Fresh acknowledged metadata-only visit; no WorklistPost media authority.
        self.status().await?;
        match self
            .expect("navigate", json!({"url":expected}), "started")
            .await
        {
            Ok(()) => {}
            Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                self.reconcile_navigation(&expected, error.clone()).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        }
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        let mut first_refusal = FirstMembershipRefusal::default();
        loop {
            let status = self.status().await?;
            let route_matches = status_route(&status).as_deref() == Some(&expected);
            if route_matches && status["ready"] != "loading" {
                self.finish_load(Loaded::Ready(Instant::now())).await;
                match self.membership_observation(shortcode, &expected).await? {
                    MembershipCheck::Ignored(reason) => {
                        return Ok(Some(reason));
                    }
                    MembershipCheck::Refused(reason) => {
                        self.trace_membership_refusal(shortcode, &mut first_refusal, reason);
                    }
                }
            }
            if deadline.expired(self.budget_pauses()) {
                self.finish_load(Loaded::Late).await;
                self.trace_membership_refusal(
                    shortcode,
                    &mut first_refusal,
                    if route_matches {
                        "busy"
                    } else {
                        "scope_mismatch"
                    },
                );
                return Ok(None);
            }
            self.wait(self.settings.poll).await?;
        }
    }
    pub(super) async fn membership_observation(
        &self,
        shortcode: &str,
        expected: &str,
    ) -> Result<MembershipCheck> {
        let result = self.command("evaluate", json!({
            "script":scripts::membership_check(&self.settings.profile, shortcode)?,
            "ownership_document":{"url":expected,"profile":self.settings.profile,"entry":"membership_check"}
        })).await?;
        MembershipCheck::reply(&result)
    }
    pub(super) fn trace_membership_refusal(
        &self,
        shortcode: &str,
        first: &mut FirstMembershipRefusal,
        reason: &'static str,
    ) {
        if let Some(reason) = first.observe(reason) {
            self.pipe.trace(
                "navigation",
                "decision",
                "info",
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({"phase":"canonical_readiness","reason":reason}),
                None,
            );
        }
    }
}
