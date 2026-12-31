//! Looking for the link of a post in the list: up, then down, and once more in a fresh list.
use super::{super::way_down::WayDown, *};
use muselens_core::collection::pace::LISTS_A_DAY;

const SEARCHING: &str = "Searching profile grid";
const RESTORING: &str = "Restoring profile grid position";
const WAITING: &str = "Waiting for profile grid";

pub(super) enum Step {
    Again,
    Opened,
    Ended,
}

pub(super) struct Search<'a> {
    shortcode: &'a str,
    profile_url: &'a str,
    require_profile_route: bool,
    grid: Grid,
    /// Where the list stood, and how high it was, at the start.
    start: (f64, f64),
    /// Where the link was seen before.
    restore_to: Option<f64>,
    restoration_finished: bool,
    admission: ReadinessDeadline,
    bottom_wait: Option<ReadinessDeadline>,
    direction: &'static str,
    reversed: bool,
    mutations: usize,
    /// The scrolls among them that counted as a list.
    lists: usize,
    last_anchor: &'static str,
    exit_reason: &'static str,
    /// The way down in the list that was opened anew, whose end tells that a link is not there.
    last_way_down: Option<WayDown>,
    profile_reloaded: bool,
    /// What the page said of the link already, for the next step.
    reconciled_anchor: Option<String>,
    /// Where a tile of the post was seen in passing, and in which document.
    sampled_target: Option<(u64, f64)>,
    sampled_seek_used: bool,
    stage: &'static str,
    told: Instant,
}
impl Search<'_> {
    fn first_stage(restore_to: Option<f64>) -> &'static str {
        if restore_to.is_some() {
            RESTORING
        } else {
            SEARCHING
        }
    }
    /// The remembered place is used up. From here on it is an ordinary search.
    fn restored(&mut self) {
        self.restore_to = None;
        self.restoration_finished = true;
        self.direction = "up";
        self.reversed = false;
    }
    /// The next day would begin at the top again and be cut off again, before every other work
    /// that needs a list. The post counts as not found then.
    pub(super) fn took_too_much(&mut self, factor: f64) -> bool {
        let too_much = 2.0 * self.lists as f64 * factor >= LISTS_A_DAY as f64;
        if too_much {
            self.exit_reason = "max_scrolls";
        }
        too_much
    }
    fn ended(&mut self, reason: &'static str) -> Step {
        self.exit_reason = reason;
        Step::Ended
    }
}

