//! One way through the list, from the top of the profile.
use super::*;

/// How often one pass may read a page again that changed while a stop was confirmed.
pub(super) const MAX_UNSETTLED_READS: usize = 3;
/// A long list of a new profile is not read to its end first: what was found is saved in between,
/// at least so many posts. The page is left for them, and the list begins at its top again.
pub const FIRST_POSTS: usize = 36;
/// So many posts without one of before are asked about as soon as the list is cut off. Its next look
/// begins at the top, and might never get further. So many new ones are also enough to leave a list
/// that took half of a day's loads.
const MANY: usize = 300;
const LONG_LIST: u64 = 4 * FIRST_POSTS as u64;

/// Whether a list of `shown` posts is left for so many new ones among those that were seen. Each
/// time it is read about three times as far as before, so what is read again stays little beside
/// the rest. One that takes half of the loads of a day leaves the others to the other lists. Near
/// its end it is not left any more.
pub(super) fn is_enough(new: usize, seen: usize, shown: u64, factor: f64) -> bool {
    let much = new >= FIRST_POSTS && 3 * new >= 2 * seen;
    let long = new >= MANY && is_half_a_day(loads(seen, factor));
    let left = shown.saturating_sub(seen as u64);
    shown > LONG_LIST && (much || long) && 4 * left > seen as u64
}
/// The loads that so many posts of a list cost, as a part of [`LISTS_A_DAY`].
pub fn loads(posts: usize, factor: f64) -> f64 {
    (posts / POSTS_A_LOAD) as f64 * factor
}
/// The loads until a list shows enough behind so many known posts. Its first one opens the page.
pub(super) fn loads_to_new_posts(known: usize) -> i64 {
    loads(known + FIRST_POSTS, 1.0) as i64 + 1
}
/// So much for one purpose leaves too little of a day to every other work that needs a list.
pub fn is_half_a_day(loads: f64) -> bool {
    2.0 * loads >= LISTS_A_DAY as f64
}
pub(super) const POSTS_A_LOAD: usize = 12;

/// What a pass does after a look at the page.
pub(super) enum Next {
    /// Looks again at the page that it holds now.
    Look,
    /// Goes further down.
    Down,
    Finished,
}

pub(super) struct Pass<'a> {
    pub(super) reading: &'a Reading<'a>,
    number: i64,
    reload: Option<Uuid>,
    pub(super) observed: PassObservations,
    reported: Reported,
    /// So many of the observed posts were looked at.
    taken_in: usize,
    sequence: i64,
    /// The posts that need not be opened any more, or were left to be opened, when the list may be
    /// left for its posts.
    opened: Option<HashSet<String>>,
    /// The list was not left yet in this job.
    first: bool,
    pub(super) grid: Grid,
    pub(super) step: usize,
    /// Looks at the bottom of the page that showed nothing new.
    pub(super) idle: usize,
    /// Where the page last showed posts that were already known.
    connected_at: f64,
    pub(super) returned_with: Option<usize>,
    pub(super) way_down: WayDown,
    pub(super) doubts: Doubts,
    unsettled: usize,
    stop_refused: bool,
    /// The server closed the pass.
    closed: bool,
    /// The posts of before, and whether the list is known to be of the same person.
    pub(super) before: HashSet<String>,
    pub(super) known_same: bool,
    pub(super) reached_end: bool,
}
impl<'a> Pass<'a> {
    pub(super) async fn open(
        reading: &'a Reading<'a>,
        browser: &mut Browser,
        number: i64,
        begun: Option<Begun>,
    ) -> Result<Self> {
        let way_down = WayDown::begin(browser).await?;
        if number == 1 {
            browser
                .navigate(&address::profile(&reading.settings.profile))
                .await?;
        } else {
            open_again(browser).await?;
        }
        let reload = reading.full.then(Uuid::new_v4);
        // One that goes on has its posts from the server, and opened them before this.
        let first = begun.is_none() && reading.job.resume_discovery.is_none();
        let Begun {
            observed,
            reported,
            sequence,
            opened,
        } = begun.unwrap_or_default();
        let opened = reading.may_be_left_for_posts().then(|| {
            let done = reading.covered.iter().copied().map(str::to_owned);
            opened
                .into_iter()
                .chain(reading.found.iter().cloned())
                .chain(done)
                .collect()
        });
        let mut grid = browser.grid().await?;
        if grid.scroll > 1.0 {
            // Posts above the first read would never be seen.
            browser.reset().await?;
            grid = browser.grid().await?;
        }
        let mut before: HashSet<_> = reading.before().into_iter().map(str::to_owned).collect();
        // The name may also have gone to somebody else while the first posts were saved.
        before.extend(observed.by_code.keys().cloned());
        Ok(Self {
            reading,
            number,
            reload,
            taken_in: reported.len(),
            observed,
            reported,
            sequence,
            opened,
            first,
            connected_at: grid.scroll,
            grid,
            step: 0,
            idle: 0,
            returned_with: None,
            way_down,
            doubts: Doubts::default(),
            unsettled: 0,
            stop_refused: false,
            closed: false,
            before,
            known_same: reading.told_whose,
            reached_end: false,
        })
    }

