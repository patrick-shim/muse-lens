//! The posts of a list, one after another: taken, left for later or looked at once more.
use super::*;

impl Runner {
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
        let mut remaining = discovered
            .shortcodes
            .iter()
            .filter(|shortcode| !posts.contains_key(*shortcode) && !unlisted.has(shortcode))
            .cloned()
            .collect::<Vec<_>>();
        // What an earlier run had to leave would be the first of each new one again. The new posts
        // come before.
        let only_in_list = self.journal.only_in_list();
        remaining.sort_by_key(|shortcode| only_in_list.contains(shortcode));
        let job = work.job;
        let s = work.settings;
        let lease = work.lease;
        let mut skipped = BTreeSet::new();
        let mut acquisition_skipped = BTreeSet::new();
        // A profile that has another name now looks like posts of somebody else. They are thrown
        // away once one post shows that the profile still has its name, or all were opened.
        let mut of_others = Vec::new();
        let visit = job.visit_contract == Some(1);
        for (index, shortcode) in remaining.iter().enumerate() {
            // Before any wait, as a run that ends in it would open them once more.
            self.throw_away(work, &mut of_others, &mut skipped, posts, false)
                .await?;
            // Between two posts nothing is half done.
            self.make_way.check(&self.api, &self.pipe).await?;
            if only_in_list.contains(shortcode)
                && let Some(rest) = unlisted.waits()
            {
                unlisted.leave(shortcode, rest);
                continue;
            }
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
            let judged = self.pipe.photos_judged().await;
            let result = match work.process(browser, shortcode).await {
                Err(error) if error.is_other_author() => awake_since(began).and(Err(error)),
                result => result,
            };
            if self.pipe.photos_judged().await > judged {
                self.unread.judged();
            }
            match result {
                Ok(post) if post.acquisition_skipped => {
                    acquisition_skipped.insert(shortcode.clone());
                    *row = Default::default();
                }
                Ok(post) if visit && post.limited => {
                    *row = Default::default();
                    let rest = (&remaining[index..], discovered.finished.as_slice());
                    let kept = (&mut *posts, &mut *unlisted);
                    if self.leave_to_next(job, rest, post, kept).await? {
                        break;
                    }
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
                        self.only_in_the_list(unlisted, shortcode, error).await?;
                        continue;
                    }
                    let error = self.or_network_away(error).await;
                    let Some((stage, reason)) = workflow::recoverable(&error) else {
                        return Err(error);
                    };
                    if self.unread.is_of_others(shortcode, &error)
                        && self.journal.asks_whose(job)?
                    {
                        return Err(Error::new(Kind::ProfileReplaced));
                    }
                    if error.is_other_author() {
                        of_others.push((shortcode.clone(), error));
                        *row = Default::default();
                        continue;
                    }
                    self.unread.heard(&error);
                    // It would take of the list again before the new posts, perhaps for nothing.
                    if browser.needed_the_list(shortcode) {
                        self.journal.keep_only_in_list(shortcode)?;
                    }
                    // More posts would only be opened for nothing. This one is not to blame.
                    if self
                        .unread
                        .is_no_photo_judged(&error, s.consecutive_failures)
                    {
                        return Err(Error::person_check_unavailable());
                    }
                    let skip_pending = if workflow::permanent_skip(&error).is_some() {
                        if !self.unread.may_pass_over(&error) {
                            return Err(Error::new(Kind::PostFailureCeiling).with_page_changed());
                        }
                        if self
                            .record_acquisition_skip(work, shortcode, stage, reason)
                            .await?
                        {
                            acquisition_skipped.insert(shortcode.clone());
                            self.refresh_progress(job).await?;
                            if error.is_photo_set_aside() {
                                // Nothing was wrong with the page. A server that sets every photo
                                // aside must not use up the posts.
                                row.add(&error, s.consecutive_failures)?;
                            } else {
                                *row = Default::default();
                            }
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
                        || error.is_settled_missing_profile_link()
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
        self.throw_away(work, &mut of_others, &mut skipped, posts, true)
            .await?;
        if let Some(rest) = unlisted.rest() {
            return Err(rest);
        }
        self.check_unresolved(
            browser,
            work,
            discovered,
            checked_unresolved,
            &mut acquisition_skipped,
        )
        .await?;
        if !skipped.is_empty() || !acquisition_skipped.is_empty() {
            let failed = Self::failed(posts);
            discovery::reread_after_skips(
                discovered,
                (&skipped, &acquisition_skipped),
                &failed,
                &self.api,
                job,
                lease,
                &self.pipe,
            )
            .await?;
        }
        Ok(())
    }
    /// The post waits until more of the list may be read.
    async fn only_in_the_list(
        &self,
        unlisted: &mut Unlisted,
        shortcode: &str,
        error: Error,
    ) -> Result<()> {
        unlisted.leave(shortcode, error);
        self.journal.keep_only_in_list(shortcode)?;
        self.pipe.trace(
            "navigation",
            "decision",
            "warning",
            json!({"shortcode":shortcode}),
            json!({"phase":"anchor_search","outcome":"deferred","reason":"limit"}),
            None,
        );
        self.pipe
            .event(
                "This post is only found through the list, of which no more may be read for now. The other posts go on.",
                false,
            )
            .await
    }
    /// Has the server remember that the posts are of somebody else, so that they are not opened
    /// again. One of before may not do so for a post with photos. Such a post is left for later, and
    /// so are all when the profile may have another name now. Until the `last` one they only wait.
    async fn throw_away(
        &self,
        work: &Work<'_>,
        of_others: &mut Vec<(String, Error)>,
        skipped: &mut BTreeSet<String>,
        posts: &mut BTreeMap<String, PostOutcome>,
        last: bool,
    ) -> Result<()> {
        // Where no post says it, the list does, when this run read it under this name, or the owner.
        // The owner's word counts at once: the server counts no page of a visit before it hears of it.
        if of_others.is_empty() {
            return Ok(());
        }
        let named = self.unread.knows_the_profile()
            || self.journal.told_whose(work.job)
            || last
                && (work.job.resume_discovery.is_none()
                    || work.checkpoint_profile.get() == CheckpointProfile::Ready);
        if !named && !last {
            return Ok(());
        }
        for (shortcode, error) in of_others.drain(..) {
            if named && self.record_ownership_skip(work, &shortcode).await? {
                skipped.insert(shortcode);
                continue;
            }
            let why = workflow::recoverable(&error).ok_or_else(|| error.clone())?;
            self.defer(work, &shortcode, &error, why).await?;
            let deferred = true;
            self.pipe
                .progress(Update::Post {
                    shortcode: &shortcode,
                    deferred,
                })
                .await?;
            posts.insert(
                shortcode,
                PostOutcome {
                    deferred,
                    ..Default::default()
                },
            );
        }
        Ok(())
    }
    /// The server leaves the first of these posts to the next job, and the job is one visit. True
    /// when the visit is over with that: the server has left all the others with it then, so
    /// nobody asks for them. They do not wait for this job and have not failed. What an earlier
    /// run of the job took stays taken.
    async fn leave_to_next(
        &self,
        job: &ClaimResponse,
        (rest, finished): (&[String], &[String]),
        post: PostOutcome,
        (posts, unlisted): (&mut BTreeMap<String, PostOutcome>, &mut Unlisted),
    ) -> Result<bool> {
        let Some((shortcode, others)) = rest.split_first() else {
            return Ok(false);
        };
        if !post.without_navigation {
            self.unread.read();
        }
        let over = post.without_navigation && !is_of_the_next_job(job, shortcode);
        let mut left = vec![shortcode.clone()];
        posts.insert(shortcode.clone(), post);
        for code in others.iter().filter(|_| over) {
            let outcome = PostOutcome {
                limited: !finished.contains(code),
                without_navigation: true,
                ..Default::default()
            };
            if outcome.limited {
                left.push(code.clone());
            }
            posts.insert(code.clone(), outcome);
        }
        if over {
            // Those that waited for the list were left with the others.
            for code in unlisted.forget() {
                let outcome = PostOutcome {
                    limited: true,
                    without_navigation: true,
                    ..Default::default()
                };
                posts.insert(code.clone(), outcome);
                left.push(code);
            }
        }
        self.pipe.progress(Update::Left(&left)).await?;
        Ok(over)
    }
    /// Those whose page failed in this run.
    pub(super) fn failed(posts: &BTreeMap<String, PostOutcome>) -> BTreeSet<String> {
        let failed = posts.iter().filter(|(_, post)| post.deferred);
        failed.map(|(shortcode, _)| shortcode.clone()).collect()
    }
    /// A post that failed and that the server gave up since is skipped, as its list says. So the job
    /// neither waits for it nor leaves it.
    pub(super) fn forget_given_up(
        posts: &mut BTreeMap<String, PostOutcome>,
        discovered: &discovery::Discovery,
    ) {
        posts.retain(|code, post| {
            let mut skips = discovered.acquisition_skipped.iter();
            !post.deferred || !skips.any(|skip| skip.shortcode == *code)
        });
    }
    /// Whether this post is one that a job that is one visit leaves to the next job: one over its
    /// share, and one whose page failed. The server leaves the second kind when it takes the end
    /// of the job, and only if the job has nothing of the post. So it counts as left once the job
    /// has ended, and until then it waits like any other.
    pub(super) fn is_left(job: &ClaimResponse, post: &PostOutcome) -> bool {
        job.visit_contract == Some(1) && (post.limited || post.deferred)
    }
    /// Whether this post keeps the app from asking for the end of its job, because a later run of
    /// the same job has to open it again.
    pub(super) fn holds(job: &ClaimResponse, post: &PostOutcome) -> bool {
        post.deferred && !Self::is_left(job, post)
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
            json!({"phase":"deferred","outcome":"deferred","kind":crate::base::trace::kind(error.kind)}),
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
                    let response: PostDeferResponse = crate::server::api::typed(value)?;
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
    /// into the set.
    async fn check_unresolved(
        &self,
        browser: &mut Browser,
        work: &Work<'_>,
        discovered: &discovery::Discovery,
        checked_unresolved: &mut BTreeSet<String>,
        acquisition_skipped: &mut BTreeSet<String>,
    ) -> Result<()> {
        let lease = work.lease;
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
                }
                Ok(None) => {
                    self.pipe.news(News::PostUnread,None,"A registered post could not be checked reliably. It remains unfinished; other registered posts will continue.",true).await?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}
/// The server leaves a post that was made after the job began, whether the job has its share of
/// posts or not, and with it only the others like it. Such an answer does not end a visit.
fn is_of_the_next_job(job: &ClaimResponse, shortcode: &str) -> bool {
    job.scope.as_ref().is_some_and(|scope| {
        let began = scope.published_at_or_before.utc();
        muselens_core::collection::visit::comes_too_late(shortcode, began, Utc::now())
    })
}
