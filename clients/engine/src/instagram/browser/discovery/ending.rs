//! The page loads nothing more. Is that the end of the list?
use super::*;

/// How often one pass goes down the profile to confirm a doubtful end.
pub(super) const MAX_WALKS: usize = 4;
/// How often the end of the page is brought into view again before it is believed.
pub(super) const MAX_NUDGES: usize = 3;
/// How many seconds the end of a profile is watched when every post that it names was seen.
pub(super) const ALL_SEEN_WAIT: f64 = 4.0;
/// The deepest end of the page so far, as an index of the observed posts.
#[derive(Clone, Copy)]
pub(super) struct DoubtfulEnd {
    pub(super) post: usize,
    /// A way down without a failed request ended here.
    pub(super) clean: bool,
}

/// What one pass remembers about ends that it did not believe.
#[derive(Default)]
pub(super) struct Doubts {
    end: Option<DoubtfulEnd>,
    /// Ways down the list before this one.
    walks: usize,
    /// The step at which this way down began.
    pub(super) walk_began: usize,
    /// How often the end was brought into view again, and with how many posts seen.
    nudges: usize,
    nudged_with: usize,
}

/// What the page looked like when it loaded nothing more.
struct End {
    /// The number of posts that the profile names.
    shown: Option<u64>,
    seen: usize,
    shortfall: Shortfall,
    /// The last post of the page, as an index of the observed ones.
    post: Option<usize>,
    /// A request failed on this way down.
    failed: bool,
    /// An earlier way down got further.
    above: bool,
}