    /// Goes down the list until it ends or shows enough known posts. The answer holds the
    /// posts of a new profile that are to be saved before the rest is read.
    pub(super) async fn read(
        &mut self,
        browser: &mut Browser,
        goes_on: &impl AsyncFn(usize, Option<u64>) -> Result<()>,
    ) -> Result<Option<Discovery>> {
        let settings = &self.reading.settings;
        let max_scrolls = settings.max_scrolls;
        for step in 0..max_scrolls.saturating_mul(MAX_WALKS) {
            self.step = step;
            if step - self.doubts.walk_began >= max_scrolls {
                return Err(Error::new(Kind::Grid));
            }
            self.tell(browser).await?;
            if self.went_back(browser).await? {
                continue;
            }
            let grew = self.take_in(browser).await?;
            if let Some(work) = self.leave_for_posts(browser).await? {
                return Ok(Some(work));
            }
            self.idle = if !grew && self.grid.bottom {
                self.idle + 1
            } else {
                0
            };
            let next = if self.idle >= self.patience(browser) {
                self.at_the_bottom(browser).await?
            } else {
                self.at_known_posts(browser).await?
            };
            match next {
                Next::Look => continue,
                Next::Finished => return Ok(None),
                Next::Down => {}
            }
            if settings.scan_limit > 0 && self.observed.posts.len() >= settings.scan_limit {
                return Err(Error::new(Kind::Grid));
            }
            // A second pass is nearly done, and both would begin anew.
            if self.number == 1 {
                let shown = browser.known_profile_post_count();
                goes_on(self.observed.posts.len(), shown).await?;
            }
            match self.go_down(browser).await {
                // No more of the list may be read for now, and the next look begins at its top.
                Err(rest)
                    if rest.is_list_limit()
                        && self.observed.posts.len() >= MANY
                        && self.may_be_anothers() =>
                {
                    self.asks_whose()?;
                    self.report().await?;
                    return Err(rest);
                }
                went => went?,
            }
            if step + 1 - self.doubts.walk_began >= max_scrolls {
                return Err(Error::new(Kind::Grid));
            }
        }
        Err(Error::new(Kind::Grid))
    }

    async fn tell(&self, browser: &Browser) -> Result<()> {
        let (grid, observed) = (&self.grid, self.observed.posts.len());
        let mut facts = json!({"mode":self.reading.noted_mode(),"pass":self.number,"attempt":self.step,"loaded_links":grid.observations.len(),"observed_count":observed,"bottom":grid.bottom,"scroll_y":grid.scroll.round() as i64,"max_scroll":grid.max_scroll.round() as u64,"viewport_height":grid.viewport.round() as u64});
        if let Some(total) = browser.known_profile_post_count() {
            facts["profile_total"] = json!(total);
        }
        browser
            .pipe
            .trace("discovery", "observe", "info", json!({}), facts, None);
        browser
            .pipe
            .progress(Update::ProfileTotal(grid.profile_post_count))
            .await?;
        self.reading
            .lease
            .progress(json!({"phase":"discovery","pass":self.number,"observed":observed}))
            .await
    }

    /// Posts between the last look and this one were never seen. Goes back for them, once.
    async fn went_back(&mut self, browser: &mut Browser) -> Result<bool> {
        if !self.observed.left_a_gap(&self.grid) {
            return Ok(false);
        }
        let seen = self.observed.posts.len();
        if self.returned_with != Some(seen) {
            self.returned_with = Some(seen);
            self.grid = return_to(browser, &self.grid, self.connected_at).await?;
            return Ok(true);
        }
        // Going back did not show the posts between. Save what there is, and leave
        // the coverage open so that another scan follows.
        self.observed.coverage_incomplete = true;
        Ok(false)
    }

