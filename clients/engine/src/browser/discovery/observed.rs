//! What one pass has seen of the list, and what that says about its end.
use super::*;

const MAX_PASS_REJECTIONS: usize = 256;
const MAX_TRACE_SAMPLES: usize = 16;
/// The number of posts that a profile names is often off by this many.
pub(super) const COUNT_TOLERANCE: u64 = 3;
/// The posts that the page loads at once.
pub(super) const PAGE_LOAD: u64 = 12;
/// How far the page stayed below the number of posts that the profile shows.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shortfall {
    Unknown,
    Usual,
    /// The last load may have failed, or the number is wrong.
    Doubtful,
    /// So many are missing that the owner is told.
    Far,
}
impl Shortfall {
    pub(super) fn of(shown: Option<u64>, seen: usize) -> Self {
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
pub(super) type Reported = BTreeMap<String, (MembershipState, String)>;
pub(super) fn standing(post: &Observation) -> (MembershipState, String) {
    (post.membership_state, post.pin_state.clone())
}
fn members(grid: &Grid) -> impl Iterator<Item = &Observation> {
    grid.observations.iter().chain(&grid.unresolved_members)
}
/// The post at the end of the page.
pub(super) fn last_post(grid: &Grid) -> Option<&str> {
    members(grid)
        .max_by_key(|post| post.position)
        .map(|post| post.shortcode.as_str())
}
#[derive(Default)]
pub(super) struct PassObservations {
    pub(super) posts: Vec<Observation>,
    pub(super) by_code: BTreeMap<String, usize>,
    /// Where the last read showed each post that is not pinned.
    last_order: BTreeMap<String, i64>,
    order_ambiguous: bool,
    intermediate_only: BTreeSet<usize>,
    pub(super) rejected: BTreeMap<String, Value>,
    rejection_sample_capped: bool,
    pub(super) coverage_incomplete: bool,
    /// Posts from before the page was left that it has not shown again. The owner may have
    /// removed them, so they say nothing about how much of the list was read.
    pub(super) not_again: BTreeSet<String>,
}

impl PassObservations {
    /// To compare with the number of posts that the profile names now.
    pub(super) fn seen(&self) -> usize {
        self.posts.len() - self.not_again.len()
    }

    /// The page shows posts now, and none of those that were here before.
    pub(super) fn shows_none_of(&self, before: &HashSet<String>) -> bool {
        before.len() >= ENOUGH_TO_KNOW
            && self.seen() > 0
            && !self.posts.iter().any(|post| {
                before.contains(&post.shortcode) && !self.not_again.contains(&post.shortcode)
            })
    }

    pub(super) fn observe(&mut self, grid: &Grid, scan_limit: usize, intermediate: bool) {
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
            self.not_again.remove(&post.shortcode);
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
    pub(super) fn left_a_gap(&self, grid: &Grid) -> bool {
        // The first read of a page that was opened again starts at its top.
        self.seen() > 0
            && members(grid).next().is_some()
            && !members(grid).any(|post| self.by_code.contains_key(&post.shortcode))
    }

    /// Nothing keeps the server from closing this pass. A covered post whose membership
    /// cannot be read again was skipped by an earlier job.
    pub(super) fn may_close(&self, covered: &HashSet<&str>) -> bool {
        !self.coverage_incomplete
            && self.posts.iter().all(|post| {
                post.membership_state == MembershipState::Verified
                    || covered.contains(post.shortcode.as_str())
            })
    }

    pub(super) fn may_stop(&self, scan: ScanMode, covered: &HashSet<&str>) -> bool {
        self.may_close(covered) && self.at_known_posts(scan, covered)
    }

    /// The stop rule of `core`, for a pass that may or may not close.
    pub(super) fn at_known_posts(&self, scan: ScanMode, covered: &HashSet<&str>) -> bool {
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
    pub(super) fn is_the_end(
        &self,
        grid: &Grid,
        covered: &HashSet<&str>,
        shown: Option<u64>,
    ) -> bool {
        shown.is_some_and(|shown| shown <= self.posts.len() as u64 + COUNT_TOLERANCE)
            || last_post(grid).is_some_and(|code| covered.contains(code))
    }

    /// The post at the end of the page, as an index of the observed ones.
    pub(super) fn end_of(&self, grid: &Grid) -> Option<usize> {
        last_post(grid).and_then(|code| self.by_code.get(code).copied())
    }

    /// Posts the server does not know yet, or knows with another pin or membership.
    pub(super) fn unreported(&self, reported: &Reported) -> Vec<Observation> {
        self.posts
            .iter()
            .filter(|post| reported.get(&post.shortcode) != Some(&standing(post)))
            .cloned()
            .collect()
    }

    pub(super) fn observe_candidates(&mut self, grid: &Grid) {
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

    pub(super) fn trace_membership(&self, pipe: &NativePipe, pass: i64) {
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
