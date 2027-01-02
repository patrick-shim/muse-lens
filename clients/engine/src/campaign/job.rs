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
        let ended = outcome.as_ref().err().map(|error| error.kind);
        let (event, level) = match ended {
            Some(kind) if !crate::base::trace::is_rest(kind) => ("fail", "warning"),
            _ => ("end", "info"),
        };
        self.pipe.trace("lifecycle",event,level,json!({}),json!({"phase":"carousel_ingest","outcome":if outcome.is_ok(){"accepted"}else{"incomplete"},"kind":ended.map_or("unknown",crate::base::trace::kind)}),None);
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
                self.count(job, posts);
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
    /// What became of the posts of a job, for the app. A post that a visit leaves to the next job
    /// is no post of the visit, and it does not wait for this job to go on.
    pub(super) fn count(&mut self, job: &ClaimResponse, posts: Vec<PostOutcome>) {
        for post in posts {
            let left = Self::is_left(job, &post);
            self.add("posts", u64::from(!left));
            self.add("posts_left", u64::from(left));
            self.add("photos_uploaded", post.uploaded);
            self.add("slides_reused", post.reused);
            self.add("videos_declared", post.videos);
            let waits = (post.deferred || post.limited) && !left;
            self.add("posts_deferred", u64::from(waits));
            self.add("posts_outside_date_window", u64::from(post.outside));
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
        // With `begun`, or after some checkpoints, more of the list is only read after the posts.
        let (mut discovered, mut begun) = if job.resume_discovery.is_some() {
            let work = discovery::checkpoint(&self.api, job, lease, &self.pipe).await?;
            (work, None)
        } else {
            self.read_list(browser, &work, None, &mut looked).await?
        };
        // Until the list is read once in this run.
        let mut checkpoint = job.resume_discovery.as_ref();
        let checkpoint_mode = checkpoint.map(|checkpoint| checkpoint.state);
        loop {
            self.refresh_progress(job).await?;
            let worked = self
                .process_discovered(browser, &work, &mut discovered, &mut looked)
                .await;
            // Only then a swallowed error is followed by another look at the open posts.
            let list_follows = begun.is_some()
                || checkpoint
                    .is_some_and(|checkpoint| checkpoint.state == ResumeDiscoveryMode::Refresh);
            match worked {
                // Posts at the top that fail in every run would keep the rest of the list unknown.
                Err(error)
                    if error.is_of_these_posts()
                        && (begun.is_some()
                            || checkpoint.is_some_and(|checkpoint| !checkpoint.reached_end)) =>
                {
                    looked.row = Default::default();
                }
                // Lists have limits of their own. The next post asks again.
                Err(error)
                    if is_limit(&error)
                        && !error.is_list_limit()
                        && list_follows
                        && is_read_meanwhile(&discovered, &looked) =>
                {
                    self.pipe
                        .event(
                            "Enough posts were opened for now. Meanwhile more of the list is read.",
                            false,
                        )
                        .await?;
                }
                worked => worked?,
            }
            if !list_follows {
                break;
            }
            self.pipe.trace_context(json!({"campaign_id":job.campaign_id,"job_id":job.job_id,"run_id":job.run_id,"profile":job.profile.username}));
            // The last post may have left a browser that shows nothing any more.
            if browser.is_unhealthy() {
                browser.replace().await?;
            }
            (discovered, begun) = self
                .read_list(browser, &work, begun.take(), &mut looked)
                .await?;
            checkpoint = None;
            work.checkpoint_profile.set(CheckpointProfile::Ready);
        }
        // A visit asks for its end with posts whose page failed. Whether they hold it is the
        // server's to say, and if they do, the run ends as it would have without asking.
        let mut posts = looked.posts;
        Self::forget_given_up(&mut posts, &discovered);
        let has_failed = posts.values().any(|post| post.deferred);
        if posts.values().any(|post| Self::holds(job, post))
            || has_failed && discovered.is_uncovered()
        {
            return Err(self.unread.left_some());
        }
        let ended = self
            .end_browser_work(job, s, lease, &mut discovered, &mut posts, checkpoint_mode)
            .await;
        match ended {
            Err(refused)
                if has_failed
                    && (refused.is_refused_end() || refused.kind == Kind::IncompleteWork) =>
            {
                Err(self.unread.left_some())
            }
            Err(error) => Err(error),
            Ok(()) => {
                // The server has left them to the next job with the end of this one.
                let failed: Vec<String> = Self::failed(&posts).into_iter().collect();
                if !failed.is_empty() {
                    self.pipe.progress(Update::Left(&failed)).await?;
                }
                Ok(posts.into_values().collect())
            }
        }
    }
    /// The list is closed and the job ends, if the server agrees that no post is unfinished.
    async fn end_browser_work(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        lease: &Lease,
        discovered: &mut discovery::Discovery,
        posts: &mut BTreeMap<String, PostOutcome>,
        checkpoint_mode: Option<ResumeDiscoveryMode>,
    ) -> Result<()> {
        if !discovered.left {
            discovery::close(
                discovered,
                &self.api,
                job,
                &self.journal,
                s,
                lease,
                &self.pipe,
            )
            .await?;
        }
        if checkpoint_mode == Some(ResumeDiscoveryMode::Finalize) {
            let failed = Self::failed(posts);
            discovery::recheck_finalized_checkpoint(
                discovered, &failed, &self.api, job, lease, &self.pipe,
            )
            .await?;
            Self::forget_given_up(posts, discovered);
        }
        self.pipe
            .progress(Update::Scope {
                total: discovered.scope_total,
                history: discovered.history_terminal,
                coverage_closed: discovered.coverage_closed,
                unresolved_count: discovered.unresolved_count,
                ownership_skipped: &discovered.ownership_skipped,
                acquisition_skipped: &discovered.acquisition_skipped,
                finished: &discovered.finished,
            })
            .await?;
        let posts: Vec<&PostOutcome> = posts.values().collect();
        self.complete_browser_work(job, s, lease, discovered, &posts)
            .await
    }
    pub(super) async fn complete_browser_work(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        lease: &Lease,
        discovered: &discovery::Discovery,
        posts: &[&PostOutcome],
    ) -> Result<()> {
        lease.check().await?;
        // Pinned limit exclusions are intentional; acquisition errors remain unfinished work.
        if !(discovered.coverage_closed || discovered.left)
            || discovered.unresolved_count != 0
            || posts.iter().any(|post| Self::holds(job, post))
        {
            return Err(Error::new(Kind::IncompleteWork));
        }
        let mut body = lease_body(job);
        let left = posts.iter().filter(|post| Self::is_left(job, post));
        let processed = posts.len() - left.count();
        body["summary"] = json!({"discovered":discovered.scope_total,"history_terminal":discovered.history_terminal,"processed":processed,"ownership_skipped":discovered.ownership_skipped.len(),"acquisition_skipped":discovered.acquisition_skipped.len()});
        if discovered.left {
            body["list_left"] = json!(true);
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
