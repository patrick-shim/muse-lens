//! The way from the list to one post.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PostEntry {
    ProfileLink,
    WorklistCanonical,
    OwnershipSkipped,
}
#[derive(Clone, Copy)]
pub(super) enum WorklistReadPhase {
    PreEntryStatus,
    NavigationReadiness,
}
impl WorklistReadPhase {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::PreEntryStatus => "pre_entry_status",
            Self::NavigationReadiness => "navigation_readiness",
        }
    }
}

/// Instagram answered with a page of its own that holds neither a list nor a post.
fn somewhere_else(status: &Value) -> bool {
    status["origin"] == address::ORIGIN
        && status["ready"] != "loading"
        && status["path"]
            .as_str()
            .is_some_and(|path| !address::shows_content(path))
}

impl Browser {
    pub(super) async fn status_for_worklist_entry(
        &mut self,
        mut retained_response_available: bool,
    ) -> Result<Value> {
        let mut elsewhere = false;
        loop {
            let v = match self.json(&scripts::STATUS).await {
                Ok(value) => value,
                Err(error) => {
                    if error.kind == Kind::Protocol {
                        let _ = self
                            .pipe
                            .event("Browser refusal: status; reason=invalid_json.", true)
                            .await;
                    }
                    return Err(error);
                }
            };
            if let Err(error) = validate_status(&v) {
                let _ = self
                    .pipe
                    .event("Browser refusal: status; reason=invalid_fields.", true)
                    .await;
                return Err(error);
            }
            if let Some(proof) = self.provenance.as_mut()
                && status_route(&v).is_some_and(|route| route != address::post(&proof.shortcode))
            {
                // Definite departure ends this visit's association. Transient
                // empty-route reads during the intentional reload grant no
                // ownership and are still handled by ordinary readiness guards.
                proof.association = None;
                proof.association_capture_pending = false;
            }
            let retained_response = std::mem::take(&mut retained_response_available)
                && v["state"] == "rate_limited"
                && v["reason"] == "rate_limit_response"
                && v["origin"] == address::ORIGIN
                && v["ready"] != "loading"
                && status_route(&v).is_some();
            match v["state"].as_str() {
                Some("ok" | "language")
                    if self.asked.load(Ordering::Relaxed) && somewhere_else(&v) =>
                {
                    // A page may still be on its way somewhere.
                    if std::mem::replace(&mut elsewhere, true) {
                        return Err(self.review_asked("other_page").await);
                    }
                    self.wait(self.settings.poll).await?;
                }
                Some("ok") => return Ok(v),
                // What stood there before anything was opened may be in any language.
                Some("language") if !self.asked.load(Ordering::Relaxed) => return Ok(v),
                Some("language") => return Err(Error::new(Kind::PageLanguage)),
                Some("login") => return Err(Error::new(Kind::Login)),
                Some("rate_limited") if retained_response => {
                    // This is only pre-entry navigation permission. It grants
                    // no healthy-page, ownership, slide or acquisition proof.
                    self.pipe.event(
                        "The retained page reports HTTP 429 before this attempt's first navigation. Checking the registered post with one fresh navigation.",
                        false,
                    ).await?;
                    return Ok(v);
                }
                Some("rate_limited") => return Err(browser_rate_limit(&v)),
                // The owner is needed, and the page takes nothing from them while the run holds it.
                Some("challenge") => return Err(self.review_asked("check").await),
                _ => return Err(Error::new(Kind::Protocol)),
            }
        }
    }
    /// The list is gone from the page. What came instead says more than that, if it says anything.
    pub(super) async fn list_gone(&mut self, phase: GridRouteRefusal) -> Error {
        match self.unless_unknown().await {
            Err(error)
                if matches!(
                    error.kind,
                    Kind::Restriction | Kind::Login | Kind::RateLimited | Kind::PageLanguage
                ) =>
            {
                error
            }
            _ => Error::grid_route_refusal(phase),
        }
    }
    /// Every request while Instagram asks something of the owner counts against the account.
    pub(super) async fn review_asked(&self, reason: &str) -> Error {
        let text = format!("Instagram shows something that only the owner can answer: {reason}.");
        let _ = self.pipe.news(News::ReviewAsked, None, &text, true).await;
        Error::new(Kind::Restriction)
    }
    async fn recover_worklist_read(
        &mut self,
        phase: WorklistReadPhase,
        error: Error,
        replacement_used: &mut bool,
    ) -> Result<()> {
        let eligible = matches!(error.kind, Kind::PipeTimeout | Kind::Navigation);
        let reason = match error.kind {
            Kind::PipeTimeout => "pipe_timeout",
            Kind::Navigation => "navigation",
            Kind::Protocol => "protocol",
            Kind::Login => "login",
            Kind::Restriction => "restriction",
            Kind::RateLimited => "rate_limited",
            Kind::LeaseLost => "lease_lost",
            Kind::Cancelled | Kind::Stopped => "stopped",
            _ => "other",
        };
        let admitted = eligible && !*replacement_used;
        let _ = self.pipe.event(&format!(
            "Browser worklist read failed: phase={}; reason={reason}; replacement_requested={admitted}.",
            phase.label(),
        ), true).await;
        if !admitted {
            return Err(error);
        }
        *replacement_used = true;
        self.recovery_backoff(2).await?;
        // The host still owns actual settlement, quarantine and generation
        // admission. A refused or uncertain replacement is never replayed.
        self.replace().await
    }
    pub(super) async fn open_worklist_post(
        &mut self,
        member: workflow::WorklistPost<'_>,
    ) -> Result<PostEntry> {
        let result = async {
            self.cancellation.check()?;
            if member.profile() != self.settings.profile {
                return Err(Error::new(Kind::Validation));
            }
            let shortcode = member.shortcode();
            scripts::anchor(&self.settings.profile, shortcode, false)?;
            let expected = canonical_url(&address::post(shortcode), false)?;
            self.pipe.trace(
                "navigation",
                "begin",
                "info",
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({"operation":"open_post","mode":"direct_worklist"}),
                None,
            );
            self.provenance = None;
            self.pipe
                .progress(crate::app::progress::Update::Phase(
                    crate::app::progress::Phase::Posts,
                ))
                .await?;
            match self.navigate_worklist_canonical(&expected).await {
                // Not before: the shared pace may make it wait first.
                Ok(()) => {
                    self.pipe
                        .news(
                            News::PostOpened,
                            None,
                            "Opened the next registered post directly.",
                            false,
                        )
                        .await?;
                }
                Err(error) if error.is_post_route_refused() => {
                    self.pipe.event(
                        "Instagram opened a different route. Searching the verified profile grid for the exact post.",
                        true,
                    ).await?;
                    self.open_worklist_profile_link(shortcode, false).await?;
                    return Ok(PostEntry::ProfileLink);
                }
                Err(error) => return Err(error),
            }
            let skip_eligible = member.ownership_skip_eligible();
            let mut direct_ownership = None;
            if skip_eligible {
                let proof = self
                    .ownership_skip_check(shortcode, &expected, false)
                    .await?;
                if matches!(
                    proof,
                    OwnershipCheck::OwnerUnverified
                        | OwnershipCheck::OwnerMissing
                        | OwnershipCheck::PossibleCollaborator
                ) {
                    return match self.short_profile_ownership_check(shortcode, true).await? {
                        ShortProfileCheck::NoProof
                            if matches!(
                                proof,
                                OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
                            ) =>
                        {
                            Ok(PostEntry::OwnershipSkipped)
                        }
                        ShortProfileCheck::NoProof | ShortProfileCheck::Inconclusive => {
                            // A settled short sample cannot rule out an exact
                            // profile link elsewhere in the bounded grid search.
                            self.open_worklist_profile_link(shortcode, false).await?;
                            Ok(PostEntry::ProfileLink)
                        }
                        ShortProfileCheck::Entered => {
                            if matches!(
                                self.ownership_skip_check(shortcode, &expected, true)
                                    .await?,
                                OwnershipCheck::OwnerUnverified | OwnershipCheck::OwnerMissing
                            ) {
                                self.provenance = None;
                                Ok(PostEntry::OwnershipSkipped)
                            } else {
                                Ok(PostEntry::ProfileLink)
                            }
                        }
                    };
                }
                direct_ownership = Some(proof);
            } else {
                self.trace_ownership_skip(shortcode, "ownership_skip_ineligible");
            }
            if self.first_media(shortcode, &expected).await?.is_none() {
                self.pipe.trace("navigation","decision","warning",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"profile_fallback","reason":"missing_post_owner","outcome":"unknown"}),None);
                self.pipe.event(
                    "Independent post ownership is unavailable; using its guarded profile link.",
                    false,
                ).await?;
                // Worklist entry never receives profile-click provenance, so
                // open_post navigates to the exact profile instead of Back.
                let ownership = match direct_ownership {
                    Some(proof) => proof,
                    None => {
                        self.ownership_skip_check(shortcode, &expected, false)
                            .await?
                    }
                };
                let allow_skip = match ownership {
                    OwnershipCheck::OwnerMissing | OwnershipCheck::OwnerUnverified => {
                        !skip_eligible
                    }
                    OwnershipCheck::Unavailable => {
                        match self.membership_observation(shortcode, &expected).await? {
                            MembershipCheck::Ignored(reason) => {
                                !skip_eligible || reason == "membership_unavailable"
                            }
                            MembershipCheck::Refused(reason) => {
                                self.trace_membership_refusal(
                                    shortcode,
                                    &mut FirstMembershipRefusal::default(),
                                    reason,
                                );
                                false
                            }
                        }
                    }
                    OwnershipCheck::Owned | OwnershipCheck::PossibleCollaborator => false,
                };
                self.open_worklist_profile_link(shortcode, allow_skip)
                    .await?;
                return Ok(PostEntry::ProfileLink);
            }
            self.provenance = Some(PostProvenance {
                shortcode: shortcode.to_owned(),
                profile: self.settings.profile.clone(),
                generation: self.generation,
                entry: PostEntry::WorklistCanonical,
                profile_click_acknowledged: false,
                association_capture_pending: false,
                association: None,
            });
            self.pipe.trace("navigation","end","info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"mode":"direct_worklist","profile_proven":true,"first_slide":true,"outcome":"accepted"}),None);
            self.pipe
                .event(
                    "Registered post entered fresh; independent profile ownership verified.",
                    false,
                )
                .await?;
            Ok(PostEntry::WorklistCanonical)
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    /// The first photo of a post that was just opened. One that does not get ready is opened
    /// again, as any later photo of a post is.
    async fn first_media(&mut self, shortcode: &str, expected: &str) -> Result<Option<Media>> {
        let mut attempt = 0;
        loop {
            match self.observe_media(shortcode, None, true).await {
                Err(error)
                    if error.kind == Kind::Media && attempt < self.settings.media_retries =>
                {
                    attempt += 1;
                    self.pipe
                        .event(
                            "The first photo did not get ready; opening the post again.",
                            true,
                        )
                        .await?;
                    self.recovery_backoff(attempt).await?;
                    self.reload_document(expected).await?;
                }
                result => return result,
            }
        }
    }
    pub(super) async fn navigate_worklist_canonical(&mut self, expected: &str) -> Result<()> {
        // Consume the retained-page allowance before any status result, error
        // or uncertain navigation can occur. It never survives another entry.
        let retained_response_available = self
            .retained_document_available
            .swap(false, Ordering::Relaxed);
        // The first post of a run that goes on is mostly opened in a new page. Reading that one
        // would fail, and cost a rest and another new page before anything is asked of Instagram.
        let unopened = retained_response_available && self.begun_blank;
        let mut replacement_used = false;
        loop {
            // An acknowledged replacement has no loaded document yet. Its
            // first command must load this same admitted member. Only the
            // invocation's retained view may report an old response before
            // the first fresh request; every later status remains strict.
            if !unopened
                && !replacement_used
                && let Err(error) = self
                    .status_for_worklist_entry(retained_response_available)
                    .await
            {
                self.recover_worklist_read(
                    WorklistReadPhase::PreEntryStatus,
                    error,
                    &mut replacement_used,
                )
                .await?;
                continue;
            }
            match self
                .expect("navigate", json!({"url":expected}), "started")
                .await
            {
                Ok(()) => {}
                Err(error) if error.is_post_route_refused() => {
                    // A committed redirect is settled. Treat login, challenges and
                    // limits first. The caller may search the profile independently.
                    self.unless_unknown().await?;
                    return Err(error);
                }
                Err(error) if matches!(error.kind, Kind::PipeTimeout | Kind::Navigation) => {
                    // A refused fresh-document barrier permits only reads.
                    // Preserve login/restriction/rate-limit classification,
                    // but even a ready page cannot turn refusal or an
                    // unknown acknowledgment into fresh-entry authority.
                    self.reconcile_navigation(expected, error.clone()).await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            match self.observe_navigation(expected).await {
                Ok(NavigationObservation::Ready) => {}
                Ok(NavigationObservation::Empty) => {
                    return Err(Error::new(Kind::EmptyDocument));
                }
                Ok(NavigationObservation::TimedOut { .. }) => {
                    return Err(Error::new(Kind::Navigation));
                }
                Ok(NavigationObservation::Elsewhere { .. }) => {
                    return Err(self.review_asked("other_page").await);
                }
                Err(error) => {
                    self.recover_worklist_read(
                        WorklistReadPhase::NavigationReadiness,
                        error,
                        &mut replacement_used,
                    )
                    .await?;
                    continue;
                }
            }
            // Canonical-post `started` now acknowledges the host's fresh
            // exact document barrier. No second request is needed to reset
            // retained carousel state; readiness and ownership remain reads.
            break;
        }
        Ok(())
    }
    pub async fn open_post(&mut self, shortcode: &str) -> Result<()> {
        self.open_profile_link(shortcode, false, None).await
    }
}