impl Pass<'_> {
    /// Every post that the profile names was seen, so nothing is left to load.
    fn all_seen(&self, browser: &Browser) -> bool {
        browser
            .known_profile_post_count()
            .is_some_and(|shown| shown > 0 && shown == self.observed.seen() as u64)
    }

    /// How many looks at the bottom without anything new are enough. With every post seen
    /// one is, and a longer wait would only look like a standstill.
    pub(super) fn patience(&self, browser: &Browser) -> usize {
        let checks = self.reading.settings.idle_checks;
        if self.all_seen(browser) {
            checks.min(1)
        } else {
            checks
        }
    }

    pub(super) async fn at_the_bottom(&mut self, browser: &mut Browser) -> Result<Next> {
        self.refuse_an_empty_page(browser).await?;
        if self.grew_after_all(browser).await? {
            return Ok(Next::Look);
        }
        self.reading.lease.check().await?;
        let shown = browser.known_profile_post_count();
        if self.nudged(browser, shown).await? {
            return Ok(Next::Look);
        }
        let end = self.end(browser, shown).await?;
        if self.is_doubtful(&end)
            && !self.observed.coverage_incomplete
            && self.walks_again(browser, &end).await?
        {
            return Ok(Next::Look);
        }
        self.asks_whose()?;
        // What was held back until then.
        self.report().await?;
        self.reached_end = true;
        browser.pipe.trace("discovery","end","info",json!({}),json!({"phase":"growth","outcome":"complete","reached_end":true,"observed_count":self.observed.posts.len()}),None);
        Ok(Next::Finished)
    }

    /// A profile that says that it has no posts has been read to its end.
    async fn refuse_an_empty_page(&self, browser: &Browser) -> Result<()> {
        let grid = &self.grid;
        if !grid.observations.is_empty()
            || !grid.unresolved_members.is_empty()
            || browser.known_profile_post_count() == Some(0)
        {
            return Ok(());
        }
        let _ = browser
            .pipe
            .event(
                &format!(
                    "Browser refusal: discovery; reason=empty_bottom; loaded={}; observed={}; scroll_y={:.0}; height={:.0}; viewport={:.0}; max_scroll={:.0}.",
                    grid.observations.len(), self.observed.posts.len(), grid.scroll,
                    grid.height, grid.viewport, grid.max_scroll
                ),
                true,
            )
            .await;
        Err(Error::new(Kind::Grid))
    }

    async fn grew_after_all(&mut self, browser: &mut Browser) -> Result<bool> {
        let media = self.reading.settings.media;
        let mut deadline = ReadinessDeadline::new(
            if self.all_seen(browser) {
                media.min(ALL_SEEN_WAIT)
            } else {
                media
            },
            browser.budget_pauses(),
        );
        let mut last_status = Instant::now();
        browser
            .search_status("Waiting for discovery grid", &self.grid, self.step)
            .await?;
        let (head, observed) = (self.reading.is_head(), &mut self.observed);
        let Some(current) = browser
            .wait_for_grid_growth(
                &self.grid,
                &mut deadline,
                self.step,
                &mut last_status,
                |sample| {
                    observed.coverage_incomplete |= sample.coverage_incomplete;
                    if !head {
                        observed.observe_candidates(sample);
                    }
                },
            )
            .await?
        else {
            return Ok(false);
        };
        browser.pipe.trace("discovery","end","info",json!({}),json!({"phase":"growth","loaded_links":current.observations.len(),"bottom":current.bottom,"outcome":"accepted"}),None);
        self.grid = current;
        self.idle = 0;
        Ok(true)
    }

    /// The profile names more posts. After a failed request the page only tries
    /// again when its end comes into view again. The number itself proves
    /// nothing, so this happens a few times at most.
    async fn nudged(&mut self, browser: &mut Browser, shown: Option<u64>) -> Result<bool> {
        let seen = self.observed.seen();
        if self.doubts.nudged_with != seen {
            self.doubts.nudged_with = seen;
            self.doubts.nudges = 0;
        }
        let allowed = match shown {
            _ if self.reading.scan == ScanMode::NewPosts && self.is_the_end(None) => 0,
            Some(shown) if shown > seen as u64 + COUNT_TOLERANCE => MAX_NUDGES,
            Some(shown) if shown > seen as u64 => 1,
            _ => 0,
        };
        if self.doubts.nudges >= allowed {
            return Ok(false);
        }
        self.doubts.nudges += 1;
        self.grid = browser.scroll(&self.grid, Some("up")).await?;
        self.idle = 0;
        Ok(true)
    }

    /// A name on Instagram that was given up can become somebody else's. The whole list without
    /// one post of before is that, or the same person began anew: only the owner can tell.
    pub(super) fn asks_whose(&mut self) -> Result<()> {
        if self.observed.seen() > 0 && self.may_be_anothers() && self.reading.asks_whose()? {
            return Err(Error::new(Kind::ProfileReplaced));
        }
        self.known_same = true;
        Ok(())
    }
    /// Until a post of before is seen, or the owner told whose it is, nothing of the list is told
    /// to the server: its posts would be opened and their photos kept.
    pub(super) fn may_be_anothers(&mut self) -> bool {
        if !self.known_same && self.observed.seen() > 0 {
            self.known_same = !self.observed.shows_none_of(&self.before);
        }
        !self.known_same
    }

    fn is_the_end(&self, shown: Option<u64>) -> bool {
        self.observed
            .is_the_end(&self.grid, &self.reading.covered, shown)
    }

    async fn end(&self, browser: &Browser, shown: Option<u64>) -> Result<End> {
        let seen = self.observed.seen();
        let missing = shown.is_none_or(|shown| shown > seen as u64);
        let post = self.observed.end_of(&self.grid);
        Ok(End {
            shown,
            seen,
            shortfall: Shortfall::of(shown, seen),
            post,
            failed: missing && self.way_down.failed(browser).await?,
            above: missing && self.doubts.end.is_some_and(|last| post < Some(last.post)),
        })
    }

    /// Later scans never look below the end of a first pass again, so a page that
    /// only stopped loading would hide its older posts for good. A scan for new
    /// posts that shows no known one at its end has the same doubt. The number
    /// may also be wrong. The same end on a page loaded anew settles it.
    /// After a failed request, or above an earlier end, the page may go on.
    fn is_doubtful(&self, end: &End) -> bool {
        let may_go_on = end.failed || end.above;
        match self.reading.scan {
            ScanMode::NewPosts if may_go_on => !self.is_the_end(None),
            ScanMode::NewPosts => !self.is_the_end(end.shown),
            ScanMode::Everything if may_go_on => true,
            ScanMode::Everything if self.reading.full => false,
            ScanMode::Everything => match end.shortfall {
                Shortfall::Usual => false,
                // A page whose first load was not even full has ended.
                Shortfall::Unknown => end.seen as u64 >= PAGE_LOAD,
                Shortfall::Doubtful | Shortfall::Far => true,
            },
        }
    }

    /// Without a number to compare with, or far below it, a scan for new posts
    /// stays open instead: another one follows, and nothing is lost. Without a
    /// list of known posts every scan ends like this, so it settles.
    fn can_settle(&self, end: &End) -> bool {
        self.reading.scan == ScanMode::Everything
            || self.reading.job.covered_posts.is_none()
            || (self.reading.covered.is_empty() && end.shortfall == Shortfall::Unknown)
            || !matches!(end.shortfall, Shortfall::Unknown | Shortfall::Far)
    }

    /// Goes down the list once more to see whether it ends at the same post. When it no
    /// longer does, the pass keeps what the ways down so far have proven.
    async fn walks_again(&mut self, browser: &mut Browser, end: &End) -> Result<bool> {
        let can_settle = self.can_settle(end);
        // A failure counts less when few posts can be missing: another request of
        // the page may fail every time.
        let few = end.shortfall == Shortfall::Usual
            || (end.shortfall == Shortfall::Unknown && (end.seen as u64) < PAGE_LOAD);
        // Only the deepest end so far can be confirmed. A walk that stopped
        // above a post of an earlier one did not see the end.
        let same_end = self.doubts.end.is_some_and(|last| {
            Some(last.post) == end.post && (few || (last.clean && !end.failed))
        });
        if !can_settle || same_end || self.doubts.walks + 1 >= MAX_WALKS {
            // Another end every time: the page does not load reliably.
            self.observed.coverage_incomplete = !can_settle || !same_end;
            return Ok(false);
        }
        self.doubts.walks += 1;
        self.doubts.walk_began = self.step + 1;
        if let Some(post) = end.post
            && self
                .doubts
                .end
                .is_none_or(|last| post > last.post || (post == last.post && !last.clean))
        {
            self.doubts.end = Some(DoubtfulEnd {
                post,
                clean: !end.failed,
            });
        }
        browser.pipe.trace(
            "discovery",
            "end",
            "warning",
            json!({}),
            json!({"phase":"growth","outcome":"incomplete","observed_count":end.seen}),
            None,
        );
        self.way_down = WayDown::begin(browser).await?;
        open_again(browser).await?;
        self.grid = browser.grid().await?;
        self.doubts.nudges = 0;
        self.returned_with = None;
        self.idle = 0;
        Ok(true)
    }
}
