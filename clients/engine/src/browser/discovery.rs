//! Durable discovery and complete scoped worklists before post traversal.
use super::{Browser, Grid, GridMotion, Observation, ReadinessDeadline, settings::Settings};
use crate::wake::Instant;
use crate::{
    api::{ApiClient, Mutation},
    error::{Error, Kind, Result},
    journal::{Journal, envelope},
    lease::{Lease, lease_body},
    pipe::NativePipe,
    progress::{AcquisitionSkip, Phase, Update},
};
use muselens_core::situations::News;
use muselens_core::{
    contracts::{
        discovery::{DiscoveryResponse, MembershipState},
        jobs::{ClaimResponse, EventBatchResponse, JobWorklistResponse, ResumeDiscoveryMode},
    },
    coverage::{LoadedPost, NextStep, Pin, ScanMode, next_step},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;
pub struct Discovery {
    pub shortcodes: Vec<String>,
    pub ownership_skip_candidates: Vec<String>,
    pub membership_skip_candidates: Vec<String>,
    pub ownership_skipped: Vec<String>,
    pub acquisition_skipped: Vec<AcquisitionSkip>,
    pub scope_total: i64,
    pub history_terminal: i64,
    pub coverage_closed: bool,
    pub unresolved_count: i64,
    pub(crate) reached_end: bool,
    pub(crate) passes: Vec<PassClosure>,
}
pub(crate) struct PassClosure {
    pub(crate) mode: String,
    pub(crate) pass: i64,
    pub(crate) reload: Option<Uuid>,
    pub(crate) sequence: i64,
    pub(crate) coverage_incomplete: bool,
}

const MAX_PASS_REJECTIONS: usize = 256;
const MAX_TRACE_SAMPLES: usize = 16;
/// How often one pass may read a page again that changed while a stop was confirmed.
const MAX_UNSETTLED_READS: usize = 3;
/// The number of posts that a profile names is often off by this many.
const COUNT_TOLERANCE: u64 = 3;
/// The posts that the page loads at once.
const PAGE_LOAD: u64 = 12;

/// How often one pass goes down the profile to confirm a doubtful end.
const MAX_WALKS: usize = 4;
/// The event of a full pass that ended below the number of posts the profile shows.
const SHORT_PASS_EVENT: &str = "full_pass_below_shown_count";

/// How often the end of the page is brought into view again before it is believed.
const MAX_NUDGES: usize = 3;

/// How many seconds the end of a profile is watched when every post that it names was seen.
const ALL_SEEN_WAIT: f64 = 4.0;

/// How far the page stayed below the number of posts that the profile shows.
#[derive(Clone, Copy, PartialEq)]
enum Shortfall {
    Unknown,
    Usual,
    /// The last load may have failed, or the number is wrong.
    Doubtful,
    /// So many are missing that the owner is told.
    Far,
}
impl Shortfall {
    fn of(shown: Option<u64>, seen: usize) -> Self {
        let Some(shown) = shown else {
            return Self::Unknown;
        };
        let missing = shown.saturating_sub(seen as u64);
        if missing <= COUNT_TOLERANCE {
            Self::Usual
        } else if missing >= PAGE_LOAD && missing.saturating_mul(50) >= shown {
            Self::Far
        } else {
            Self::Doubtful
        }
    }
}

/// What the server was told about each post.
type Reported = BTreeMap<String, (MembershipState, String)>;
fn standing(post: &Observation) -> (MembershipState, String) {
    (post.membership_state, post.pin_state.clone())
}
fn members(grid: &Grid) -> impl Iterator<Item = &Observation> {
    grid.observations.iter().chain(&grid.unresolved_members)
}

/// The post at the end of the page.
fn last_post(grid: &Grid) -> Option<&str> {
    members(grid)
        .max_by_key(|post| post.position)
        .map(|post| post.shortcode.as_str())
}

/// The app that counts, and how many requests of its pages failed.
type FailedRequests = Option<(Uuid, u64)>;
async fn failed_requests(browser: &Browser) -> Result<FailedRequests> {
    match browser.settings.action_pacing.pace() {
        Some(pace) => pace.failed_requests().await,
        None => Ok(None),
    }
}

/// Failed requests on one way down since the page last grew. The growth proves that an
/// earlier failure did not stop the page. A deeper last post does not: the page may have
/// loaded it long before it drew it.
struct WayDown {
    since: FailedRequests,
    /// The counts at the last two reads. The last one may already include the next load.
    recent: [FailedRequests; 2],
    height: f64,
}
impl WayDown {
    /// Before the page is opened.
    async fn begin(browser: &Browser) -> Result<Self> {
        let now = failed_requests(browser).await?;
        Ok(Self {
            since: now,
            recent: [now; 2],
            height: 0.0,
        })
    }
    async fn read(&mut self, browser: &Browser, height: f64) -> Result<()> {
        if height > self.height {
            self.height = height;
            self.since = self.recent[0];
        }
        self.recent = [self.recent[1], failed_requests(browser).await?];
        Ok(())
    }
    /// False when the app does not count or was opened again in between.
    async fn failed(&self, browser: &Browser) -> Result<bool> {
        let now = failed_requests(browser).await?;
        Ok(self
            .since
            .zip(now)
            .is_some_and(|((app, before), (same, now))| app == same && now > before))
    }
}

/// The deepest end of the page so far, as an index of the observed posts.
#[derive(Clone, Copy)]
struct DoubtfulEnd {
    post: usize,
    /// A way down without a failed request ended here.
    clean: bool,
}

#[derive(Default)]
struct PassObservations {
    posts: Vec<Observation>,
    by_code: BTreeMap<String, usize>,
    /// Where the last read showed each post that is not pinned.
    last_order: BTreeMap<String, i64>,
    order_ambiguous: bool,
    intermediate_only: BTreeSet<usize>,
    rejected: BTreeMap<String, Value>,
    rejection_sample_capped: bool,
    coverage_incomplete: bool,
}
impl PassObservations {
    fn observe(&mut self, grid: &Grid, scan_limit: usize, intermediate: bool) {
        self.coverage_incomplete |= grid.coverage_incomplete;
        let mut members = members(grid).collect::<Vec<_>>();
        members.sort_by_key(|post| post.position);
        // Two posts that changed places mean that the page was sorted again. A post that
        // appears late between two others does not.
        let order = members
            .iter()
            .filter(|post| post.pin_state == "unpinned")
            .map(|post| (post.shortcode.clone(), post.position))
            .collect::<BTreeMap<_, _>>();
        let mut previous = 0;
        for post in &members {
            if order.contains_key(&post.shortcode)
                && let Some(position) = self.last_order.get(&post.shortcode).copied()
            {
                self.order_ambiguous |= position < previous;
                previous = position;
            }
        }
        self.last_order = order;
        for post in members {
            if let Some(index) = self.by_code.get(&post.shortcode).copied() {
                let prior = &mut self.posts[index];
                if prior.membership_state == MembershipState::Unresolved
                    && post.membership_state == MembershipState::Verified
                {
                    prior.membership_state = MembershipState::Verified;
                    prior.pin_state.clone_from(&post.pin_state);
                    self.rejected.remove(&post.shortcode);
                } else if prior.membership_state == post.membership_state {
                    // The mark of a pinned post can load after the post itself. A read
                    // that cannot tell does not replace one that could.
                    if post.pin_state != "unknown" {
                        prior.pin_state.clone_from(&post.pin_state);
                    }
                }
                if !intermediate {
                    self.intermediate_only.remove(&index);
                }
            } else if scan_limit == 0 || self.posts.len() < scan_limit {
                let index = self.posts.len();
                let mut post = post.clone();
                post.position = index as i64 + 1;
                if post.membership_state == MembershipState::Verified {
                    self.rejected.remove(&post.shortcode);
                }
                self.by_code.insert(post.shortcode.clone(), index);
                self.posts.push(post);
                if intermediate {
                    self.intermediate_only.insert(index);
                }
            }
        }
    }

    /// The page moved further than one load since the last read, so posts between the known
    /// ones and these were never seen.
    fn left_a_gap(&self, grid: &Grid) -> bool {
        !self.posts.is_empty()
            && members(grid).next().is_some()
            && !members(grid).any(|post| self.by_code.contains_key(&post.shortcode))
    }

    /// Nothing keeps the server from closing this pass. A covered post whose membership
    /// cannot be read again was skipped by an earlier job.
    fn may_close(&self, covered: &HashSet<&str>) -> bool {
        !self.coverage_incomplete
            && self.posts.iter().all(|post| {
                post.membership_state == MembershipState::Verified
                    || covered.contains(post.shortcode.as_str())
            })
    }

    fn may_stop(&self, scan: ScanMode, covered: &HashSet<&str>) -> bool {
        self.may_close(covered) && self.at_known_posts(scan, covered)
    }

    /// The stop rule of `core`, for a pass that may or may not close.
    fn at_known_posts(&self, scan: ScanMode, covered: &HashSet<&str>) -> bool {
        let posts = self
            .posts
            .iter()
            .map(|post| LoadedPost {
                post_code: &post.shortcode,
                pin: match post.pin_state.as_str() {
                    "pinned" => Pin::Pinned,
                    "unpinned" => Pin::Unpinned,
                    _ => Pin::Unknown,
                },
                covered: covered.contains(post.shortcode.as_str()),
            })
            .collect::<Vec<_>>();
        !self.order_ambiguous && next_step(scan, &posts, false) == NextStep::StopAtKnownPosts
    }

    /// Whether a page that loads nothing more ended there. Known posts lie below the new
    /// ones, so when the last post is a new one the page may only have stopped loading.
    /// `shown` is the number of posts that the profile names.
    fn is_the_end(&self, grid: &Grid, covered: &HashSet<&str>, shown: Option<u64>) -> bool {
        shown.is_some_and(|shown| shown <= self.posts.len() as u64 + COUNT_TOLERANCE)
            || last_post(grid).is_some_and(|code| covered.contains(code))
    }

    /// The post at the end of the page, as an index of the observed ones.
    fn end_of(&self, grid: &Grid) -> Option<usize> {
        last_post(grid).and_then(|code| self.by_code.get(code).copied())
    }

    /// Posts the server does not know yet, or knows with another pin or membership.
    fn unreported(&self, reported: &Reported) -> Vec<Observation> {
        self.posts
            .iter()
            .filter(|post| reported.get(&post.shortcode) != Some(&standing(post)))
            .cloned()
            .collect()
    }

    fn observe_candidates(&mut self, grid: &Grid) {
        self.rejection_sample_capped |= grid.membership_candidates_capped;
        for (shortcode, facts) in &grid.membership_candidates {
            if self.by_code.get(shortcode).is_some_and(|index| {
                self.posts[*index].membership_state == MembershipState::Verified
            }) {
                continue;
            }
            if self.rejected.len() < MAX_PASS_REJECTIONS || self.rejected.contains_key(shortcode) {
                self.rejected.insert(shortcode.clone(), facts.clone());
            } else {
                self.rejection_sample_capped = true;
            }
        }
    }

    fn trace_membership(&self, pipe: &NativePipe, pass: i64) {
        if !self.intermediate_only.is_empty() {
            pipe.trace(
                "discovery", "observe", "info", json!({}),
                json!({"phase":"grid_membership","reason":"intermediate_observation","pass":pass,"observed_count":self.intermediate_only.len()}),
                None,
            );
            for &index in self.intermediate_only.iter().take(MAX_TRACE_SAMPLES) {
                pipe.trace(
                    "discovery", "observe", "info", json!({"shortcode":self.posts[index].shortcode}),
                    json!({"phase":"grid_membership","reason":"intermediate_observation","pass":pass}),
                    None,
                );
            }
        }
        if !self.rejected.is_empty() || self.rejection_sample_capped {
            let mut facts =
                json!({"phase":"grid_membership","pass":pass,"rejected_count":self.rejected.len()});
            if self.rejection_sample_capped || self.rejected.len() > MAX_TRACE_SAMPLES {
                facts["outcome"] = json!("incomplete");
            }
            pipe.trace("discovery", "observe", "info", json!({}), facts, None);
            for (shortcode, details) in self.rejected.iter().take(MAX_TRACE_SAMPLES) {
                let mut facts = details.clone();
                facts["phase"] = json!("grid_membership");
                facts["pass"] = json!(pass);
                pipe.trace(
                    "discovery",
                    "observe",
                    "info",
                    json!({"shortcode":shortcode}),
                    facts,
                    None,
                );
            }
        }
    }
}

pub fn mutation<'a>(
    journal: &'a Journal,
    job: &ClaimResponse,
    s: &Settings,
    operation: &'a str,
    receipt: &'a Value,
) -> Mutation<'a> {
    Mutation {
        journal,
        run: job.run_id,
        operation,
        receipt,
        attempts: s.download_retries + 1,
        backoff: s.backoff,
        max_backoff: s.max_backoff,
        guard: None,
        response_binding: None,
    }
}
pub async fn discover(
    browser: &mut Browser,
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    lease: &Lease,
) -> Result<Discovery> {
    browser
        .pipe
        .progress(Update::Phase(Phase::Discovery))
        .await?;
    let s = browser.settings.clone();
    let restart_checkpoint = job
        .resume_discovery
        .as_ref()
        .is_some_and(|checkpoint| checkpoint.state == ResumeDiscoveryMode::Refresh);
    let full = s.rescan || job.job_type.as_str() == "scan";
    let mode = if full {
        "full_rescan"
    } else if job.head_sync.bootstrap_status.as_str() == "ready" {
        "head"
    } else {
        "bootstrap"
    };
    browser.pipe.trace(
        "discovery",
        "begin",
        "info",
        json!({}),
        json!({"operation":"discover","mode":if mode=="head"{"head_sync"}else{mode}}),
        None,
    );
    // A server that does not send the covered posts gets a scan to the end of the profile.
    let covered = job
        .covered_posts
        .iter()
        .flatten()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let scan = if mode == "head" {
        ScanMode::NewPosts
    } else {
        ScanMode::Everything
    };
    let mut reached_end = false;
    let mut passes = Vec::new();
    for pass in 1..=if full { 2 } else { 1 } {
        lease.check().await?;
        let url = format!("https://www.instagram.com/{}/", s.profile);
        let mut way_down = WayDown::begin(browser).await?;
        if pass == 1 {
            browser.navigate(&url).await?;
        } else {
            browser.reload(&url).await?;
            browser.reset().await?;
        }
        let reload = if full { Some(Uuid::new_v4()) } else { None };
        let mut sequence = 0;
        let mut reported = Reported::new();
        let mut observed = PassObservations::default();
        let mut idle = 0;
        let mut grid = browser.grid().await?;
        if grid.scroll > 1.0 {
            // Posts above the first read would never be seen.
            browser.reset().await?;
            grid = browser.grid().await?;
        }
        let mut connected_at = grid.scroll;
        let mut returned_with = None;
        let mut moved_up_with = 0;
        let mut nudges = 0;
        let mut walks = 1;
        let mut walk_began = 0;
        let mut doubtful_end: Option<DoubtfulEnd> = None;
        let mut unsettled = 0;
        let mut stop_refused = false;
        let mut closed = false;
        let mut complete = false;
        for step in 0..s.max_scrolls.saturating_mul(MAX_WALKS) {
            if step - walk_began >= s.max_scrolls {
                return Err(Error::new(Kind::Grid));
            }
            let mut facts = json!({"mode":if mode=="head"{"head_sync"}else{mode},"pass":pass,"attempt":step,"loaded_links":grid.observations.len(),"observed_count":observed.posts.len(),"bottom":grid.bottom,"scroll_y":grid.scroll.round() as i64,"max_scroll":grid.max_scroll.round() as u64,"viewport_height":grid.viewport.round() as u64});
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
            lease
                .progress(json!({"phase":"discovery","pass":pass,"observed":observed.posts.len()}))
                .await?;
            if observed.left_a_gap(&grid) {
                if returned_with != Some(observed.posts.len()) {
                    returned_with = Some(observed.posts.len());
                    grid = return_to(browser, &grid, connected_at).await?;
                    continue;
                }
                // Going back did not show the posts between. Save what there is, and leave
                // the coverage open so that another scan follows.
                observed.coverage_incomplete = true;
            }
            connected_at = grid.scroll;
            // Intermediate reads may already have added posts after the last
            // successful scroll. Publish them together with this final grid.
            let before = reported.len();
            observed.observe(&grid, s.scan_limit, false);
            way_down.read(browser, grid.height).await?;
            if mode != "head" {
                observed.observe_candidates(&grid);
            }
            let observations = &observed.posts;
            let newly_observed = observations[before..]
                .iter()
                .map(|o| o.shortcode.clone())
                .collect::<Vec<_>>();
            browser
                .pipe
                .progress(Update::Discovered(&newly_observed))
                .await?;
            let unseen = observed.unreported(&reported);
            // What the server refused may be right with a corrected pin or membership.
            stop_refused &= !unseen
                .iter()
                .any(|post| reported.contains_key(&post.shortcode));
            for batch in unseen.chunks(500) {
                sequence += 1;
                let ack = send(
                    api,
                    job,
                    journal,
                    &s,
                    lease,
                    Batch {
                        mode,
                        pass,
                        reload,
                        sequence,
                        observations: batch,
                        final_batch: false,
                        reached_end: false,
                        coverage_incomplete: observed.coverage_incomplete,
                        restart_checkpoint: restart_checkpoint && pass == 1 && sequence == 1,
                    },
                )
                .await?;
                if ack.accepted.len() != batch.len() {
                    return Err(Error::new(Kind::Protocol));
                }
                let expected = batch
                    .iter()
                    .map(|o| o.shortcode.as_str())
                    .collect::<BTreeSet<_>>();
                for item in ack.accepted {
                    if !expected.contains(item.shortcode.as_str()) {
                        return Err(Error::new(Kind::Protocol));
                    }
                    let known = standing(&observations[observed.by_code[&item.shortcode]]);
                    if reported.insert(item.shortcode, known.clone()) == Some(known) {
                        return Err(Error::new(Kind::Protocol));
                    }
                }
            }
            idle = if observations.len() == before && grid.bottom {
                idle + 1
            } else {
                0
            };
            // Every post that the profile names was seen, so nothing is left to load. One more
            // look at the end is enough, and a longer wait would only look like a standstill.
            let all_seen = browser
                .known_profile_post_count()
                .is_some_and(|shown| shown > 0 && shown == observed.posts.len() as u64);
            if idle
                >= if all_seen {
                    s.idle_checks.min(1)
                } else {
                    s.idle_checks
                }
            {
                if grid.observations.is_empty() && grid.unresolved_members.is_empty() {
                    let reason = "empty_bottom";
                    let _ = browser
                        .pipe
                        .event(
                            &format!(
                                "Browser refusal: discovery; reason={reason}; loaded={}; observed={}; scroll_y={:.0}; height={:.0}; viewport={:.0}; max_scroll={:.0}.",
                                grid.observations.len(), observations.len(), grid.scroll,
                                grid.height, grid.viewport, grid.max_scroll
                            ),
                            true,
                        )
                        .await;
                    return Err(Error::new(Kind::Grid));
                }
                let mut deadline = ReadinessDeadline::new(
                    if all_seen {
                        s.media.min(ALL_SEEN_WAIT)
                    } else {
                        s.media
                    },
                    browser.budget_pauses(),
                );
                let mut last_status = Instant::now();
                browser
                    .search_status("Waiting for discovery grid", &grid, step)
                    .await?;
                if let Some(current) = browser
                    .wait_for_grid_growth(&grid, &mut deadline, step, &mut last_status, |sample| {
                        observed.coverage_incomplete |= sample.coverage_incomplete;
                        if mode != "head" {
                            observed.observe_candidates(sample);
                        }
                    })
                    .await?
                {
                    browser.pipe.trace("discovery","end","info",json!({}),json!({"phase":"growth","loaded_links":current.observations.len(),"bottom":current.bottom,"outcome":"accepted"}),None);
                    grid = current;
                    idle = 0;
                    continue;
                }
                lease.check().await?;
                let shown = browser.known_profile_post_count();
                let seen = observed.posts.len();
                if moved_up_with != seen {
                    moved_up_with = seen;
                    nudges = 0;
                }
                // The profile names more posts. After a failed request the page only tries
                // again when its end comes into view again. The number itself proves
                // nothing, so this happens a few times at most.
                let allowed = match shown {
                    _ if scan == ScanMode::NewPosts
                        && observed.is_the_end(&grid, &covered, None) =>
                    {
                        0
                    }
                    Some(shown) if shown > seen as u64 + COUNT_TOLERANCE => MAX_NUDGES,
                    Some(shown) if shown > seen as u64 => 1,
                    _ => 0,
                };
                if nudges < allowed {
                    nudges += 1;
                    grid = browser.scroll(&grid, Some("up")).await?;
                    idle = 0;
                    continue;
                }
                // Later scans never look below the end of a first pass again, so a page that
                // only stopped loading would hide its older posts for good. A scan for new
                // posts that shows no known one at its end has the same doubt. The number
                // may also be wrong. The same end on a page loaded anew settles it.
                // After a failed request, or above an earlier end, the page may go on.
                let shortfall = Shortfall::of(shown, seen);
                let missing = shown.is_none_or(|shown| shown > seen as u64);
                let failed = missing && way_down.failed(browser).await?;
                let end = observed.end_of(&grid);
                let above = missing && doubtful_end.is_some_and(|last| end < Some(last.post));
                let doubtful = match scan {
                    ScanMode::NewPosts if failed || above => {
                        !observed.is_the_end(&grid, &covered, None)
                    }
                    ScanMode::NewPosts => !observed.is_the_end(&grid, &covered, shown),
                    ScanMode::Everything if failed || above => true,
                    ScanMode::Everything if mode != "bootstrap" => false,
                    ScanMode::Everything => match shortfall {
                        Shortfall::Usual => false,
                        // A page whose first load was not even full has ended.
                        Shortfall::Unknown => seen as u64 >= PAGE_LOAD,
                        Shortfall::Doubtful | Shortfall::Far => true,
                    },
                };
                // Without a number to compare with, or far below it, a scan for new posts
                // stays open instead: another one follows, and nothing is lost. Without a
                // list of known posts every scan ends like this, so it settles.
                let can_settle = scan == ScanMode::Everything
                    || job.covered_posts.is_none()
                    || (covered.is_empty() && shortfall == Shortfall::Unknown)
                    || !matches!(shortfall, Shortfall::Unknown | Shortfall::Far);
                if doubtful && !observed.coverage_incomplete {
                    // Only the deepest end so far can be confirmed. A walk that stopped
                    // above a post of an earlier one did not see the end.
                    // A failure counts less when few posts can be missing: another request of
                    // the page may fail every time.
                    let few = shortfall == Shortfall::Usual
                        || (shortfall == Shortfall::Unknown && (seen as u64) < PAGE_LOAD);
                    let same_end = doubtful_end.is_some_and(|last| {
                        Some(last.post) == end && (few || (last.clean && !failed))
                    });
                    if can_settle && !same_end && walks < MAX_WALKS {
                        walks += 1;
                        walk_began = step + 1;
                        if let Some(post) = end
                            && doubtful_end.is_none_or(|last| {
                                post > last.post || (post == last.post && !last.clean)
                            })
                        {
                            doubtful_end = Some(DoubtfulEnd {
                                post,
                                clean: !failed,
                            });
                        }
                        browser.pipe.trace(
                            "discovery",
                            "end",
                            "warning",
                            json!({}),
                            json!({"phase":"growth","outcome":"incomplete","observed_count":seen}),
                            None,
                        );
                        way_down = WayDown::begin(browser).await?;
                        browser.reload(&url).await?;
                        browser.reset().await?;
                        grid = browser.grid().await?;
                        nudges = 0;
                        returned_with = None;
                        idle = 0;
                        continue;
                    }
                    // Another end every time: the page does not load reliably.
                    observed.coverage_incomplete = !can_settle || !same_end;
                }
                complete = true;
                reached_end = true;
                browser.pipe.trace("discovery","end","info",json!({}),json!({"phase":"growth","outcome":"complete","reached_end":true,"observed_count":observed.posts.len()}),None);
                break;
            }
            if observed.coverage_incomplete && observed.at_known_posts(scan, &covered) {
                // This pass can no longer close, so going on would only cost requests.
                complete = true;
                break;
            }
            let mut settled = !stop_refused && observed.may_stop(scan, &covered);
            if settled {
                // Read the page once more without moving it. A mark or a post that was
                // still loading changes the decision here instead of being missed.
                let mut again;
                let mut reads = 0;
                loop {
                    browser.wait(s.poll).await?;
                    again = browser.grid().await?;
                    reads += 1;
                    // One read of a page that is just being drawn decides nothing.
                    if !again.coverage_incomplete || reads >= MAX_UNSETTLED_READS {
                        break;
                    }
                }
                let gap = observed.left_a_gap(&again);
                if !gap {
                    observed.observe(&again, s.scan_limit, false);
                }
                grid = again;
                settled = !gap
                    && observed.unreported(&reported).is_empty()
                    && observed.may_stop(scan, &covered);
                if !settled {
                    unsettled += 1;
                    if unsettled <= MAX_UNSETTLED_READS {
                        continue;
                    }
                }
            }
            if settled {
                let ending = Batch {
                    mode,
                    pass,
                    reload,
                    sequence: sequence + 1,
                    observations: &[],
                    final_batch: true,
                    reached_end: false,
                    coverage_incomplete: false,
                    restart_checkpoint: false,
                };
                closed = closes(send(api, job, journal, &s, lease, ending).await)?;
                browser.pipe.trace("discovery","decision","info",json!({}),json!({"mode":"head_sync","outcome":if closed {"accepted"} else {"rejected"},"complete":closed,"reached_end":false,"observed_count":observed.posts.len()}),None);
                if closed {
                    complete = true;
                    reached_end = false;
                    break;
                }
                // The server knows better. The end of the profile needs no stop rule.
                stop_refused = true;
            }
            if s.scan_limit > 0 && observed.posts.len() >= s.scan_limit {
                return Err(Error::new(Kind::Grid));
            }
            grid = browser
                .scroll_discovery(&grid, |sample| {
                    if observed.left_a_gap(sample) {
                        return;
                    }
                    let incomplete = observed.coverage_incomplete;
                    observed.observe(sample, s.scan_limit, true);
                    if mode == "head" {
                        // The read after the scroll decides, not one during it.
                        observed.coverage_incomplete = incomplete;
                    } else {
                        observed.observe_candidates(sample);
                    }
                })
                .await?;
            if step + 1 - walk_began >= s.max_scrolls {
                return Err(Error::new(Kind::Grid));
            }
        }
        if !complete || (full && !reached_end) {
            return Err(Error::new(Kind::Grid));
        }
        observed.trace_membership(&browser.pipe, pass);
        let observations = &observed.posts;
        if matches!(mode, "full_rescan" | "bootstrap")
            && browser
                .known_profile_post_count()
                .is_some_and(|expected| observations.len() as u64 != expected)
        {
            browser.report_grid_membership().await;
        }
        if mode == "head" && reached_end {
            let unknown = observations
                .iter()
                .filter(|post| post.pin_state == "unknown")
                .count();
            if unknown > 0 {
                // An unfamiliar mark on a post prevents every early stop. Leave a trace.
                browser.pipe.trace("discovery","observe","warning",json!({}),json!({"phase":"grid_membership","reason":"ambiguous","observed_count":unknown}),None);
            }
        }
        sequence += 1;
        let ending = |final_batch| Batch {
            mode,
            pass,
            reload,
            sequence,
            observations: &[],
            final_batch,
            reached_end,
            coverage_incomplete: observed.coverage_incomplete,
            restart_checkpoint: restart_checkpoint && pass == 1 && sequence == 1,
        };
        if scan == ScanMode::Everything
            && pass == if full { 2 } else { 1 }
            && reached_end
            && !observed.coverage_incomplete
            && let Some(shown) = browser.known_profile_post_count()
            && Shortfall::of(Some(shown), observed.posts.len()) == Shortfall::Far
        {
            // Before the batch that ends the pass: after it, a crash would lose the note.
            let short = json!({"shown":shown,"found":observed.posts.len(),"last_shortcode":last_post(&grid)});
            record_short_pass(api, job, journal, &s, lease, short).await?;
        }
        if !closed && mode == "head" && observed.may_close(&covered) {
            closed = closes(send(api, job, journal, &s, lease, ending(true)).await)?;
        }
        if !closed {
            send(api, job, journal, &s, lease, ending(false)).await?;
            passes.push(PassClosure {
                mode: mode.to_owned(),
                pass,
                reload,
                sequence: sequence + 1,
                coverage_incomplete: observed.coverage_incomplete,
            });
        }
    }
    let work = read_worklist(api, job, lease, reached_end, passes.is_empty(), passes).await?;
    publish_worklist(&work, &browser.pipe).await?;
    let left = work.scope_total.saturating_sub(work.history_terminal);
    browser
        .pipe
        .news(
            if left == 0 {
                News::NothingNew
            } else {
                News::ListRead
            },
            Some(left as u64),
            &format!("Profile list read: {left} posts to look at."),
            false,
        )
        .await?;
    Ok(work)
}

