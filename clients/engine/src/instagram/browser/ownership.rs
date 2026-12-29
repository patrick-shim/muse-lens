//! Whose post it is, asked before anything of it is opened or skipped.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OwnershipCheck {
    Owned,
    OwnerUnverified,
    OwnerMissing,
    PossibleCollaborator,
    Unavailable,
}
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ShortProfileCheck {
    Entered,
    NoProof,
    Inconclusive,
}

impl Browser {
    pub(super) fn trace_ownership_skip(&self, shortcode: &str, reason: &str) {
        self.pipe.trace(
            "navigation",
            "decision",
            "info",
            json!({"shortcode":shortcode,"generation":self.generation}),
            json!({"phase":"independent_owner","reason":reason}),
            None,
        );
    }
    pub(super) async fn ownership_skip_check(
        &mut self,
        shortcode: &str,
        expected: &str,
        profile_link: bool,
    ) -> Result<OwnershipCheck> {
        let script =
            scripts::ownership_skip_check(&self.settings.profile, shortcode, profile_link)?;
        let status = self.status().await?;
        if status_route(&status).as_deref() != Some(expected) || status["ready"] == "loading" {
            self.trace_ownership_skip(shortcode, "ownership_skip_document_unavailable");
            return Ok(OwnershipCheck::Unavailable);
        }
        let raw = self
            .command(
                "evaluate",
                json!({
                    "script":script,
                    "ownership_document":{
                        "url":expected,
                        "profile":self.settings.profile,
                        "entry":if profile_link {"profile_link"} else {"direct"}
                    }
                }),
            )
            .await?;
        let (check, reason) = match raw.as_str() {
            "owned" => (OwnershipCheck::Owned, "ownership_skip_owned"),
            "owner_unverified" => (
                OwnershipCheck::OwnerUnverified,
                "ownership_skip_foreign_author",
            ),
            "owner_missing" => (
                OwnershipCheck::OwnerMissing,
                "ownership_skip_missing_author",
            ),
            "possible_collaborator" => (
                OwnershipCheck::PossibleCollaborator,
                "ownership_skip_possible_collaborator",
            ),
            "ownership_document_unavailable" | "wrong_page" => (
                OwnershipCheck::Unavailable,
                "ownership_skip_document_unavailable",
            ),
            "unavailable" => (
                OwnershipCheck::Unavailable,
                "ownership_skip_probe_unavailable",
            ),
            "login" => return Err(Error::new(Kind::Login)),
            "challenge" | "restricted" => return Err(Error::new(Kind::Restriction)),
            "unclear" => return Err(Error::unclear_notice()),
            _ => return Err(Error::new(Kind::Protocol)),
        };
        self.trace_ownership_skip(shortcode, reason);
        Ok(check)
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
            Some("rate_limited") => Err(browser_rate_limit(&status)),
            Some("challenge") => Err(Error::new(Kind::Restriction)),
            _ => Err(Error::new(Kind::Protocol)),
        }
    }
    pub(super) async fn short_profile_ownership_check(
        &mut self,
        shortcode: &str,
        may_enter: bool,
    ) -> Result<ShortProfileCheck> {
        let started = Instant::now();
        let result = self
            .short_profile_ownership_check_with_budget(shortcode, may_enter, Duration::from_secs(8))
            .await;
        let facts = match &result {
            Ok(outcome) => json!({
                "phase":"profile_fallback","mode":"check",
                "reason":match outcome {
                    ShortProfileCheck::Entered => "clicked",
                    ShortProfileCheck::NoProof => "missing",
                    ShortProfileCheck::Inconclusive => "unavailable",
                }
            }),
            Err(error) => json!({
                "phase":"profile_fallback","mode":"check",
                "kind":crate::base::trace::kind(error.kind)
            }),
        };
        self.pipe.trace(
            "navigation",
            if result.is_ok() { "end" } else { "fail" },
            if result.is_ok() { "info" } else { "warning" },
            json!({"shortcode":shortcode,"generation":self.generation}),
            facts,
            Some(started.elapsed()),
        );
        result
    }
    pub(super) async fn short_profile_ownership_check_with_budget(
        &mut self,
        shortcode: &str,
        may_enter: bool,
        budget: Duration,
    ) -> Result<ShortProfileCheck> {
        let profile_url = address::profile(&self.settings.profile);
        let expected = address::post(shortcode);
        self.action_pause(Action::Profile).await?;
        self.admit(Action::Profile).await?;
        // The dwell inside this budget grows with the shared pace.
        let mut deadline = Instant::now() + budget.mul_f64(self.settings.action_pacing.factor());
        let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
        self.provenance = None;
        self.begin_load(true);
        let navigated = self
            .short_browser_request(deadline, "navigate", json!({"url":profile_url}))
            .await;
        match navigated {
            Ok(reply) if reply == "started" => {}
            Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                self.reconcile_navigation(&profile_url, error.clone())
                    .await?;
                return Err(error);
            }
            Ok(_) => return Err(Error::new(Kind::Pipe)),
            Err(error) => return Err(error),
        }
        if dwell_end.end > deadline {
            return Ok(ShortProfileCheck::Inconclusive);
        }
        self.remaining_dwell(dwell_end).await?;
        let mut prior_absent = None;
        while deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            >= 0.1
        {
            if self.short_profile_status(deadline, &profile_url).await? {
                self.finish_load(Loaded::Unmeasured).await;
                let Some(raw) = self
                    .short_profile_evaluate(
                        deadline,
                        &profile_url,
                        &scripts::grid(&self.settings.profile)?,
                    )
                    .await?
                else {
                    return Ok(ShortProfileCheck::Inconclusive);
                };
                let mut value = strict_json::parse(raw.as_bytes(), 1_048_576)?;
                if value["kind"] == "wrong_page" {
                    return Ok(ShortProfileCheck::Inconclusive);
                }
                if value["kind"] == "grid" {
                    if let Some(fields) = value.as_object_mut() {
                        fields.remove("membershipDiagnostics");
                        fields.remove("membershipCandidates");
                    }
                    let grid = validate_grid(&value, &self.settings.profile)?;
                    let verified = grid
                        .observations
                        .iter()
                        .any(|entry| entry.shortcode == shortcode);
                    let Some(anchor) = self
                        .short_profile_evaluate(
                            deadline,
                            &profile_url,
                            &scripts::anchor(&self.settings.profile, shortcode, false)?,
                        )
                        .await?
                    else {
                        return Ok(ShortProfileCheck::Inconclusive);
                    };
                    match anchor.as_str() {
                        "found" if verified && may_enter => {
                            deadline += self.action_pause(Action::Navigation).await?;
                            self.admit(Action::Navigation).await?;
                            self.begin_load(false);
                            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
                            let click = self.short_browser_request(deadline, "evaluate",
                                json!({"script":scripts::verified_anchor(&self.settings.profile, shortcode)?})).await;
                            match click {
                                Ok(reply) if reply == "clicked" => {
                                    self.ready(&expected).await?;
                                    self.remaining_dwell(dwell_end).await?;
                                    self.provenance = Some(PostProvenance {
                                        shortcode: shortcode.to_owned(),
                                        profile: self.settings.profile.clone(),
                                        generation: self.generation,
                                        entry: PostEntry::ProfileLink,
                                        profile_click_acknowledged: true,
                                        association_capture_pending: true,
                                        association: None,
                                    });
                                    self.remember_post_grid_position(shortcode, grid.scroll);
                                    self.grid_position = Some(GridPositionHint {
                                        generation: self.generation,
                                        profile: self.settings.profile.clone(),
                                        scroll: grid.scroll,
                                    });
                                    return Ok(ShortProfileCheck::Entered);
                                }
                                Err(error) if error.kind == Kind::PipeTimeout => {
                                    self.reconcile_navigation(&expected, error.clone()).await?;
                                    return Err(error);
                                }
                                Ok(reply)
                                    if matches!(
                                        reply.as_str(),
                                        "not_found"
                                            | "loading"
                                            | "above"
                                            | "below"
                                            | "not_visible"
                                            | "ambiguous"
                                            | "wrong_page"
                                    ) =>
                                {
                                    return Ok(ShortProfileCheck::Inconclusive);
                                }
                                Ok(_) => return Err(Error::new(Kind::Protocol)),
                                Err(error) => return Err(error),
                            }
                        }
                        "not_found"
                            if !verified
                                && !grid.coverage_incomplete
                                && !grid.observations.is_empty()
                                && !grid
                                    .unresolved_members
                                    .iter()
                                    .any(|member| member.shortcode == shortcode) =>
                        {
                            // A short absence is never grid coverage. Only the
                            // separate positive exact-post author proof can
                            // combine with this settled check to permit a skip.
                            if prior_absent
                                .as_ref()
                                .is_some_and(|prior| !grid_changed(prior, &grid))
                                && self.short_profile_status(deadline, &profile_url).await?
                            {
                                return Ok(ShortProfileCheck::NoProof);
                            }
                            prior_absent = Some(grid);
                        }
                        "found" | "not_found" | "above" | "below" | "not_visible" | "ambiguous"
                        | "wrong_page" => {
                            return Ok(ShortProfileCheck::Inconclusive);
                        }
                        "loading" => prior_absent = None,
                        _ => return Err(Error::new(Kind::Protocol)),
                    }
                } else if value["kind"] == "loading" {
                    prior_absent = None;
                } else {
                    return Err(Error::new(Kind::Protocol));
                }
            } else {
                prior_absent = None;
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f64();
            if remaining <= self.settings.poll {
                break;
            }
            self.wait(self.settings.poll).await?;
        }
        Ok(ShortProfileCheck::Inconclusive)
    }
    pub(super) async fn check_unresolved_ownership(&mut self, shortcode: &str) -> Result<bool> {
        scripts::anchor(&self.settings.profile, shortcode, false)?;
        let expected = address::post(shortcode);
        self.provenance = None;
        self.navigate_worklist_canonical(&expected).await?;
        if !matches!(
            self.ownership_skip_check(shortcode, &expected, false)
                .await?,
            OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
        ) {
            return Ok(false);
        }
        Ok(self.short_profile_ownership_check(shortcode, false).await?
            == ShortProfileCheck::NoProof)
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
        let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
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
                        self.remaining_dwell(dwell_end).await?;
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