    /// Notes what the page shows and tells the server. Whether there was anything new.
    async fn take_in(&mut self, browser: &Browser) -> Result<bool> {
        self.connected_at = self.grid.scroll;
        // Intermediate reads may already have added posts after the last
        // successful scroll. Publish them together with this final grid.
        let before = self.taken_in;
        self.observed
            .observe(&self.grid, self.reading.settings.scan_limit, false);
        self.way_down.read(browser, self.grid.height).await?;
        if !self.reading.is_head() {
            self.observed.observe_candidates(&self.grid);
        }
        let newly_observed = self.observed.posts[before..]
            .iter()
            .map(|post| post.shortcode.clone())
            .collect::<Vec<_>>();
        self.taken_in = self.observed.posts.len();
        browser
            .pipe
            .progress(Update::Discovered(&newly_observed))
            .await?;
        self.report().await?;
        Ok(!newly_observed.is_empty())
    }

    pub(super) async fn report(&mut self) -> Result<()> {
        if self.may_be_anothers() {
            return Ok(());
        }
        let unseen = self.observed.unreported(&self.reported);
        // What the server refused may be right with a corrected pin or membership.
        self.stop_refused &= !unseen
            .iter()
            .any(|post| self.reported.contains_key(&post.shortcode));
        for posts in unseen.chunks(500) {
            self.sequence += 1;
            let ack = self
                .reading
                .send(Batch {
                    observations: posts,
                    ..self.batch()
                })
                .await?;
            if ack.accepted.len() != posts.len() {
                return Err(Error::new(Kind::Protocol));
            }
            let expected = posts
                .iter()
                .map(|post| post.shortcode.as_str())
                .collect::<BTreeSet<_>>();
            for item in ack.accepted {
                if !expected.contains(item.shortcode.as_str()) {
                    return Err(Error::new(Kind::Protocol));
                }
                let index = self.observed.by_code[&item.shortcode];
                let known = standing(&self.observed.posts[index]);
                if self.reported.insert(item.shortcode, known.clone()) == Some(known) {
                    return Err(Error::new(Kind::Protocol));
                }
            }
        }
        Ok(())
    }