/// Whether the server closed the pass. A refusal changes nothing there: the pass stays open
/// and the same sequence number is free.
fn closes(answer: Result<DiscoveryResponse>) -> Result<bool> {
    match answer {
        Ok(_) => Ok(true),
        Err(error) if error.kind == Kind::Conflict => Ok(false),
        Err(error) => Err(error),
    }
}

/// Tell the server that the profile shows more posts than a full pass found. It is a note
/// for the owner and decides nothing, so a refusal of the event does not matter.
async fn record_short_pass(
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    payload: Value,
) -> Result<()> {
    let mut body = lease_body(job);
    body["events"] = json!([{"event_id":Uuid::new_v4(),"sequence":1,"event_type":SHORT_PASS_EVENT,
        "occurred_at":chrono::Utc::now().to_rfc3339(),"payload":payload}]);
    let receipt = envelope(job.job_id, None, None, &body)?;
    // The route wants the idempotency key in the body as well. Asking for the key of the
    // same receipt again returns the same key.
    body["request_id"] = json!(journal.bound_key(job.run_id, "job.events", &receipt, None)?);
    let answer: Result<EventBatchResponse> = api
        .mutation(
            &mutation(journal, job, s, "job.events", &receipt).guarded(lease),
            &format!("/api/v1/jobs/{}/events", job.job_id),
            &body,
            false,
            crate::api::typed,
        )
        .await;
    match answer {
        Err(error)
            if !error.definite()
                || matches!(error.kind, Kind::LeaseLost | Kind::Authentication) =>
        {
            Err(error)
        }
        _ => Ok(()),
    }
}

