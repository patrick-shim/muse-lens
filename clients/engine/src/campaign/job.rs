//! The work on one profile, from its list to its last post.
use super::*;

impl Runner {
    pub(super) async fn job(
        &mut self,
        job: &ClaimResponse,
        staging: &Path,
        downloader: &media::Downloader,
    ) -> Result<()> {
        self.unread.next_job(job.job_id);
        let s = Settings::from_job(job, self.pace.clone())?;
        self.pipe.trace_context(json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"run_id":job.run_id,"profile":job.profile.username}));
        self.pipe.trace(
            "lifecycle",
            "begin",
            "info",
            json!({}),
            json!({"outcome":"running"}),
            None,
        );
        self.pipe
            .begin_progress(&job.profile.username, Some(&job.profile.folder))
            .await?;
        let mut lease = match Lease::start(
            self.api.clone(),
            job.clone(),
            self.journal.clone(),
            self.cancel.clone(),
            s.download_retries,
            s.backoff,
            s.max_backoff,
        )
        .await
        {
            Ok(lease) => lease,
            Err(error) => {
                if job.lease_expires_at.utc() > wake::now()
                    && !matches!(error.kind, Kind::LeaseLost | Kind::Authentication)
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                return Err(error);
            }
        };

        let mut browser = match Browser::begin(
            self.pipe.clone(),
            s.clone(),
            lease.browser_cancellation(),
        )
        .await
        {
            Ok(browser) => browser,
            Err(error) => {
                let error = lease.reason(error).await;
                let resolve = lease.can_resolve().await;
                let stopped = lease.stop().await;
                if resolve
                    && stopped.is_ok()
                    && error.kind != Kind::LeaseLost
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                return Err(error);
            }
        };
        let outcome = async {
            self.browser_work(job, staging, &s, &lease, &mut browser, downloader)
                .await
        }
        .await;
        let unclear = Some(crate::error::RateLimitSource::UnclearNotice);
        let outcome = match outcome {
            Err(error) if error.rate_limit_source() == unclear => {
                self.look_once_more(error, &lease, &mut browser, async |browser| {
                    self.browser_work(job, staging, &s, &lease, browser, downloader)
                        .await
                })
                .await
            }
            outcome => outcome,
        };
        // While the job is still held: the server has to know a 429 before anybody asks
        // for the next page.
        let outcome = match outcome {
            Err(error) if error.kind == Kind::RateLimited => {
                let source = error.rate_limit_source();
                let hold = self.pace.rate_limited(source, &self.cancel).await;
                Err(error.with_hold(hold))
            }
            outcome => outcome,
        };
        self.pipe.trace("lifecycle",if outcome.is_ok(){"end"}else{"fail"},if outcome.is_ok(){"info"}else{"warning"},json!({}),json!({"phase":"carousel_ingest","outcome":if outcome.is_ok(){"accepted"}else{"incomplete"},"kind":outcome.as_ref().err().map_or("unknown",|error|crate::trace::kind(error.kind))}),None);
        let close = browser.close().await;
        let resolve = lease.can_resolve().await;
        let stopped = lease.stop().await;
        match outcome {
            Ok(posts) => {
                stopped?;
                let terminal = self.terminal(job.job_id, job.campaign_id, s.poll).await?;
                accept_terminal_state(terminal.state.as_str())?;
                if terminal.browser_sealed
                    && terminal.processing.pending == 0
                    && terminal.processing.failed == 0
                {
                    self.pipe.news(News::AllSaved,None,"Job saved: terminal server processing and archive publication confirmed.",false).await?;
                    self.pipe.trace("lifecycle","end","info",json!({}),json!({"phase":"settled","outcome":"succeeded","pending":0,"failed":0,"complete":true}),None);
                }
                self.pipe
                    .progress(Update::Finished { successful: true })
                    .await?;
                self.add("jobs", 1);
                self.add("posts", posts.len() as u64);
                for post in posts {
                    self.add("photos_uploaded", post.uploaded);
                    self.add("slides_reused", post.reused);
                    self.add("videos_declared", post.videos);
                    self.add("posts_deferred", u64::from(post.deferred || post.limited));
                    self.add("posts_outside_date_window", u64::from(post.outside));
                }
                Ok(())
            }
            Err(error) => {
                let error = lease.reason(error).await;
                let error = if self.slept_through(&error) {
                    error
                } else {
                    self.or_network_away(error).await
                };
                // The app goes on by itself when the server is there again.
                let error = if error.kind == Kind::LeaseLost
                    && !self.slept_through(&error)
                    && lease.unanswered().await
                {
                    Error::new(Kind::Transport).at_operation("job.heartbeat")
                } else {
                    error
                };
                if matches!(error.kind, Kind::PostFailureCeiling | Kind::IncompleteWork) {
                    stopped?;
                    if !resolve {
                        return Err(Error::new(Kind::LeaseLost));
                    }
                    let error = if !error.is_person_check_unavailable()
                        && !error.is_unread()
                        && self
                            .pipe
                            .read_nothing_of(
                                u64::from(s.consecutive_failures) + self.unread.refused(),
                            )
                            .await
                    {
                        error.with_page_changed()
                    } else {
                        error
                    };
                    // Settlement remains necessary even if the close acknowledgement
                    // was ambiguous. Never replay that browser mutation.
                    self.resolve_failure_and_refresh(job, &s, &error).await?;
                    close?;
                    return Err(error);
                }
                if resolve
                    && stopped.is_ok()
                    && error.kind != Kind::LeaseLost
                    && let Err(resolution) = self.resolve_failure_and_refresh(job, &s, &error).await
                    && resolution.kind == Kind::Cancelled
                {
                    return Err(resolution);
                }
                Err(error)
            }
        }
    }
    /// After a rest, and on a new page: the old one still shows its notice.
    async fn look_once_more<T>(
        &self,
        notice: Error,
        lease: &Lease,
        browser: &mut Browser,
        work: impl AsyncFnOnce(&mut Browser) -> Result<T>,
    ) -> Result<T> {
        let rested = self.pace.rest_once(&lease.browser_cancellation()).await;
        match rested {
            Ok(false) => return Err(notice),
            Ok(true) => {}
            Err(error) => return Err(lease.reason(error).await),
        }
        browser.replace_and_load_profile().await?;
        work(browser).await
    }
    pub(super) async fn browser_work(
        &self,
        job: &ClaimResponse,
        staging: &Path,
        s: &Settings,
        lease: &Lease,
        browser: &mut Browser,
        downloader: &media::Downloader,
    ) -> Result<Vec<PostOutcome>> {
        if self.pipe.app_waits() {
            return Err(Error::new(Kind::AppUpdate));
        }
        let policy: muselens_core::media::AnalysisPolicy =
            serde_json::from_value(job.configuration.document["processing"].clone())
                .map_err(crate::error::protocol)?;
        policy.validate_supported()?;
        let filter = policy
            .person_filter
            .as_ref()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let provider = if filter.device == "cpu" {
            "onnx_cpu"
        } else {
            &self.runtime.readiness.provider
        };
        self.pipe.processing(provider, Some(filter)).await?;
        self.pipe.event(if filter.uncertain_threshold.is_some() {
            "Required YOLO11n person analysis uses the pinned job policy; photos of a person and uncertain photos are retained."
        } else {
            "Required YOLO11n person analysis uses the pinned job policy; only person detections are retained."
        }, false).await?;
        // Read from the first acquired photo's live document. Browser
        // replacement retains the same configured host/session UA.
        let user_agent = OnceCell::new();
        let work = Work {
            api: &self.api,
            job,
            journal: &self.journal,
            lease,
            pipe: &self.pipe,
            settings: s,
            downloader,
            staging,
            user_agent: &user_agent,
            checkpoint_profile: Cell::new(if job.resume_discovery.is_some() {
                CheckpointProfile::Pending
            } else {
                CheckpointProfile::Ready
            }),
        };
        let mut looked = Looked::default();
        // With `begun`, or after some checkpoints, the list is only read after the first work.
        let (mut discovered, begun) = if job.resume_discovery.is_some() {
            let work = discovery::checkpoint(&self.api, job, lease, &self.pipe).await?;
            (work, None)
        } else {
            self.read_list(browser, &work, None, &mut looked).await?
        };
        self.refresh_progress(job).await?;
        let worked = self
            .process_discovered(browser, &work, &mut discovered, &mut looked)
            .await;
        let checkpoint_mode = job
            .resume_discovery
            .as_ref()
            .map(|checkpoint| checkpoint.state);
        // Only then a swallowed error is followed by another look at the open posts.
        let list_follows = begun.is_some() || checkpoint_mode == Some(ResumeDiscoveryMode::Refresh);
        match worked {
            // Posts at the top that fail in every run would keep the rest of the list unknown.
            Err(error)
                if error.kind == Kind::PostFailureCeiling
                    && !error.is_page_changed()
                    && (begun.is_some()
                        || job
                            .resume_discovery
                            .as_ref()
                            .is_some_and(|checkpoint| !checkpoint.reached_end)) =>
            {
                looked.row = Default::default();
            }
            // Lists have limits of their own. The next post asks again.
            Err(error)
                if is_limit(&error)
                    && !error.is_list_limit()
                    && (begun.is_some()
                        || (list_follows
                            && is_read_meanwhile(discovered.scope_total, self.pace.factor()))) =>
            {
                self.pipe
                    .event(
                        "Enough posts were opened for now. Meanwhile the rest of the list is read.",
                        false,
                    )
                    .await?;
            }
            worked => worked?,
        }
        if list_follows {
            self.pipe.trace_context(json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"run_id":job.run_id,"profile":job.profile.username}));
            // The last post may have left a browser that shows nothing any more.
            if browser.is_unhealthy() {
                browser.replace().await?;
            }
            (discovered, _) = self.read_list(browser, &work, begun, &mut looked).await?;
            work.checkpoint_profile.set(CheckpointProfile::Ready);
            self.refresh_progress(job).await?;
            self.process_discovered(browser, &work, &mut discovered, &mut looked)
                .await?;
        }
        let posts = looked.posts.into_values().collect::<Vec<_>>();
        if posts.iter().any(|post| post.deferred) {
            return Err(self.unread.left_some());
        }
        discovery::close(
            &mut discovered,
            &self.api,
            job,
            &self.journal,
            s,
            lease,
            &self.pipe,
        )
        .await?;
        if checkpoint_mode == Some(ResumeDiscoveryMode::Finalize) {
            discovery::recheck_finalized_checkpoint(&discovered, &self.api, job, lease, &self.pipe)
                .await?;
        }
        self.pipe
            .progress(Update::Scope {
                total: discovered.scope_total,
                history: discovered.history_terminal,
                coverage_closed: discovered.coverage_closed,
                unresolved_count: discovered.unresolved_count,
                ownership_skipped: &discovered.ownership_skipped,
                acquisition_skipped: &discovered.acquisition_skipped,
            })
            .await?;
        self.complete_browser_work(job, s, lease, &discovered, &posts)
            .await?;
        Ok(posts)
    }
    pub(super) async fn process_discovered(
        &self,
        browser: &mut Browser,
        work: &Work<'_>,
        discovered: &mut discovery::Discovery,
        looked: &mut Looked,
    ) -> Result<()> {
        let Looked {
            posts,
            unresolved: checked_unresolved,
            row,
            unlisted,
        } = looked;
        let remaining = discovered
            .shortcodes
            .iter()
            .filter(|shortcode| !posts.contains_key(*shortcode) && !unlisted.has(shortcode))
            .cloned()
            .collect::<Vec<_>>();
        let job = work.job;
        let s = work.settings;
        let lease = work.lease;
        let mut skipped = BTreeSet::new();
        let mut acquisition_skipped = BTreeSet::new();
        for (index, shortcode) in remaining.iter().enumerate() {
            // Between two posts nothing is half done.
            self.make_way.check(&self.api, &self.pipe).await?;
            // The server shows the same count as the app.
            let (post, total) = self
                .pipe
                .posts()
                .await
                .unwrap_or((index as u64, remaining.len() as u64));
            lease
                .progress(json!({"phase":"posts","post":post,"total":total}))
                .await?;
            let began = wake::mark();
            let result = match work.process(browser, shortcode).await {
                Ok(post) if post.ownership_skipped => awake_since(began).map(|()| post),
                result => result,
            };
            match result {
                Ok(post) if post.acquisition_skipped => {
                    acquisition_skipped.insert(shortcode.clone());
                    *row = Default::default();
                }
                Ok(post) if post.ownership_skipped => {
                    self.record_ownership_skip(work, shortcode).await?;
                    skipped.insert(shortcode.clone());
                    *row = Default::default();
                }
                Ok(post) => {
                    self.pipe
                        .progress(Update::Post {
                            shortcode,
                            deferred: post.deferred || post.limited,
                        })
                        .await?;
                    if !post.deferred {
                        *row = Default::default();
                    }
                    let navigated = !post.without_navigation;
                    if navigated && !post.deferred {
                        self.unread.read();
                    }
                    if navigated && !post.deferred && !post.limited {
                        self.pace.progressed().await;
                    }
                    posts.insert(shortcode.clone(), post);
                    if navigated {
                        browser.rest_after_post().await?;
                    }
                }
                Err(error) => {
                    // Profile initialization is a job-level readiness gate.
                    // Its failure grants no authority to start another post.
                    if work.checkpoint_profile.get() == CheckpointProfile::Failed {
                        return Err(error);
                    }
                    // The computer slept: the post is not to blame, and the job begins again.
                    if self.slept_through(&error) {
                        return Err(error);
                    }
                    // Only this post has to be looked for in the list. The others have addresses.
                    if error.is_list_limit() {
                        unlisted.leave(shortcode, error);
                        self.pipe
                            .event(
                                "This post is only found through the list, of which no more may be read for now. The other posts go on.",
                                false,
                            )
                            .await?;
                        continue;
                    }
                    let error = self.or_network_away(error).await;
                    let Some((stage, reason)) = workflow::recoverable(&error) else {
                        return Err(error);
                    };
                    self.unread.heard(&error);
                    if self.unread.is_of_others(shortcode, &error)
                        && self.journal.asks_whose(job)?
                    {
                        return Err(Error::new(Kind::ProfileReplaced));
                    }
                    let skip_pending = if matches!(work.job.post_skip_contract, Some(1 | 2))
                        && workflow::permanent_skip(&error).is_some()
                    {
                        if !self.unread.may_pass_over(&error) {
                            return Err(Error::new(Kind::PostFailureCeiling).with_page_changed());
                        }
                        if self
                            .record_acquisition_skip(work, shortcode, stage, reason)
                            .await?
                        {
                            acquisition_skipped.insert(shortcode.clone());
                            *row = Default::default();
                            self.refresh_progress(job).await?;
                            browser.rest_after_post().await?;
                            continue;
                        }
                        true
                    } else {
                        false
                    };
                    self.defer(work, shortcode, &error, (stage, reason)).await?;
                    posts.insert(
                        shortcode.clone(),
                        PostOutcome {
                            deferred: true,
                            ..Default::default()
                        },
                    );
                    self.pipe
                        .progress(Update::Post {
                            shortcode,
                            deferred: true,
                        })
                        .await?;
                    if skip_pending
                        || error.is_other_post()
                        || (matches!(job.post_skip_contract, Some(1 | 2))
                            && error.is_settled_missing_profile_link())
                    {
                        *row = Default::default();
                    } else {
                        row.add(&error, s.consecutive_failures)?;
                    }
                    if error.kind == Kind::EmptyDocument && index + 1 < remaining.len() {
                        browser.replace_and_load_profile().await?;
                    }
                }
            }
            self.refresh_progress(job).await?;
        }
        if let Some(rest) = unlisted.rest() {
            return Err(rest);
        }
        self.check_unresolved(
            browser,
            work,
            discovered,
            checked_unresolved,
            (&mut skipped, &mut acquisition_skipped),
        )
        .await?;
        if !skipped.is_empty() || !acquisition_skipped.is_empty() {
            discovery::reread_after_skips(
                discovered,
                &skipped,
                &acquisition_skipped,
                &self.api,
                job,
                lease,
                &self.pipe,
            )
            .await?;
        }
        Ok(())
    }
    /// The post is left for a later run. What was accepted of it stays.
    async fn defer(
        &self,
        work: &Work<'_>,
        shortcode: &str,
        error: &Error,
        (stage, reason): (&str, &str),
    ) -> Result<()> {
        let (job, s, lease) = (work.job, work.settings, work.lease);
        self.pipe.trace(
            "lifecycle",
            "fail",
            "warning",
            json!({"shortcode":shortcode}),
            json!({"phase":"deferred","outcome":"deferred","kind":crate::trace::kind(error.kind)}),
            None,
        );
        let mut body = lease_body(job);
        body["stage"] = json!(stage);
        body["reason"] = json!(reason);
        let request = envelope(job.job_id, Some(shortcode), None, &body)?;
        let told = self
            .api
            .mutation(
                &mutation(&self.journal, job, s, "post.defer", &request).guarded(lease),
                &format!("/api/v1/jobs/{}/posts/{shortcode}/defer", job.job_id),
                &body,
                false,
                |value| {
                    let response: PostDeferResponse = crate::api::typed(value)?;
                    if response.shortcode != shortcode
                        || response.state != PostDeferResponseState::DeferredError
                    {
                        return Err(Error::new(Kind::Protocol));
                    }
                    Ok(())
                },
            )
            .await;
        match told {
            // The server is through with this post, or does not know it.
            Err(refused) if refused.is_refused_post() => {}
            told => told?,
        }
        let why = if error.is_refused_photo() || error.is_unread() {
            format!(" {}", error.diagnostic())
        } else {
            String::new()
        };
        self.pipe
            .news(
                News::PostLater,
                None,
                &format!(
                    "Post deferred safely after {stage}/{reason}; accepted work is preserved.{why}"
                ),
                true,
            )
            .await?;
        Ok(())
    }
    /// Opens the posts of which the list did not say enough. Those that are not to be taken go
    /// into the two sets.
    async fn check_unresolved(
        &self,
        browser: &mut Browser,
        work: &Work<'_>,
        discovered: &discovery::Discovery,
        checked_unresolved: &mut BTreeSet<String>,
        (skipped, acquisition_skipped): (&mut BTreeSet<String>, &mut BTreeSet<String>),
    ) -> Result<()> {
        let (job, lease) = (work.job, work.lease);
        if job.post_skip_contract == Some(2) {
            for shortcode in &discovered.membership_skip_candidates {
                if !checked_unresolved.insert(shortcode.clone()) {
                    continue;
                }
                lease.check().await?;
                let began = wake::mark();
                match work.check_unresolved_membership(browser, shortcode).await {
                    Ok(Some(reason)) => {
                        awake_since(began)?;
                        if self
                            .record_acquisition_skip(work, shortcode, "membership", reason)
                            .await?
                        {
                            acquisition_skipped.insert(shortcode.clone());
                        }
                        browser.rest_after_post().await?;
                    }
                    Ok(None) => {
                        self.pipe.news(News::PostUnread,None,"A registered post could not be checked reliably. It remains unfinished; other registered posts will continue.",true).await?;
                        browser.rest_after_post().await?;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if job.ownership_skip_contract == Some(1) {
            for shortcode in &discovered.ownership_skip_candidates {
                if !checked_unresolved.insert(shortcode.clone()) {
                    continue;
                }
                lease.check().await?;
                let began = wake::mark();
                match work.check_unresolved_ownership(browser, shortcode).await {
                    Ok(true) => {
                        awake_since(began)?;
                        self.record_ownership_skip(work, shortcode).await?;
                        skipped.insert(shortcode.clone());
                    }
                    Ok(false) => {}
                    Err(error)
                        if workflow::recoverable(&error).is_some()
                            && !self.slept_through(&error) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }
    pub(super) async fn record_acquisition_skip(
        &self,
        work: &Work<'_>,
        shortcode: &str,
        stage: &str,
        reason: &str,
    ) -> Result<bool> {
        if !matches!(work.job.post_skip_contract, Some(1 | 2))
            || (stage == "membership" && work.job.post_skip_contract != Some(2))
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = lease_body(work.job);
        body["stage"] = json!(stage);
        body["reason"] = json!(reason);
        body["attempts"] = json!(1);
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.skip",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::AcquisitionSkip(
            AcquisitionSkipExpectation {
                shortcode: shortcode.to_owned(),
            },
        ));
        let result = self
            .api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/skip", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await;
        match result {
            Ok(()) => {
                let skip = AcquisitionSkip {
                    shortcode: shortcode.to_owned(),
                    stage: stage.parse().map_err(|_| Error::new(Kind::Protocol))?,
                    reason: reason.parse().map_err(|_| Error::new(Kind::Protocol))?,
                };
                self.pipe
                    .progress(Update::AcquisitionSkipped {
                        skip: &skip,
                        unresolved: stage == "membership",
                    })
                    .await?;
                self.pipe.news(News::PostSkipped,None,&format!("Skipped post {shortcode}: {}. The server decides when it is tried again; saved photos stay preserved.", workflow::skip_message(reason)), false).await?;
                Ok(true)
            }
            Err(error)
                if error.code.as_deref() == Some("acquisition_skip_pending")
                    || error.is_refused_post() =>
            {
                self.pipe.event("A post still has accepted work awaiting server settlement. It remains retryable while the run continues with other posts.",true).await?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    async fn record_ownership_skip(&self, work: &Work<'_>, shortcode: &str) -> Result<()> {
        if work.job.ownership_skip_contract != Some(1) {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = lease_body(work.job);
        body["stage"] = json!("ownership");
        body["reason"] = json!("ownership_unverified");
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.defer",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
            shortcode: shortcode.to_owned(),
        }));
        let told = self
            .api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/defer", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await;
        match told {
            // It is out already.
            Err(refused) if refused.is_refused_post() => return Ok(()),
            told => told?,
        }
        self.pipe
            .news(
                News::PostOfOthers,
                None,
                "Skipped one post because ownership could not be verified.",
                false,
            )
            .await
    }
    pub(super) async fn complete_browser_work(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        lease: &Lease,
        discovered: &discovery::Discovery,
        posts: &[PostOutcome],
    ) -> Result<()> {
        lease.check().await?;
        // Pinned limit exclusions are intentional; acquisition errors remain unfinished work.
        if !discovered.coverage_closed
            || discovered.unresolved_count != 0
            || posts.iter().any(|post| post.deferred)
        {
            return Err(Error::new(Kind::IncompleteWork));
        }
        let mut body = lease_body(job);
        body["summary"] = json!({"discovered":discovered.scope_total,"history_terminal":discovered.history_terminal,"processed":posts.len()});
        if job.ownership_skip_contract == Some(1) {
            body["summary"]["ownership_skipped"] = json!(discovered.ownership_skipped.len());
        }
        if matches!(job.post_skip_contract, Some(1 | 2)) {
            body["summary"]["acquisition_skipped"] = json!(discovered.acquisition_skipped.len());
        }
        let request = envelope(job.job_id, None, None, &body)?;
        let status: JobStatusResponse = self
            .api
            .mutation(
                &mutation(&self.journal, job, s, "job.browser_seal", &request).guarded(lease),
                &format!("/api/v1/jobs/{}/complete", job.job_id),
                &body,
                false,
                |value| accept_status(value, &["processing"]),
            )
            .await?;
        if status.status != "processing" {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
}