    /// A batch without posts that closes nothing.
    fn batch(&self) -> Batch<'static> {
        Batch {
            mode: self.reading.mode,
            pass: self.number,
            reload: self.reload,
            sequence: self.sequence,
            observations: &[],
            final_batch: false,
            reached_end: false,
            coverage_incomplete: self.observed.coverage_incomplete,
            restart_checkpoint: self.reading.restart_checkpoint
                && self.number == 1
                && self.sequence == 1,
        }
    }

    /// The posts found so far that were not opened yet.
    fn unopened(&self, opened: &HashSet<String>) -> usize {
        let posts = self.observed.posts.iter();
        posts
            .filter(|post| !opened.contains(&post.shortcode))
            .count()
    }

    /// The posts of a new profile that were found since the list was left last, when they are
    /// enough. Nothing is closed by it: only the end of the list does that.
    async fn leave_for_posts(&mut self, browser: &Browser) -> Result<Option<Discovery>> {
        let Some(opened) = &self.opened else {
            return Ok(None);
        };
        let Some(shown) = browser.known_profile_post_count() else {
            return Ok(None);
        };
        let factor = browser.settings.action_pacing.factor();
        let (new, seen) = (self.unopened(opened), self.observed.posts.len());
        // A visit to a long profile sees at the top what came since the last one. Only then it is
        // known how far down the list something else may be, and what earlier ones left is taken over.
        let looked = self.first
            && seen >= FIRST_POSTS
            && shown > LONG_LIST
            && self.reading.listed_before() > seen;
        if !looked && !is_enough(new, seen, shown, factor) {
            return Ok(None);
        }
        // They are told to the server only once it is known whose they are.
        if self.may_be_anothers() {
            return Ok(None);
        }
        let mut work = self.reading.worklist(false, false, Vec::new()).await?;
        if looked {
            // Further down they are none to leave the list for once more.
            if let Some(opened) = &mut self.opened {
                opened.extend(work.shortcodes.iter().cloned());
            }
            work.shown_total = shown as i64;
            publish_worklist(&work, &browser.pipe).await?;
            return Ok(Some(work));
        }
        // Older posts of an earlier job may be open too. They wait for the list.
        work.shortcodes
            .retain(|code| self.observed.by_code.contains_key(code));
        let Some(opened) = &mut self.opened else {
            return Ok(None);
        };
        // Without new ones the page is not left, and the server is not asked about these again.
        if work.shortcodes.iter().all(|code| opened.contains(code)) {
            opened.extend(self.observed.by_code.keys().cloned());
            return Ok(None);
        }
        work.shown_total = shown as i64;
        publish_worklist(&work, &browser.pipe).await?;
        browser
            .pipe
            .event(
                "The posts that were found so far come first. Then more of the list is read.",
                false,
            )
            .await?;
        Ok(Some(work))
    }

    /// To go on with this list after its posts so far.
    pub(super) fn left(mut self) -> Begun {
        self.observed.not_again = self.observed.by_code.keys().cloned().collect();
        let mut opened = self.opened.take().unwrap_or_default();
        opened.extend(self.observed.by_code.keys().cloned());
        Begun {
            opened,
            observed: self.observed,
            reported: self.reported,
            sequence: self.sequence,
        }
    }

    async fn at_known_posts(&mut self, browser: &mut Browser) -> Result<Next> {
        let (scan, covered) = (self.reading.scan, &self.reading.covered);
        if self.observed.coverage_incomplete && self.observed.at_known_posts(scan, covered) {
            // This pass can no longer close, so going on would only cost requests.
            return Ok(Next::Finished);
        }
        if self.stop_refused || !self.observed.may_stop(scan, covered) {
            return Ok(Next::Down);
        }
        if !self.is_settled(browser).await? {
            self.unsettled += 1;
            return Ok(if self.unsettled <= MAX_UNSETTLED_READS {
                Next::Look
            } else {
                Next::Down
            });
        }
        let ending = Batch {
            sequence: self.sequence + 1,
            final_batch: true,
            coverage_incomplete: false,
            restart_checkpoint: false,
            ..self.batch()
        };
        self.closed = closes(self.reading.send(ending).await)?;
        browser.pipe.trace("discovery","decision","info",json!({}),json!({"mode":"head_sync","outcome":if self.closed {"accepted"} else {"rejected"},"complete":self.closed,"reached_end":false,"observed_count":self.observed.posts.len()}),None);
        if self.closed {
            return Ok(Next::Finished);
        }
        // The server knows better. The end of the profile needs no stop rule.
        self.stop_refused = true;
        Ok(Next::Down)
    }

    /// Reads the page once more without moving it. A mark or a post that was
    /// still loading changes the decision here instead of being missed.
    async fn is_settled(&mut self, browser: &mut Browser) -> Result<bool> {
        let mut reads = 0;
        let again = loop {
            browser.wait(self.reading.settings.poll).await?;
            let again = browser.grid().await?;
            reads += 1;
            // One read of a page that is just being drawn decides nothing.
            if !again.coverage_incomplete || reads >= MAX_UNSETTLED_READS {
                break again;
            }
        };
        let gap = self.observed.left_a_gap(&again);
        if !gap {
            self.observed
                .observe(&again, self.reading.settings.scan_limit, false);
        }
        self.grid = again;
        Ok(!gap
            && self.observed.unreported(&self.reported).is_empty()
            && self
                .observed
                .may_stop(self.reading.scan, &self.reading.covered))
    }

    async fn go_down(&mut self, browser: &mut Browser) -> Result<()> {
        let (head, scan_limit) = (self.reading.is_head(), self.reading.settings.scan_limit);
        let observed = &mut self.observed;
        self.grid = browser
            .scroll_discovery(&self.grid, |sample| {
                if observed.left_a_gap(sample) {
                    return;
                }
                let incomplete = observed.coverage_incomplete;
                observed.observe(sample, scan_limit, true);
                if head {
                    // The read after the scroll decides, not one during it.
                    observed.coverage_incomplete = incomplete;
                } else {
                    observed.observe_candidates(sample);
                }
            })
            .await?;
        Ok(())
    }

    /// Tells the server that the pass is over. What it could not close yet is closed after
    /// the posts were looked at.
    pub(super) async fn finish(mut self, browser: &mut Browser) -> Result<Option<PassClosure>> {
        if self.reading.full && !self.reached_end {
            return Err(Error::new(Kind::Grid));
        }
        self.note_the_unusual(browser).await;
        self.sequence += 1;
        self.note_a_short_pass(browser).await?;
        if !self.closed && self.reading.is_head() && self.observed.may_close(&self.reading.covered)
        {
            self.closed = closes(self.send_the_end(true).await)?;
        }
        if self.closed {
            return Ok(None);
        }
        // The end of the list is news. Without it there is nothing to say, and the server takes
        // no empty batch: that the pass has gaps came with its last posts.
        if self.reached_end {
            self.send_the_end(false).await?;
            self.sequence += 1;
        }
        Ok(Some(PassClosure {
            mode: self.reading.mode.to_owned(),
            pass: self.number,
            reload: self.reload,
            sequence: self.sequence,
            coverage_incomplete: self.observed.coverage_incomplete,
        }))
    }

    async fn send_the_end(&self, final_batch: bool) -> Result<DiscoveryResponse> {
        self.reading
            .send(Batch {
                final_batch,
                reached_end: self.reached_end,
                ..self.batch()
            })
            .await
    }

    async fn note_the_unusual(&self, browser: &mut Browser) {
        self.observed.trace_membership(&browser.pipe, self.number);
        let posts = &self.observed.posts;
        if !self.reading.is_head() {
            if browser
                .known_profile_post_count()
                .is_some_and(|expected| posts.len() as u64 != expected)
            {
                browser.report_grid_membership().await;
            }
        } else if self.reached_end {
            let unknown = posts
                .iter()
                .filter(|post| post.pin_state == "unknown")
                .count();
            if unknown > 0 {
                // An unfamiliar mark on a post prevents every early stop. Leave a trace.
                browser.pipe.trace("discovery","observe","warning",json!({}),json!({"phase":"grid_membership","reason":"ambiguous","observed_count":unknown}),None);
            }
        }
    }

    /// Before the batch that ends the pass: after it, a crash would lose the note.
    async fn note_a_short_pass(&self, browser: &Browser) -> Result<()> {
        let seen = self.observed.seen();
        if self.reading.scan == ScanMode::Everything
            && self.number == self.reading.passes()
            && self.reached_end
            && !self.observed.coverage_incomplete
            && let Some(shown) = browser.known_profile_post_count()
            && Shortfall::of(Some(shown), seen) == Shortfall::Far
        {
            let short = json!({"shown":shown,"found":seen,"last_shortcode":last_post(&self.grid)});
            self.reading.record_short_pass(short).await?;
        }
        Ok(())
    }
}

