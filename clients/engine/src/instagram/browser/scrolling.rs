//! Going on in the list of posts, and back to a place in it.
use super::*;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum GridMotion {
    Discovery,
    Search,
    RestorePosition,
    RecheckPosition,
}

impl Browser {
    pub async fn reset(&mut self) -> Result<()> {
        let result = async {
            self.action_pause(Action::Scroll).await?;
            let dispatch = self
                .act(Action::Scroll, &scripts::reset(&self.settings.profile)?)
                .await;
            let unknown = dispatch
                .as_ref()
                .is_err_and(|error| error.kind == Kind::PipeTimeout);
            match dispatch {
                Ok(result) if matches!(result.as_str(), "reset" | "top") => {}
                Err(error) if error.kind == Kind::PipeTimeout => {}
                Ok(result) => {
                    let reason = grid_dispatch_reason(&result);
                    let _ = self
                        .pipe
                        .event(
                            &format!("Browser refusal: profile_reset; reason={reason}."),
                            true,
                        )
                        .await;
                    return Err(if result == "wrong_page" {
                        self.list_gone(GridRouteRefusal::Reset).await
                    } else {
                        Error::new(Kind::Grid)
                    });
                }
                Err(error) => return Err(error),
            }
            let mut deadline =
                ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
            let mut first_geometry = None;
            loop {
                let grid = match self.grid_until(&mut deadline).await {
                    Err(error) if unknown && error.is_grid_route_refusal() => {
                        return Err(Error::new(Kind::PipeTimeout));
                    }
                    result => result?,
                };
                if grid.scroll <= 1.0 {
                    return Ok(());
                }
                let first = first_geometry.get_or_insert((grid.scroll, grid.height, grid.viewport));
                if deadline.expired(self.budget_pauses()) {
                    // These are the first/last existing post-dispatch reads,
                    // not an invented pre-reset snapshot or another grid read.
                    let _ = self.pipe.event(&format!(
                        "Browser failure: profile_reset; reason=top_not_observed; unknown_acknowledgement={unknown}; first_y={}; first_height={}; first_viewport={}; last_y={}; last_height={}; last_viewport={}.",
                        grid_diagnostic_number(first.0), grid_diagnostic_number(first.1),
                        grid_diagnostic_number(first.2), grid_diagnostic_number(grid.scroll),
                        grid_diagnostic_number(grid.height), grid_diagnostic_number(grid.viewport),
                    ), true).await;
                    return Err(Error::new(Kind::Grid));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    pub async fn scroll(&mut self, before: &Grid, search: Option<&str>) -> Result<Grid> {
        let (script, motion) = if let Some(direction) = search {
            (
                scripts::search(&self.settings.profile, direction)?,
                GridMotion::Search,
            )
        } else {
            (
                scripts::scroll(&self.settings.profile)?,
                GridMotion::Discovery,
            )
        };
        self.scroll_script(before, &script, motion, |_| {}).await
    }
    /// Retain intermediate membership in the current discovery pass. The final
    /// snapshot remains the caller's source of geometry and bottom evidence.
    pub(super) async fn scroll_discovery(
        &mut self,
        before: &Grid,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        let script = scripts::scroll(&self.settings.profile)?;
        let pacing = self.settings.action_pacing.clone();
        let in_one_go = pacing.reads_in_one_go();
        let poll = if in_one_go {
            self.settings.poll.min(LIST_POLL)
        } else {
            self.settings.poll
        };
        let grown;
        let mut before = before;
        if before.bottom && in_one_go {
            let usual = pacing.time_for_more();
            if !usual.is_zero()
                && let Some(more) = self.more_of_the_list(before, usual, poll).await?
            {
                observe(&more);
                grown = more;
                before = &grown;
            }
            self.list_scrolls = 0;
        }
        let action = self.scroll_from(before);
        let rest = if in_one_go {
            pacing.list_rest(self.list_scrolls)
        } else {
            pacing.sample(action)
        };
        let paced = async {
            pacing.announce_for(Some(&self.pipe), action, rest).await?;
            self.pause_for(action, rest).await
        }
        .await
        .map_err(|error| error.at_local_operation(LocalOperation::ProfileGrid))?;
        self.list_scrolls = if !in_one_go {
            0
        } else if rest.is_zero() {
            self.list_scrolls + 1
        } else {
            1
        };
        self.count_scroll(action, before);
        let time = (paced, poll);
        self.scroll_after(
            time,
            action,
            before,
            &script,
            GridMotion::Discovery,
            observe,
        )
        .await
    }
    /// Posts come in groups that are higher than one scroll, and only a group costs Instagram a
    /// request. A longer list or its end makes the next scroll count, and so does a way that is
    /// longer than any group. How far one scroll goes depends on the window. While a group is on
    /// its way, a sign that is lower than any post stands below the list. That is the same request.
    fn scroll_from(&self, before: &Grid) -> Action {
        let (height, scroll, free) = self.list_counted;
        if before.bottom
            || (before.height - height).abs() > LOADING_SIGN
            || (before.scroll - scroll).abs() > FREE_WAY
            || free >= FREE_SCROLLS
        {
            Action::Scroll
        } else {
            Action::LoadedPosts
        }
    }
    pub(super) fn last_scroll_counted(&self) -> bool {
        self.list_counted.2 == 0
    }
    fn count_scroll(&mut self, action: Action, before: &Grid) {
        let (height, scroll, free) = self.list_counted;
        self.list_counted = if action == Action::Scroll {
            (before.height, before.scroll, 0)
        } else {
            (height, scroll, free + 1)
        };
    }
    /// The page ends here, but its next posts may still be on their way. Another scroll
    /// would not bring them sooner, so look for them during the usual time.
    async fn more_of_the_list(
        &mut self,
        before: &Grid,
        time: Duration,
        poll: f64,
    ) -> Result<Option<Grid>> {
        let end = Instant::now() + time;
        let mut last: Option<Grid> = None;
        loop {
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let current = self.grid_until(&mut deadline).await?;
            let grew = grid_grew(before, &current);
            // The page may be just drawing the new posts. Two equal reads are settled.
            if grew
                && !current.coverage_incomplete
                && last.as_ref().is_some_and(|last| {
                    last.height == current.height && codes(last) == codes(&current)
                })
            {
                return Ok(Some(current));
            }
            if Instant::now() >= end {
                return Ok(grew.then_some(current));
            }
            last = Some(current);
            self.wait(poll).await?;
        }
    }
    pub(super) async fn seek_grid_position(
        &mut self,
        before: &Grid,
        target_y: f64,
        motion: GridMotion,
    ) -> Result<Grid> {
        let script = scripts::seek(&self.settings.profile, target_y)?;
        self.scroll_script(before, &script, motion, |_| {}).await
    }
    pub(super) async fn scroll_script(
        &mut self,
        before: &Grid,
        script: &str,
        motion: GridMotion,
        observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        // Through posts that the page has already it waits as long, and uses up no list.
        let action = self.scroll_from(before);
        let pacing = self.settings.action_pacing.clone();
        let rest = pacing.sample(Action::Scroll);
        let paced = async {
            pacing.announce_for(Some(&self.pipe), action, rest).await?;
            self.pause_for(action, rest).await
        }
        .await
        .map_err(|error| error.at_local_operation(LocalOperation::ProfileGrid))?;
        self.count_scroll(action, before);
        let time = (paced, self.settings.poll);
        self.scroll_after(time, action, before, script, motion, observe)
            .await
    }
    /// The scroll itself, after the time before it.
    async fn scroll_after(
        &mut self,
        (paced, poll): (Duration, f64),
        action: Action,
        before: &Grid,
        script: &str,
        motion: GridMotion,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Grid> {
        let result = async {
            let fresh;
            let before = if paced.is_zero() {
                before
            } else {
                fresh = loop {
                    let grid = self.grid().await?;
                    observe(&grid);
                    // The grid may have taken longer than the permit.
                    if self.settings.action_pacing.pace().is_none() || self.permitted(action) {
                        break grid;
                    }
                    self.paused(self.ask(action)).await?;
                };
                &fresh
            };
            let dwell_end = self.dwell_deadline(self.settings.scroll_delay);
            let dispatch = self.act(action, script).await;
            let unknown = dispatch
                .as_ref()
                .is_err_and(|e| e.kind == Kind::PipeTimeout);
            if !unknown {
                let result = dispatch?;
                if !matches!(result.as_str(), "scrolled" | "bottom" | "edge") {
                    let reason = grid_dispatch_reason(&result);
                    let _ = self
                        .pipe
                        .event(
                            &format!("Browser refusal: profile_scroll; reason={reason}."),
                            true,
                        )
                        .await;
                    return Err(if result == "wrong_page" {
                        self.list_gone(GridRouteRefusal::Scroll).await
                    } else {
                        Error::new(Kind::Grid)
                    });
                }
                if matches!(result.as_str(), "bottom" | "edge") {
                    return self.grid().await;
                }
            }
            let preserve_unknown_scroll = |error: Error| {
                if unknown && error.is_grid_route_refusal() {
                    Error::new(Kind::PipeTimeout)
                } else {
                    error
                }
            };
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut last = before.clone();
            let mut stable = 0;
            let require_offset_progress = matches!(
                motion,
                GridMotion::RestorePosition | GridMotion::RecheckPosition
            );
            loop {
                let current = self
                    .grid_until(&mut deadline)
                    .await
                    .map_err(preserve_unknown_scroll)?;
                observe(&current);
                // Rehydration alone cannot establish that a seek with an unknown
                // acknowledgment changed position. Do not admit another such seek.
                let changed = if require_offset_progress {
                    (current.scroll - before.scroll).abs() > 1.0
                } else {
                    grid_changed(before, &current)
                };
                if (current.scroll - last.scroll).abs() <= 1.0
                    && current.height == last.height
                    && codes(&current) == codes(&last)
                {
                    stable += 1;
                } else {
                    stable = 0;
                }
                let deadline_expired = deadline.expired(self.budget_pauses());
                // A smooth seek may acknowledge before its offset changes. Wait
                // through the existing motion deadline before consuming an
                // acknowledged stationary recheck and taking a fresh grid read.
                let acknowledged_stationary = deadline_expired
                    && motion == GridMotion::RecheckPosition
                    && !unknown
                    && !changed
                    && stable >= 2
                    && (last.scroll - before.scroll).abs() <= 1.0;
                if stable >= 1
                    && (changed
                        || (motion == GridMotion::Discovery && before.bottom)
                        || acknowledged_stationary)
                {
                    self.remaining_dwell(dwell_end).await?;
                    // Hydration or scroll anchoring can change geometry during
                    // the remaining rhythm dwell. Keep the early movement proof
                    // and original budget, but return a fresh validated snapshot.
                    return self
                        .grid_until(&mut deadline)
                        .await
                        .map_err(preserve_unknown_scroll);
                }
                last = current;
                if deadline_expired {
                    let _ = self.pipe.event(&format!(
                        "Browser failure: profile_scroll; reason=movement_not_confirmed; unknown_acknowledgement={unknown}; offset_required={require_offset_progress}; before_y={}; before_height={}; before_viewport={}; after_y={}; after_height={}; after_viewport={}.",
                        grid_diagnostic_number(before.scroll), grid_diagnostic_number(before.height),
                        grid_diagnostic_number(before.viewport), grid_diagnostic_number(last.scroll),
                        grid_diagnostic_number(last.height), grid_diagnostic_number(last.viewport),
                    ), true).await;
                    return Err(Error::new(if unknown {
                        Kind::PipeTimeout
                    } else {
                        Kind::Grid
                    }));
                }
                self.wait(poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    pub(super) async fn search_status(
        &self,
        stage: &str,
        grid: &Grid,
        mutations: usize,
    ) -> Result<()> {
        self.pipe
            .event(
                &format!(
                    "{stage}: currently loaded {} post links; search scrolls {}; scroll position {}/{}.",
                    grid.observations.len().min(1_000_000), mutations.min(1_000_000),
                    grid.scroll.round() as u64, grid.max_scroll.round() as u64
                ),
                false,
            )
            .await
    }
    pub(super) async fn wait_for_grid_growth(
        &mut self,
        before: &Grid,
        deadline: &mut ReadinessDeadline,
        mutations: usize,
        last_status: &mut Instant,
        mut observe: impl FnMut(&Grid),
    ) -> Result<Option<Grid>> {
        loop {
            let current = self.grid_until(deadline).await?;
            self.cancellation.check()?;
            observe(&current);
            // An admitted read still owns its result when it returns after the
            // deadline. New rows or a changed bottom invalidate exhaustion.
            if grid_grew(before, &current) {
                return Ok(Some(current));
            }
            if deadline.expired(self.budget_pauses()) {
                return Ok(None);
            }
            if last_status.elapsed() >= Duration::from_secs(5) {
                self.search_status("Waiting for profile grid", &current, mutations)
                    .await?;
                *last_status = Instant::now();
            }
            self.wait(self.settings.poll).await?;
        }
    }
}
