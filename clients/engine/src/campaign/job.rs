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
        let unclear = Some(crate::base::error::RateLimitSource::UnclearNotice);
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
        self.pipe.trace("lifecycle",if outcome.is_ok(){"end"}else{"fail"},if outcome.is_ok(){"info"}else{"warning"},json!({}),json!({"phase":"carousel_ingest","outcome":if outcome.is_ok(){"accepted"}else{"incomplete"},"kind":outcome.as_ref().err().map_or("unknown",|error|crate::base::trace::kind(error.kind))}),None);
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
        let policy: muselens_core::photos::media::AnalysisPolicy =
            serde_json::from_value(job.configuration.document["processing"].clone())
                .map_err(crate::base::error::protocol)?;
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
                if error.is_of_these_posts()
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