/// Loads the page anew and stands at its top.
pub(super) async fn open_again(browser: &mut Browser) -> Result<()> {
    let url = address::profile(&browser.settings.profile);
    browser.reload(&url).await?;
    browser.reset().await
}

/// Go back to where the page still showed known posts.
pub(super) async fn return_to(browser: &mut Browser, grid: &Grid, scroll: f64) -> Result<Grid> {
    if (grid.scroll - scroll).abs() <= 1.0 {
        browser.wait(browser.settings.poll).await?;
        return browser.grid().await;
    }
    match browser
        .seek_grid_position(grid, scroll, GridMotion::RestorePosition)
        .await
    {
        Err(error) if error.kind == Kind::Grid && !error.is_grid_route_refusal() => {
            browser.grid().await
        }
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far a list is read each time until its end, and the most loads of one time.
    fn times(posts: usize, factor: f64) -> (Vec<usize>, usize) {
        let (mut times, mut opened, mut loads) = (Vec::new(), 0, 0);
        while opened < posts {
            let seen = (opened..=posts)
                .step_by(POSTS_A_LOAD)
                .find(|seen| is_enough(seen - opened, *seen, posts as u64, factor))
                .unwrap_or(posts);
            loads += seen / POSTS_A_LOAD;
            times.push(seen);
            opened = seen;
        }
        (times, loads)
    }
    #[test]
    fn a_long_list_is_read_in_few_parts() {
        assert_eq!(times(935, 4.0), (vec![36, 108, 324, 935], 116));
        assert_eq!(times(2_000, 1.0), (vec![36, 108, 324, 972, 2_000], 286));
        // After a 429 a day has 125 loads and as many posts.
        let (parts, loads) = times(2_000, 4.0);
        assert_eq!(parts, [36, 108, 324, 756, 1_056, 1_356, 2_000]);
        assert!(loads / 16 < 125 / 2, "{loads}");
    }
}