impl Browser {
    pub(super) async fn start_search<'a>(
        &mut self,
        shortcode: &'a str,
        profile_url: &'a str,
        require_profile_route: bool,
        grid: Grid,
    ) -> Result<Search<'a>> {
        let restore_to = self.grid_restoration_target(shortcode, &grid);
        let search = Search {
            shortcode,
            profile_url,
            require_profile_route,
            start: (grid.scroll, grid.height),
            grid,
            restore_to,
            restoration_finished: false,
            admission: self.search_admission(),
            bottom_wait: None,
            direction: "up",
            reversed: false,
            mutations: 0,
            lists: 0,
            last_anchor: "unclassified",
            exit_reason: "deadline",
            last_way_down: None,
            profile_reloaded: false,
            reconciled_anchor: None,
            sampled_target: None,
            sampled_seek_used: false,
            stage: Search::first_stage(restore_to),
            told: Instant::now(),
        };
        self.search_status(search.stage, &search.grid, search.mutations)
            .await?;
        Ok(Search {
            told: Instant::now(),
            ..search
        })
    }

    fn search_admission(&self) -> ReadinessDeadline {
        ReadinessDeadline::new(self.settings.navigation, self.budget_pauses())
    }

    async fn tell_stage(&self, search: &mut Search<'_>, stage: &'static str) -> Result<()> {
        self.search_status(stage, &search.grid, search.mutations)
            .await?;
        search.stage = stage;
        search.told = Instant::now();
        Ok(())
    }

    async fn probe_link(&mut self, shortcode: &str) -> Result<String> {
        self.evaluate(&scripts::anchor(&self.settings.profile, shortcode, false)?)
            .await
    }

    /// Reads where the link is, and opens it or moves the list once towards it.
    pub(super) async fn search_step(&mut self, search: &mut Search<'_>) -> Result<Step> {
        let status = self.status().await?;
        if search.require_profile_route
            && status_route(&status).as_deref() != Some(search.profile_url)
        {
            self.trace_publication(search.shortcode, "refuse", "wrong_page", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        let state = match search.reconciled_anchor.take() {
            Some(state) => state,
            None => self.probe_link(search.shortcode).await?,
        };
        search.last_anchor = match state.as_str() {
            "found" => "found",
            "not_found" => "not_found",
            "above" => "above",
            "below" => "below",
            "loading" => "loading",
            _ => "unclassified",
        };
        match state.as_str() {
            "found" => return self.open_found_link(search).await,
            "not_found" | "above" | "below" | "loading" => {}
            "wrong_page" | "ambiguous" | "not_visible" => {
                self.tell_refusal("anchor_probe", anchor_refusal_reason(&state))
                    .await;
                return Err(Error::new(Kind::Validation));
            }
            _ => {
                self.tell_refusal("anchor_probe", "unclassified_reply")
                    .await;
                return Err(Error::new(Kind::Protocol));
            }
        }
        if search.mutations >= self.settings.max_scrolls {
            return Ok(search.ended("max_scrolls"));
        }
        if search.admission.expired(self.budget_pauses()) {
            return Ok(Step::Ended);
        }
        if state == "loading" {
            self.wait(self.settings.poll).await?;
            return Ok(Step::Again);
        }
        self.move_towards(search, &state).await
    }

    async fn open_found_link(&mut self, search: &mut Search<'_>) -> Result<Step> {
        let shortcode = search.shortcode;
        self.action_pause(Action::Navigation).await?;
        let result = self
            .act(
                Action::Navigation,
                &scripts::anchor(&self.settings.profile, shortcode, true)?,
            )
            .await;
        let url = address::post(shortcode);
        let profile_click_acknowledged = match result {
            Ok(value) if value == "clicked" => {
                self.ready(&url).await?;
                true
            }
            Err(error) if error.kind == Kind::PipeTimeout => {
                // A click with an unknown acknowledgement is reconciled only by reads.
                self.reconcile_navigation(&url, error).await?;
                false
            }
            Ok(value) if matches!(value.as_str(), "not_found" | "above" | "below" | "loading") => {
                if search.admission.expired(self.budget_pauses()) {
                    return Ok(Step::Ended);
                }
                self.wait(self.settings.poll).await?;
                return Ok(Step::Again);
            }
            Ok(value) if matches!(value.as_str(), "wrong_page" | "ambiguous" | "not_visible") => {
                self.tell_refusal("anchor_click", anchor_refusal_reason(&value))
                    .await;
                return Err(Error::new(Kind::Validation));
            }
            Ok(_) => {
                self.tell_refusal("anchor_click", "unclassified_reply")
                    .await;
                return Err(Error::new(Kind::Protocol));
            }
            Err(error) => return Err(error),
        };
        self.provenance = Some(PostProvenance {
            shortcode: shortcode.to_owned(),
            profile: self.settings.profile.clone(),
            generation: self.generation,
            entry: PostEntry::ProfileLink,
            profile_click_acknowledged,
            association_capture_pending: true,
            association: None,
        });
        self.remember_post_grid_position(shortcode, search.grid.scroll);
        self.grid_position = Some(GridPositionHint {
            generation: self.generation,
            profile: self.settings.profile.clone(),
            scroll: search.grid.scroll,
        });
        Ok(Step::Opened)
    }

    async fn move_towards(&mut self, search: &mut Search<'_>, state: &str) -> Result<Step> {
        if state != "not_found"
            || search
                .restore_to
                .is_some_and(|target| (search.grid.scroll - target).abs() <= 1.0)
        {
            // Current exact-anchor geometry takes precedence over an old
            // position hint, which never authorizes a click or transfer.
            search.restoration_finished |= search.restore_to.is_some();
            search.restore_to = None;
        }
        // A verified intermediate tile can disappear before the settled
        // read. Its offset is only a one-use hint for a fresh anchor read.
        let sampled_seek =
            if state == "not_found" && search.restore_to.is_none() && !search.sampled_seek_used {
                let grid = &search.grid;
                search
                    .sampled_target
                    .take()
                    .filter(|(generation, offset)| {
                        *generation == self.generation
                            && (0.0..=grid.max_scroll).contains(offset)
                            && (grid.scroll - *offset).abs() > 1.0
                    })
                    .map(|(_, offset)| offset)
            } else {
                None
            };
        search.direction = match state {
            "above" => "up",
            "below" => "down",
            _ => search.direction,
        };
        if let Some(target) = search.restore_to {
            search.direction = if target < search.grid.scroll {
                "up"
            } else {
                "down"
            };
        } else if sampled_seek.is_none() && search.direction == "up" && search.grid.scroll <= 1.0 {
            if search.reversed {
                return Ok(search.ended("top_revisited"));
            }
            search.direction = "down";
            search.reversed = true;
        }
        if sampled_seek.is_none() && search.direction == "down" && search.grid.bottom {
            return self.wait_at_the_bottom(search, state).await;
        }
        // Admission bounds new mutations; this admitted step owns its complete read-only proof.
        if search.admission.expired(self.budget_pauses()) {
            return Ok(Step::Ended);
        }
        self.scroll_once(search, sampled_seek).await?;
        Ok(Step::Again)
    }

    async fn goes_down(&self, search: &mut Search<'_>, current: Grid) -> Result<()> {
        if let Some(way_down) = &mut search.last_way_down {
            way_down.read(self, current.height).await?;
        }
        search.grid = current;
        Ok(())
    }

    async fn wait_at_the_bottom(&mut self, search: &mut Search<'_>, state: &str) -> Result<Step> {
        if search.stage != WAITING {
            self.tell_stage(search, WAITING).await?;
        }
        let deadline = search.bottom_wait.get_or_insert_with(|| {
            ReadinessDeadline::new(self.settings.media, self.budget_pauses())
        });
        let growth = self
            .wait_for_grid_growth(
                &search.grid,
                deadline,
                search.mutations,
                &mut search.told,
                |_| {},
            )
            .await?;
        if let Some(current) = growth {
            self.goes_down(search, current).await?;
            search.admission = self.search_admission();
            return Ok(Step::Again);
        }
        // The last admitted grid read may finish after the hydration
        // deadline while making the target available. Reconcile by
        // a fresh exact-anchor read before any reload or deferral.
        let observed = self.probe_link(search.shortcode).await?;
        if observed != "not_found" {
            if matches!(observed.as_str(), "found" | "above" | "below") {
                let current = self.grid().await?;
                self.goes_down(search, current).await?;
            }
            search.reconciled_anchor = Some(observed);
            return Ok(Step::Again);
        }
        if search.admission.expired(self.budget_pauses()) {
            return Ok(Step::Ended);
        }
        if search.restore_to.is_some() {
            // A stable loaded edge cannot establish the remembered
            // depth. Abandon it once and search the observed grid;
            // a later fresh-profile recovery must not replay it.
            self.forget_post_grid_position(search.shortcode);
            search.restored();
            search.admission = self.search_admission();
            return Ok(Step::Again);
        }
        if state == "not_found"
            && !search.profile_reloaded
            && search.mutations < self.settings.max_scrolls
        {
            self.reload_list_once(search).await?;
            return Ok(Step::Again);
        }
        Ok(search.ended("bottom"))
    }

    async fn reload_list_once(&mut self, search: &mut Search<'_>) -> Result<()> {
        self.cancellation.check()?;
        search.profile_reloaded = true;
        self.pipe
            .news(
                News::ListAgain,
                None,
                "Waiting for profile grid: reloading the exact profile once after its current bottom omitted the target.",
                false,
            )
            .await?;
        // This one guarded fresh document has its own readiness
        // proof. Do not route failures through navigation retry
        // recovery or replay an ambiguous reload acknowledgment.
        search.last_way_down = Some(WayDown::begin(self).await?);
        self.reload(search.profile_url).await?;
        let current = self.grid().await?;
        self.goes_down(search, current).await?;
        search.sampled_target = None;
        search.restore_to = if search.restoration_finished {
            None
        } else {
            self.grid_restoration_target(search.shortcode, &search.grid)
        };
        search.direction = "up";
        search.reversed = false;
        search.bottom_wait = None;
        search.admission = self.search_admission();
        let stage = Search::first_stage(search.restore_to);
        self.tell_stage(search, stage).await
    }

    async fn scroll_once(
        &mut self,
        search: &mut Search<'_>,
        sampled_seek: Option<f64>,
    ) -> Result<()> {
        let seek_target = search
            .restore_to
            .map(|target| target.min(search.grid.max_scroll))
            .filter(|target| (search.grid.scroll - *target).abs() > 1.0);
        let stage = if seek_target.is_some() || sampled_seek.is_some() {
            RESTORING
        } else {
            SEARCHING
        };
        if stage != search.stage || search.told.elapsed() >= Duration::from_secs(5) {
            self.tell_stage(search, stage).await?;
        }
        search.mutations += 1;
        let current = if let Some(target) = sampled_seek {
            search.sampled_seek_used = true;
            self.seek_grid_position(&search.grid, target, GridMotion::RecheckPosition)
                .await?
        } else {
            let (script, motion) = if let Some(target) = seek_target {
                (
                    scripts::seek(&self.settings.profile, target)?,
                    GridMotion::RestorePosition,
                )
            } else {
                (
                    scripts::search(&self.settings.profile, search.direction)?,
                    GridMotion::Search,
                )
            };
            let generation = self.generation;
            let mut sampled_target = None;
            let current = self
                .scroll_script(&search.grid, &script, motion, |sample| {
                    if !search.sampled_seek_used
                        && sample.observations.iter().any(|member| {
                            member.shortcode == search.shortcode
                                && member.membership_state == MembershipState::Verified
                        })
                    {
                        sampled_target = Some((generation, sample.scroll));
                    }
                })
                .await?;
            search.sampled_target = sampled_target;
            if grid_changed(&search.grid, &current) {
                // Verified search progress admits another bounded step. A long
                // profile must not spend one navigation budget across all its
                // successful scrolls; max_scrolls still bounds the whole search.
                // Neither a loading probe nor an unchanged edge renews readiness.
                search.admission = self.search_admission();
            }
            if (current.scroll - search.grid.scroll).abs() > 1.0 {
                search.bottom_wait = None;
            }
            current
        };
        search.lists += usize::from(self.last_scroll_counted());
        if search
            .restore_to
            .is_some_and(|target| (current.scroll - target).abs() <= 1.0)
        {
            // A temporary loaded edge does not consume a deeper hint.
            // Reaching its actual depth admits ordinary bounded search.
            self.forget_post_grid_position(search.shortcode);
            search.restored();
        }
        self.goes_down(search, current).await?;
        if search.told.elapsed() >= Duration::from_secs(5) {
            self.tell_stage(search, stage).await?;
        }
        Ok(())
    }

    pub(super) async fn tell_search_failure(&self, search: &Search<'_>) {
        // Grid validation already requires finite nonnegative geometry <= 1e12.
        let geometry = |value: f64| value.round() as u64;
        let Search {
            last_anchor,
            exit_reason,
            direction,
            reversed,
            ..
        } = search;
        let scrolls = search.mutations.min(1_000_000);
        let (start_y, start_height) = (geometry(search.start.0), geometry(search.start.1));
        let (end_y, end_height) = (geometry(search.grid.scroll), geometry(search.grid.height));
        self.pipe.trace(
            "navigation",
            "fail",
            "warning",
            json!({"shortcode":search.shortcode,"generation":self.generation}),
            json!({
                "phase":"anchor_search", "mode":"profile_link", "outcome":"exhausted",
                "anchor_result":last_anchor, "search_stop":exit_reason,
                "search_scrolls":scrolls, "search_direction":direction,
                "direction_reversed":reversed, "profile_reloaded":search.profile_reloaded,
                "start_scroll_y":start_y, "start_grid_height":start_height,
                "end_scroll_y":end_y, "end_grid_height":end_height
            }),
            None,
        );
        let _ = self.pipe.event(&format!(
            "Browser failure: anchor_search; last={last_anchor}; budget={exit_reason}; scrolls={scrolls}; direction={direction}; reversed={reversed}; start_y={start_y}; start_height={start_height}; end_y={end_y}; end_height={end_height}."
        ), true).await;
    }

    /// The whole list, read twice, does not have the link: the post is gone from it.
    pub(super) async fn skip_a_missing_link(
        &mut self,
        search: &Search<'_>,
        allow_skip: Option<bool>,
    ) -> Result<()> {
        let Some(allow_skip) = allow_skip else {
            return Ok(());
        };
        if search.exit_reason != "bottom"
            || !search.profile_reloaded
            || search.last_anchor != "not_found"
        {
            return Ok(());
        }
        // The list only stopped where a request of the page failed. The post is left for later: once
        // it is skipped as gone from the list, no collection opens it by itself again.
        if let Some(way_down) = &search.last_way_down
            && way_down.failed(self).await?
        {
            return Ok(());
        }
        self.cancellation.check()?;
        // Revalidate the exact healthy profile and absent link on
        // its current document before granting a terminal outcome.
        let deadline = Instant::now() + Duration::from_secs_f64(self.settings.navigation);
        let script = scripts::anchor(&self.settings.profile, search.shortcode, false)?;
        if self
            .short_profile_status(deadline, search.profile_url)
            .await?
            && self
                .short_profile_evaluate(deadline, search.profile_url, &script)
                .await?
                .as_deref()
                == Some("not_found")
        {
            return Err(Error::settled_missing_profile_link(allow_skip));
        }
        Ok(())
    }
}