/// Go back to where the page still showed known posts.
async fn return_to(browser: &mut Browser, grid: &Grid, scroll: f64) -> Result<Grid> {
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

/// A checkpoint contributes work only when its attested coverage agrees with
/// the live fenced worklist. Reused open passes are the server's continuation.
pub async fn checkpoint(
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<Discovery> {
    let checkpoint = job
        .resume_discovery
        .as_ref()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let closed = checkpoint.state == ResumeDiscoveryMode::Closed;
    let passes = if checkpoint.state == ResumeDiscoveryMode::Finalize {
        checkpoint
            .passes
            .iter()
            .map(|pass| PassClosure {
                mode: checkpoint.mode.as_str().to_owned(),
                pass: pass.pass_number,
                reload: pass.reload_id,
                sequence: pass.next_batch_sequence,
                coverage_incomplete: false,
            })
            .collect()
    } else {
        Vec::new()
    };
    let work = read_worklist(api, job, lease, checkpoint.reached_end, closed, passes).await?;
    if checkpoint.state == ResumeDiscoveryMode::Finalize && work.unresolved_count != 0 {
        return Err(Error::new(Kind::Protocol));
    }
    publish_worklist(&work, pipe).await?;
    Ok(work)
}

async fn read_worklist(
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    reached_end: bool,
    coverage_closed: bool,
    passes: Vec<PassClosure>,
) -> Result<Discovery> {
    let mut posts = Vec::new();
    let mut after = 0;
    let mut counts = None;
    let mut seen = BTreeSet::new();
    let skip_enabled = job.ownership_skip_contract == Some(1);
    let acquisition_skip_enabled = matches!(job.post_skip_contract, Some(1 | 2));
    loop {
        lease.check().await?;
        let mut body = lease_body(job);
        body["after_post_id"] = json!(after);
        body["limit"] = json!(200);
        if skip_enabled {
            body["ownership_skips"] = json!(true);
        }
        if acquisition_skip_enabled {
            body["post_skips"] = json!(true);
        }
        let page: JobWorklistResponse = api
            .read(
                &format!("/api/v1/jobs/{}/worklist", job.job_id),
                Some(&body),
            )
            .await?;
        if page.job_id != job.job_id
            || page.run_id != job.run_id
            || page.fence_generation != job.fence_generation
            || page.posts.len() > 200
            || page.scope_total < 0
            || page.history_terminal_count < 0
            || page.history_terminal_count > page.scope_total
            || page.unresolved_count < 0
            || page.unresolved_count > page.scope_total - page.history_terminal_count
            || page.coverage_closed != coverage_closed
            || (page.coverage_closed && page.unresolved_count != 0)
            || skip_enabled != page.ownership_skipped_count.is_some()
            || acquisition_skip_enabled != page.acquisition_skipped_count.is_some()
        {
            return Err(Error::new(Kind::Protocol));
        }
        let current = (
            page.scope_total,
            page.history_terminal_count,
            page.coverage_closed,
            page.unresolved_count,
            page.ownership_skipped_count.unwrap_or_default(),
            page.acquisition_skipped_count.unwrap_or_default(),
        );
        if counts.is_some_and(|c| c != current) {
            return Err(Error::new(Kind::Protocol));
        }
        counts = Some(current);
        for post in page.posts {
            if post.post_id <= after
                || !seen.insert(post.shortcode.clone())
                || post.acquisition_skipped == Some(false)
                || (!acquisition_skip_enabled
                    && (post.acquisition_skipped.is_some()
                        || post.skip_stage.is_some()
                        || post.skip_reason.is_some()))
                || (post.acquisition_skipped == Some(true)
                    && (post.ownership_skipped == Some(true)
                        || if post
                            .skip_stage
                            .is_some_and(|stage| stage.as_str() == "membership")
                        {
                            job.post_skip_contract != Some(2)
                        } else {
                            post.membership_state != MembershipState::Verified
                        }
                        || post.skip_stage.is_none()
                        || post.skip_reason.is_none()))
                || (post.acquisition_skipped.is_none()
                    && (post.skip_stage.is_some() || post.skip_reason.is_some()))
                || post.ownership_skipped == Some(false)
                || post.ownership_skip_eligible == Some(false)
                || (!skip_enabled
                    && (post.ownership_skipped.is_some() || post.ownership_skip_eligible.is_some()))
                || (post.ownership_skip_eligible == Some(true)
                    && (post.ownership_skipped == Some(true)
                        || post.membership_state != MembershipState::Unresolved))
            {
                return Err(Error::new(Kind::Protocol));
            }
            after = post.post_id;
            posts.push(post);
        }
        let expected = current.0 - current.1;
        if posts.len() as i64 > expected {
            return Err(Error::new(Kind::Protocol));
        }
        match page.next_after_post_id {
            None => {
                if posts.len() as i64 != expected {
                    return Err(Error::new(Kind::Protocol));
                }
                break;
            }
            Some(cursor) if cursor == after && (posts.len() as i64) < expected => {}
            _ => return Err(Error::new(Kind::Protocol)),
        }
    }
    let unresolved_in_worklist = posts
        .iter()
        .filter(|post| {
            post.membership_state == MembershipState::Unresolved
                && post.ownership_skipped != Some(true)
                && post.acquisition_skipped != Some(true)
        })
        .count() as i64;
    let skipped_in_worklist = posts
        .iter()
        .filter(|post| post.ownership_skipped == Some(true))
        .count() as i64;
    let acquisition_skipped_in_worklist = posts
        .iter()
        .filter(|post| post.acquisition_skipped == Some(true))
        .count() as i64;
    if counts.is_none_or(|counts| {
        counts.3 != unresolved_in_worklist
            || counts.4 != skipped_in_worklist
            || counts.5 != acquisition_skipped_in_worklist
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    posts.sort_by_key(|p| (p.discovery_position, p.post_id));
    if reached_end {
        posts.reverse();
    }
    let (scope_total, history_terminal, coverage_closed, unresolved_count, _, _) =
        counts.ok_or_else(|| Error::new(Kind::Protocol))?;
    let mut shortcodes = Vec::new();
    let mut ownership_skip_candidates = Vec::new();
    let mut membership_skip_candidates = Vec::new();
    let mut ownership_skipped = Vec::new();
    let mut acquisition_skipped = Vec::new();
    for post in posts {
        if post.acquisition_skipped == Some(true) {
            let skipped = AcquisitionSkip {
                shortcode: post.shortcode,
                stage: post.skip_stage.ok_or_else(|| Error::new(Kind::Protocol))?,
                reason: post.skip_reason.ok_or_else(|| Error::new(Kind::Protocol))?,
            };
            skipped.validate()?;
            acquisition_skipped.push(skipped);
        } else if post.ownership_skipped == Some(true) {
            ownership_skipped.push(post.shortcode);
        } else if post.membership_state == MembershipState::Verified {
            shortcodes.push(post.shortcode);
        } else if job.post_skip_contract == Some(2) && reached_end {
            membership_skip_candidates.push(post.shortcode);
        } else if post.ownership_skip_eligible == Some(true) {
            ownership_skip_candidates.push(post.shortcode);
        }
    }
    Ok(Discovery {
        shortcodes,
        ownership_skip_candidates,
        membership_skip_candidates,
        ownership_skipped,
        acquisition_skipped,
        scope_total,
        history_terminal,
        coverage_closed,
        unresolved_count,
        reached_end,
        passes,
    })
}

async fn publish_worklist(work: &Discovery, pipe: &NativePipe) -> Result<()> {
    pipe.progress(Update::Scope {
        total: work.scope_total,
        history: work.history_terminal,
        coverage_closed: work.coverage_closed,
        unresolved_count: work.unresolved_count,
        ownership_skipped: &work.ownership_skipped,
        acquisition_skipped: &work.acquisition_skipped,
    })
    .await?;
    pipe.trace("discovery","end","info",json!({}),json!({"phase":"response","scope_total":work.scope_total,"history_terminal":work.history_terminal,"reached_end":work.reached_end,"coverage_closed":work.coverage_closed,"unresolved_count":work.unresolved_count,"outcome":if work.coverage_closed {"accepted"} else {"incomplete"}}),None);
    Ok(())
}

pub async fn reread_after_skips(
    discovery: &mut Discovery,
    skipped: &BTreeSet<String>,
    acquisition_skipped: &BTreeSet<String>,
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    let mut current = read_worklist(
        api,
        job,
        lease,
        discovery.reached_end,
        discovery.coverage_closed,
        Vec::new(),
    )
    .await?;
    if current.scope_total != discovery.scope_total
        || current.history_terminal != discovery.history_terminal
        || current.ownership_skipped.iter().collect::<BTreeSet<_>>()
            != discovery
                .ownership_skipped
                .iter()
                .chain(skipped.iter())
                .collect()
        || current
            .acquisition_skipped
            .iter()
            .map(|skip| &skip.shortcode)
            .collect::<BTreeSet<_>>()
            != discovery
                .acquisition_skipped
                .iter()
                .map(|skip| &skip.shortcode)
                .chain(acquisition_skipped.iter())
                .collect()
        || discovery
            .acquisition_skipped
            .iter()
            .any(|skip| !current.acquisition_skipped.contains(skip))
    {
        return Err(Error::new(Kind::Protocol));
    }
    publish_worklist(&current, pipe).await?;
    current.passes = std::mem::take(&mut discovery.passes);
    *discovery = current;
    Ok(())
}

pub async fn recheck_finalized_checkpoint(
    discovery: &Discovery,
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    let checkpoint = job
        .resume_discovery
        .as_ref()
        .filter(|checkpoint| checkpoint.state == ResumeDiscoveryMode::Finalize)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let current = read_worklist(api, job, lease, checkpoint.reached_end, true, Vec::new()).await?;
    if !discovery.coverage_closed
        || current.scope_total != discovery.scope_total
        || current.history_terminal != discovery.history_terminal
        || current.unresolved_count != discovery.unresolved_count
        || current.shortcodes != discovery.shortcodes
        || current.ownership_skipped != discovery.ownership_skipped
        || current.acquisition_skipped != discovery.acquisition_skipped
    {
        return Err(Error::new(Kind::Protocol));
    }
    publish_worklist(&current, pipe).await
}

/// Close only after publication inspection has classified the finite scope.
/// Both full-scan passes retain their independent server-side eligible-set proof.
pub async fn close(
    discovery: &mut Discovery,
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    if discovery.coverage_closed {
        return Ok(());
    }
    if discovery.passes.is_empty() {
        return Err(Error::new(Kind::Protocol));
    }
    if discovery.unresolved_count != 0
        || discovery.passes.iter().any(|pass| pass.coverage_incomplete)
    {
        let _ = pipe.event(&format!("Coverage remains open: {} registered member identities need verification; primary collection coverage must be resolved before completion. Verified photos are preserved.",discovery.unresolved_count),true).await;
        return Err(Error::new(Kind::IncompleteWork));
    }
    for pass in &discovery.passes {
        let ack = send(
            api,
            job,
            journal,
            s,
            lease,
            Batch {
                mode: &pass.mode,
                pass: pass.pass,
                reload: pass.reload,
                sequence: pass.sequence,
                observations: &[],
                final_batch: true,
                reached_end: true,
                coverage_incomplete: false,
                restart_checkpoint: false,
            },
        )
        .await
        .map_err(|error| {
            if error.kind == Kind::Conflict {
                Error::new(Kind::IncompleteWork)
            } else {
                error
            }
        })?;
        let expected = if pass.mode == "full_rescan" && pass.pass == 1 {
            "reload_required"
        } else {
            "closed"
        };
        if ack.scan_state.as_str() != expected {
            return Err(Error::new(Kind::Protocol));
        }
    }
    discovery.coverage_closed = true;
    Ok(())
}
struct Batch<'a> {
    mode: &'a str,
    pass: i64,
    reload: Option<Uuid>,
    sequence: i64,
    observations: &'a [Observation],
    final_batch: bool,
    reached_end: bool,
    coverage_incomplete: bool,
    restart_checkpoint: bool,
}
async fn send(
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    batch: Batch<'_>,
) -> Result<DiscoveryResponse> {
    let Batch {
        mode,
        pass,
        reload,
        sequence,
        observations,
        final_batch,
        reached_end,
        coverage_incomplete,
        restart_checkpoint,
    } = batch;
    // The live header is contextual: publication cutoff and primary membership
    // evidence determine this campaign's finite coverage, never count equality.
    let mut body = lease_body(job);
    body["scan"] = json!({"mode":mode,"batch_sequence":sequence,"final_batch":final_batch,"reached_end":reached_end,"pass_number":pass,"reload_id":reload,"coverage_incomplete":coverage_incomplete});
    if restart_checkpoint {
        body["scan"]["restart_checkpoint"] = json!(true);
    }
    body["posts"]=json!(observations.iter().map(|o|json!({"shortcode":o.shortcode,"canonical_url":format!("https://www.instagram.com/p/{}/",o.shortcode),"position":o.position,"pin_state":o.pin_state,"membership_state":o.membership_state})).collect::<Vec<_>>());
    let receipt = envelope(job.job_id, None, None, &body)?;
    api.mutation(
        &mutation(journal, job, s, "job.discoveries", &receipt).guarded(lease),
        &format!("/api/v1/jobs/{}/discoveries", job.job_id),
        &body,
        false,
        |value| {
            let result: DiscoveryResponse = crate::api::typed(value)?;
            let expected = observations
                .iter()
                .map(|o| o.shortcode.as_str())
                .collect::<BTreeSet<_>>();
            let actual = result
                .accepted
                .iter()
                .map(|a| a.shortcode.as_str())
                .collect::<BTreeSet<_>>();
            let state = if !final_batch {
                "accepting"
            } else if mode == "full_rescan" && pass == 1 {
                "reload_required"
            } else {
                "closed"
            };
            if actual != expected
                || result.accepted.len() != observations.len()
                || result.scan_state.as_str() != state
            {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(result)
        },
    )
    .await
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        lease::Cancellation,
        test_http::{Peer, Reply, claim},
    };
    use std::{os::unix::fs::PermissionsExt, sync::Arc};

    #[tokio::test]
    async fn membership_ignore_reuse_accepts_later_verified_evidence_without_reacquisition() {
        for (contract, membership) in [
            (2, "verified"),
            (2, "unresolved"),
            (1, "verified"),
            (1, "unresolved"),
        ] {
            let root = tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir()
                .unwrap();
            let mut job = claim(Uuid::new_v4());
            job.post_skip_contract = Some(contract);
            let journal = Arc::new(
                Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
            );
            journal
                .begin(
                    job.campaign_id,
                    Some(job.profile.username.clone()),
                    &"a".repeat(64),
                )
                .unwrap();
            journal
                .checkpoint(
                    job.campaign_id,
                    job.job_id,
                    job.run_id,
                    job.lease_expires_at.utc(),
                )
                .unwrap();
            let peer=Peer::start(vec![
                Reply::Json(200,json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at})),
                Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                    "scope_total":1,"history_terminal_count":0,"coverage_closed":true,"unresolved_count":0,
                    "next_after_post_id":null,"acquisition_skipped_count":1,"posts":[{"post_id":1,"shortcode":"Remembered",
                    "canonical_url":"https://www.instagram.com/p/Remembered/","discovery_position":1,"membership_state":membership,
                    "acquisition_skipped":true,"skip_stage":"membership","skip_reason":"membership_unverified"}]})),
            ],Uuid::new_v4()).await;
            let mut lease = Lease::start(
                peer.client.clone(),
                job.clone(),
                journal,
                Cancellation::default(),
                0,
                0.0,
                0.0,
            )
            .await
            .unwrap();
            match read_worklist(&peer.client, &job, &lease, true, true, Vec::new()).await {
                Ok(work) => {
                    assert_eq!(contract, 2);
                    assert_eq!(work.acquisition_skipped.len(), 1);
                    assert!(work.shortcodes.is_empty());
                    assert!(work.membership_skip_candidates.is_empty());
                    assert_eq!(work.unresolved_count, 0);
                }
                Err(error) => {
                    assert_eq!(contract, 1);
                    assert_eq!(error.kind, Kind::Protocol);
                }
            }
            lease.stop().await.unwrap();
            assert_eq!(peer.finish().await.len(), 2);
        }
    }

    #[tokio::test]
    async fn finite_scope_finalization_preserves_independent_passes_and_unresolved_gate() {
        for unresolved in [0, 1] {
            let root = tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir()
                .unwrap();
            let job = claim(Uuid::new_v4());
            let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
            journal
                .begin(
                    job.campaign_id,
                    Some(job.profile.username.clone()),
                    &"a".repeat(64),
                )
                .unwrap();
            journal
                .checkpoint(
                    job.campaign_id,
                    job.job_id,
                    job.run_id,
                    job.lease_expires_at.utc(),
                )
                .unwrap();
            let mut replies = vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )];
            if unresolved == 0 {
                replies.extend([
                    Reply::Json(
                        200,
                        json!({"accepted":[],"scan_state":"reload_required","duplicate":false}),
                    ),
                    Reply::Json(
                        200,
                        json!({"accepted":[],"scan_state":"closed","duplicate":false}),
                    ),
                ]);
            }
            let peer = Peer::start(replies, Uuid::new_v4()).await;
            let mut lease = Lease::start(
                peer.client.clone(),
                job.clone(),
                journal.clone(),
                Cancellation::default(),
                0,
                0.0,
                0.0,
            )
            .await
            .unwrap();
            let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
            let output = rustix::io::dup(&engine).unwrap();
            let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
            let reloads = [Uuid::new_v4(), Uuid::new_v4()];
            let mut discovered = Discovery {
                shortcodes: vec!["Verified".into()],
                ownership_skip_candidates: Vec::new(),
                membership_skip_candidates: Vec::new(),
                ownership_skipped: Vec::new(),
                acquisition_skipped: Vec::new(),
                reached_end: true,
                scope_total: 1,
                history_terminal: 0,
                coverage_closed: false,
                unresolved_count: unresolved,
                passes: vec![
                    PassClosure {
                        mode: "full_rescan".into(),
                        pass: 1,
                        reload: Some(reloads[0]),
                        sequence: 4,
                        coverage_incomplete: false,
                    },
                    PassClosure {
                        mode: "full_rescan".into(),
                        pass: 2,
                        reload: Some(reloads[1]),
                        sequence: 3,
                        coverage_incomplete: false,
                    },
                ],
            };
            let result = close(
                &mut discovered,
                &peer.client,
                &job,
                &journal,
                &Settings::fixture(),
                &lease,
                &pipe,
            )
            .await;
            if unresolved == 0 {
                result.unwrap();
                assert!(discovered.coverage_closed);
            } else {
                assert_eq!(result.unwrap_err().kind, Kind::IncompleteWork);
                assert!(!discovered.coverage_closed);
            }
            lease.stop().await.unwrap();
            let requests = peer.finish().await;
            assert_eq!(requests.len(), if unresolved == 0 { 3 } else { 1 });
            for (index, request) in requests.iter().skip(1).enumerate() {
                assert_eq!(request.body["scan"]["pass_number"], index + 1);
                assert_eq!(request.body["scan"]["reload_id"], json!(reloads[index]));
                assert_eq!(
                    request.body["scan"]["batch_sequence"],
                    if index == 0 { 4 } else { 3 }
                );
                assert_eq!(request.body["scan"]["final_batch"], true);
            }
        }
    }

    #[tokio::test]
    async fn finite_scope_header_is_context_and_primary_coverage_is_explicit() {
        for (mode, pass, _header, open) in [
            ("full_rescan", 1, Some(76), false),
            ("full_rescan", 2, Some(72), false),
            ("bootstrap", 1, None, false),
            ("bootstrap", 1, Some(797), true),
        ] {
            let root = tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir()
                .unwrap();
            let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
            let job = claim(Uuid::new_v4());
            journal
                .begin(
                    job.campaign_id,
                    Some(job.profile.username.clone()),
                    &"a".repeat(64),
                )
                .unwrap();
            journal
                .checkpoint(
                    job.campaign_id,
                    job.job_id,
                    job.run_id,
                    job.lease_expires_at.utc(),
                )
                .unwrap();
            let state = if open {
                "accepting"
            } else if mode == "full_rescan" && pass == 1 {
                "reload_required"
            } else {
                "closed"
            };
            let peer = Peer::start(
                vec![
                    Reply::Json(
                        200,
                        json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
                    ),
                    Reply::Json(
                        200,
                        json!({"accepted":[],"scan_state":state,"duplicate":false}),
                    ),
                ],
                Uuid::new_v4(),
            )
            .await;
            let mut lease = Lease::start(
                peer.client.clone(),
                job.clone(),
                journal.clone(),
                Cancellation::default(),
                0,
                0.0,
                0.0,
            )
            .await
            .unwrap();
            let response = send(
                &peer.client,
                &job,
                &journal,
                &Settings::fixture(),
                &lease,
                Batch {
                    mode,
                    pass,
                    reload: (mode == "full_rescan").then(Uuid::new_v4),
                    sequence: 1,
                    observations: &[],
                    final_batch: !open,
                    reached_end: true,
                    coverage_incomplete: open,
                    restart_checkpoint: false,
                },
            )
            .await
            .unwrap();
            assert_eq!(response.scan_state.as_str(), state);
            lease.stop().await.unwrap();
            let requests = peer.finish().await;
            assert_eq!(requests.len(), 2);
            assert_eq!(requests[1].body["scan"]["coverage_incomplete"], open);
            assert_eq!(requests[1].body["scan"]["reached_end"], true);
            assert!(journal.state().unwrap().records.is_empty());
        }
    }

    #[test]
    fn finite_scope_candidates_preserve_order_and_only_promote() {
        let grid = |verified: bool| Grid {
            observations: vec![Observation {
                shortcode: "Ordinary".into(),
                pin_state: "unpinned".into(),
                position: 2,
                membership_state: MembershipState::Verified,
            }],
            unresolved_members: if verified {
                vec![]
            } else {
                vec![Observation {
                    shortcode: "Candidate".into(),
                    pin_state: "unknown".into(),
                    position: 1,
                    membership_state: MembershipState::Unresolved,
                }]
            },
            coverage_incomplete: false,
            profile_post_count: Some(3),
            height: 1000.0,
            scroll: 0.0,
            viewport: 800.0,
            max_scroll: 200.0,
            bottom: false,
            membership_candidates: vec![],
            membership_candidates_capped: false,
        };
        let mut pass = PassObservations::default();
        pass.observe(&grid(false), 0, false);
        assert_eq!(
            pass.posts
                .iter()
                .map(|p| p.shortcode.as_str())
                .collect::<Vec<_>>(),
            vec!["Candidate", "Ordinary"]
        );
        let mut promoted = grid(true);
        promoted.observations.insert(
            0,
            Observation {
                shortcode: "Candidate".into(),
                pin_state: "unpinned".into(),
                position: 1,
                membership_state: MembershipState::Verified,
            },
        );
        pass.observe(&promoted, 0, false);
        pass.observe(&grid(false), 0, false);
        assert_eq!(pass.posts[0].membership_state, MembershipState::Verified);
        assert_eq!(pass.posts[0].position, 1);
    }
}
