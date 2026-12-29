//! The list of posts of a profile: reading it, and where in it a post was.
use super::*;

#[derive(Clone)]
pub struct Grid {
    pub observations: Vec<Observation>,
    pub unresolved_members: Vec<Observation>,
    pub coverage_incomplete: bool,
    pub profile_post_count: Option<u64>,
    pub height: f64,
    pub scroll: f64,
    pub viewport: f64,
    pub max_scroll: f64,
    pub bottom: bool,
    pub(super) membership_candidates: Vec<(String, Value)>,
    pub(super) membership_candidates_capped: bool,
}
pub(super) struct GridPositionHint {
    pub(super) generation: u64,
    pub(super) profile: String,
    pub(super) scroll: f64,
}
pub(super) struct ObservedProfileCount {
    pub(super) profile: String,
    pub(super) total: u64,
}
pub(super) const MAX_POST_GRID_HINTS: usize = 4096;
pub(super) fn codes(g: &Grid) -> BTreeSet<&str> {
    g.observations
        .iter()
        .map(|o| o.shortcode.as_str())
        .collect()
}
/// New rows, or an end of the page that is not the end anymore.
pub(super) fn grid_grew(before: &Grid, current: &Grid) -> bool {
    !current.bottom
        || current.height > before.height + 1.0
        || !codes(current).is_subset(&codes(before))
        || current.unresolved_members.iter().any(|member| {
            !before
                .observations
                .iter()
                .chain(&before.unresolved_members)
                .any(|prior| prior.shortcode == member.shortcode)
        })
}
pub(super) fn grid_changed(before: &Grid, current: &Grid) -> bool {
    (current.scroll - before.scroll).abs() > 1.0
        || current.height != before.height
        || codes(current) != codes(before)
}
pub fn validate_grid(v: &Value, profile: &str) -> Result<Grid> {
    let keys = [
        "kind",
        "links",
        "observations",
        "unresolvedMembers",
        "coverageIncomplete",
        "postObservationCount",
        "profilePostCount",
        "height",
        "scrollY",
        "viewport",
        "maxScroll",
        "bottom",
    ];
    if v["kind"] != "grid"
        || v.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        })
    {
        return Err(Error::new(Kind::Protocol));
    }
    let profile_post_count = if v["profilePostCount"].is_null() {
        None
    } else {
        Some(
            v["profilePostCount"]
                .as_u64()
                .filter(|value| *value <= 1_000_000_000)
                .ok_or_else(|| Error::new(Kind::Protocol))?,
        )
    };
    let raw = v["observations"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let links = v["links"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let unresolved = v["unresolvedMembers"]
        .as_array()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let coverage_incomplete = v["coverageIncomplete"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if raw.len() != links.len()
        || v["postObservationCount"].as_u64() != Some(raw.len() as u64)
        || raw.len().saturating_add(unresolved.len()) > 10000
    {
        return Err(Error::new(Kind::Protocol));
    }
    let mut seen = BTreeSet::new();
    let mut positions = BTreeSet::new();
    let mut observations = Vec::new();
    for (index, o) in raw.iter().enumerate() {
        let keys = ["url", "pin_state", "owner", "ownership", "position"];
        if o.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        }) || o["owner"] != profile
            || o["ownership"] != "exact_profile_grid"
            || !matches!(
                o["pin_state"].as_str(),
                Some("pinned" | "unpinned" | "unknown")
            )
            || o["url"] != links[index]
        {
            return Err(Error::new(Kind::Protocol));
        }
        let raw_url = o["url"]
            .as_str()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let url = canonical_url(raw_url, false)?;
        let shortcode = url
            .strip_prefix(address::ORIGIN)
            .and_then(|path| path.strip_prefix("/p/"))
            .and_then(|path| path.strip_suffix('/'))
            .filter(|code| !code.is_empty())
            .ok_or_else(|| Error::new(Kind::Protocol))?
            .to_owned();
        if url != raw_url {
            return Err(Error::new(Kind::Protocol));
        }
        if !seen.insert(shortcode.clone()) {
            return Err(Error::new(Kind::Protocol));
        }
        let position = o["position"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        if !positions.insert(position) {
            return Err(Error::new(Kind::Protocol));
        }
        observations.push(Observation {
            shortcode,
            pin_state: o["pin_state"].as_str().unwrap_or("unknown").to_owned(),
            position,
            membership_state: MembershipState::Verified,
        });
    }
    let mut unresolved_members = Vec::new();
    for member in unresolved {
        let keys = ["shortcode", "position", "pin_state", "reason"];
        let shortcode = member["shortcode"]
            .as_str()
            .filter(|code| {
                !code.is_empty()
                    && code.len() <= 64
                    && code
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let position = member["position"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        if member.as_object().is_none_or(|object| {
            object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
        }) || member["reason"] != "grid_membership_unresolved"
            || !matches!(
                member["pin_state"].as_str(),
                Some("pinned" | "unpinned" | "unknown")
            )
            || !seen.insert(shortcode.to_owned())
            || !positions.insert(position)
        {
            return Err(Error::new(Kind::Protocol));
        }
        unresolved_members.push(Observation {
            shortcode: shortcode.to_owned(),
            pin_state: member["pin_state"].as_str().unwrap_or("unknown").to_owned(),
            position,
            membership_state: MembershipState::Unresolved,
        });
    }
    if positions.iter().copied().ne(1..=positions.len() as i64) {
        return Err(Error::new(Kind::Protocol));
    }
    let height = number(v, "height")?;
    let scroll = number(v, "scrollY")?;
    let viewport = number(v, "viewport")?;
    let max_scroll = number(v, "maxScroll")?;
    let bottom = v["bottom"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if viewport <= 0.0
        || height <= 0.0
        || scroll > max_scroll + 1.0
        || (max_scroll - (height - viewport).max(0.0)).abs() > 1.0
        || bottom != (scroll >= max_scroll - 10.0)
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(Grid {
        observations,
        unresolved_members,
        coverage_incomplete,
        profile_post_count,
        height,
        scroll,
        viewport,
        max_scroll,
        bottom,
        membership_candidates: Vec::new(),
        membership_candidates_capped: false,
    })
}
pub(super) fn owners(v: &Value, profile: &str) -> Result<()> {
    if v["owners"] != json!([profile]) {
        return Err(Error::new(Kind::Validation));
    }
    Ok(())
}
pub(super) fn stable_empty(v: &Value) -> bool {
    v["ready"] == "complete"
        && v["bodyPresent"] == true
        && v["hasMain"] == false
        && v["hasArticle"] == false
        && [
            "bodyChildCount",
            "bodyNodeCount",
            "scriptCount",
            "styleSheetCount",
            "resourceCount",
        ]
        .iter()
        .all(|k| v[k].as_u64() == Some(0))
        && v["htmlLength"].as_u64().is_some_and(|n| n <= 512)
}

impl Browser {
    /// A count is a campaign/profile completeness fact, never navigation or
    /// click authority. Unknown transient reads and same-profile document
    /// replacement do not erase an independently observed count.
    pub(super) fn known_profile_post_count(&self) -> Option<u64> {
        self.observed_profile_count
            .as_ref()
            .filter(|count| !self.closed && count.profile == self.settings.profile)
            .map(|count| count.total)
    }
    /// A first-seen grid position is only a lookup hint, never post ownership.
    pub(super) fn remember_grid_positions(&mut self, grid: &Grid) {
        if !grid.scroll.is_finite()
            || !(0.0..=1e12).contains(&grid.scroll)
            || !grid.max_scroll.is_finite()
            || grid.scroll > grid.max_scroll + 1.0
        {
            return;
        }
        for observation in &grid.observations {
            if !self
                .post_grid_positions
                .contains_key(&observation.shortcode)
            {
                self.remember_post_grid_position(&observation.shortcode, grid.scroll);
            }
        }
    }
    pub(super) fn remember_post_grid_position(&mut self, shortcode: &str, scroll: f64) {
        if self.closed
            || !scroll.is_finite()
            || !(0.0..=1e12).contains(&scroll)
            || shortcode.is_empty()
            || shortcode.len() > 64
            || !shortcode
                .bytes()
                .all(|value| value.is_ascii_alphanumeric() || b"_-".contains(&value))
        {
            return;
        }
        if !self.post_grid_positions.contains_key(shortcode) {
            if self.post_grid_positions.len() == MAX_POST_GRID_HINTS
                && let Some(oldest) = self.post_grid_position_order.pop_front()
            {
                self.post_grid_positions.remove(&oldest);
            }
            self.post_grid_position_order
                .push_back(shortcode.to_owned());
        }
        self.post_grid_positions.insert(
            shortcode.to_owned(),
            GridPositionHint {
                generation: self.generation,
                profile: self.settings.profile.clone(),
                scroll,
            },
        );
    }
    pub(super) fn forget_post_grid_position(&mut self, shortcode: &str) {
        self.post_grid_positions.remove(shortcode);
        self.post_grid_position_order
            .retain(|value| value != shortcode);
    }
    pub(super) fn grid_restoration_target(&mut self, shortcode: &str, grid: &Grid) -> Option<f64> {
        if self.grid_position.as_ref().is_some_and(|hint| {
            hint.generation != self.generation
                || hint.profile != self.settings.profile
                || !hint.scroll.is_finite()
                || !(0.0..=1e12).contains(&hint.scroll)
        }) {
            self.grid_position = None;
        }
        if self.post_grid_positions.get(shortcode).is_some_and(|hint| {
            hint.generation != self.generation
                || hint.profile != self.settings.profile
                || !hint.scroll.is_finite()
                || !(0.0..=1e12).contains(&hint.scroll)
        }) {
            self.forget_post_grid_position(shortcode);
        }
        if !grid
            .observations
            .iter()
            .any(|value| value.shortcode == shortcode)
            && let Some(hint) = self.post_grid_positions.get(shortcode)
        {
            // A restored profile may have rehydrated only its first rows. Keep
            // the desired depth; each admitted seek clamps to loaded geometry.
            let target = hint.scroll;
            if (target - grid.scroll).abs() > grid.viewport {
                return Some(target);
            }
        }
        self.grid_position
            .as_ref()
            .map(|hint| hint.scroll)
            .filter(|target| *target > grid.scroll + grid.viewport)
    }
    pub async fn grid(&mut self) -> Result<Grid> {
        let mut deadline = ReadinessDeadline::new(self.settings.navigation, self.budget_pauses());
        self.grid_until(&mut deadline).await
    }
    /// A restored SPA route can retain the preceding modal instead of its grid.
    /// A completed read-only readiness attempt may admit a fresh profile load;
    /// it never authorizes another history mutation or a direct post navigation.
    pub(super) async fn reacquire_profile_grid(
        &mut self,
        mut return_failure: Option<Error>,
    ) -> Result<Grid> {
        let profile_url = address::profile(&self.settings.profile);
        for attempt in 0..=self.settings.navigation_retries {
            if attempt > 0 {
                self.pipe
                    .news(
                        News::ListAgain,
                        None,
                        &format!(
                            "Profile grid recovery {attempt}: loading the exact profile again."
                        ),
                        true,
                    )
                    .await?;
                self.recovery_backoff(attempt).await?;
                self.navigate(&profile_url).await?;
            }
            let observation = match return_failure.take() {
                Some(error) => Err(error),
                None => self.grid().await,
            };
            match observation {
                Ok(grid) => return Ok(grid),
                Err(error)
                    if matches!(
                        error.kind,
                        Kind::Grid | Kind::Navigation | Kind::EmptyDocument
                    ) && attempt < self.settings.navigation_retries => {}
                Err(error) => return Err(error),
            }
        }
        Err(Error::new(Kind::Grid))
    }
    pub(super) async fn grid_until(&mut self, deadline: &mut ReadinessDeadline) -> Result<Grid> {
        let result = async {
            let mut last_reason = None;
            loop {
                let status = self.status().await;
                if let Err(error) = status {
                    if error.kind != Kind::PipeTimeout || deadline.expired(self.budget_pauses()) {
                        return Err(error);
                    }
                    self.wait(self.settings.poll).await?;
                    continue;
                }
                let observed = self.json(&scripts::grid(&self.settings.profile)?).await;
                let mut v = match observed {
                    Ok(value) => value,
                    Err(error)
                        if error.kind == Kind::PipeTimeout
                            && !deadline.expired(self.budget_pauses()) =>
                    {
                        self.wait(self.settings.poll).await?;
                        continue;
                    }
                    Err(error) => {
                        if error.kind == Kind::Protocol {
                            let _ = self
                                .pipe
                                .event("Browser refusal: profile_grid; reason=invalid_json.", true)
                                .await;
                        }
                        return Err(error);
                    }
                };
                match v["kind"].as_str() {
                    Some("grid") => {
                        // Optional closed diagnostics are presentation only. The original
                        // observation still passes its exact field and ownership validator.
                        let diagnostics = v
                            .as_object_mut()
                            .and_then(|object| object.remove("membershipDiagnostics"))
                            .map(|value| membership_diagnostics(&value))
                            .unwrap_or_default();
                        let candidates = v
                            .as_object_mut()
                            .and_then(|object| object.remove("membershipCandidates"));
                        let mut result = validate_grid(&v, &self.settings.profile);
                        if let Ok(grid) = &mut result {
                            if let Some(rows) = candidates.as_ref().and_then(Value::as_array) {
                                grid.membership_candidates_capped =
                                    rows.len() >= MAX_GRID_MEMBERSHIP_CANDIDATES;
                                grid.membership_candidates = rows
                                    .iter()
                                    .take(MAX_GRID_MEMBERSHIP_CANDIDATES)
                                    .filter_map(membership_candidate)
                                    .collect();
                            }
                            if !diagnostics.is_empty() {
                                self.grid_membership_diagnostics = diagnostics;
                            }
                            if let Some(total) = grid.profile_post_count {
                                self.observed_profile_count = Some(ObservedProfileCount {
                                    profile: self.settings.profile.clone(),
                                    total,
                                });
                            }
                            self.remember_grid_positions(grid);
                        } else {
                            let _ = self
                                .pipe
                                .event(
                                    "Browser refusal: profile_grid; reason=invalid_observation.",
                                    true,
                                )
                                .await;
                        }
                        return result;
                    }
                    Some("wrong_page") => {
                        let _ = self
                            .pipe
                            .event("Browser refusal: profile_grid; reason=wrong_page.", true)
                            .await;
                        return Err(self.list_gone(GridRouteRefusal::Observation).await);
                    }
                    Some("loading") => {
                        let reason = grid_loading_reason(&v);
                        if last_reason != Some(reason) {
                            self.pipe
                                .event(&format!("Waiting for profile grid: {reason}."), false)
                                .await?;
                            last_reason = Some(reason);
                        }
                    }
                    _ => {
                        let _ = self
                            .pipe
                            .event(
                                "Browser refusal: profile_grid; reason=unclassified_reply.",
                                true,
                            )
                            .await;
                        return Err(Error::new(Kind::Protocol));
                    }
                }
                if deadline.expired(self.budget_pauses()) {
                    self.pipe
                        .event(
                            "Profile grid readiness timed out; no post link was clicked.",
                            true,
                        )
                        .await?;
                    let mut error = Error::new(Kind::Grid);
                    error.code = last_reason.map(str::to_owned);
                    return Err(error);
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::ProfileGrid))
    }
    /// Whether the page says that this login cannot see the posts of the profile.
    pub(super) async fn why_no_list(&self) -> Option<Error> {
        let script = scripts::standing(&self.settings.profile).ok()?;
        let kind = match self.evaluate(&script).await.ok()?.as_str() {
            "private" => Kind::ProfilePrivate,
            "gone" => Kind::ProfileGone,
            _ => return None,
        };
        Some(Error::new(kind).at_local_operation(LocalOperation::ProfileGrid))
    }
    pub async fn report_grid_membership(&self) {
        let counts = self
            .grid_membership_diagnostics
            .iter()
            .map(|(reason, count)| format!("{reason}={count}"))
            .collect::<Vec<_>>();
        for part in counts.chunks(8) {
            let _ = self.pipe.event(&format!(
                "Profile grid membership diagnostic: last foreign-candidate observation; {}.", part.join("; ")
            ), true).await;
        }
    }
}
