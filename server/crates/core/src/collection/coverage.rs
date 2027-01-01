//! When a scan for new posts may stop. The apps and the server use this one function.
use crate::base::limits::{STOP_POSTS_COVERED, STOP_POSTS_LOADED};
use std::collections::HashSet;

/// A list without one of so many posts of before may be somebody else's. With fewer, all of them
/// may just have been deleted.
pub const ENOUGH_TO_KNOW: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    Unknown,
    Pinned,
    Unpinned,
}
/// One post in the order the profile shows it, newest first below the pinned ones.
#[derive(Clone, Copy, Debug)]
pub struct LoadedPost<'a> {
    pub post_code: &'a str,
    pub pin: Pin,
    /// Seen in any scan of this profile whose coverage closed, whatever became of the
    /// post. Being saved is not enough.
    pub covered: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanMode {
    NewPosts,
    /// The owner asked for a complete pass.
    Everything,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStep {
    Scroll,
    /// The rest of the profile is known.
    StopAtKnownPosts,
    StopAtProfileEnd,
}

/// Decide from every post loaded so far.
pub fn next_step(mode: ScanMode, posts: &[LoadedPost<'_>], profile_ended: bool) -> NextStep {
    if profile_ended {
        return NextStep::StopAtProfileEnd;
    }
    // Loading more can report a post again. Only its first appearance counts.
    let mut codes = HashSet::new();
    let posts: Vec<_> = posts
        .iter()
        .filter(|post| codes.insert(post.post_code))
        .collect();
    if mode == ScanMode::Everything
        || posts.len() < STOP_POSTS_LOADED
        || posts.iter().any(|post| post.pin == Pin::Unknown)
    {
        return NextStep::Scroll;
    }
    let known = posts
        .iter()
        .rev()
        .take_while(|post| post.covered)
        .filter(|post| post.pin == Pin::Unpinned)
        .count();
    if known >= STOP_POSTS_COVERED {
        NextStep::StopAtKnownPosts
    } else {
        NextStep::Scroll
    }
}

/// A post that a scan saw.
#[derive(Clone, Copy, Debug)]
pub struct SeenPost<'a> {
    pub post_code: &'a str,
    /// Published after the cutoff of the job or after the end of a chosen date range, so
    /// this scan left it to the next one.
    pub after_cutoff: bool,
}
/// The covered posts of one profile.
#[derive(Clone, Debug, Default)]
pub struct CoveredPosts(HashSet<String>);
impl CoveredPosts {
    pub fn contains(&self, post_code: &str) -> bool {
        self.0.contains(post_code)
    }
    /// Call only when the coverage of a scan closed, with every post that scan saw. An
    /// interrupted scan leaves a gap below its newest posts and adds nothing. A post that
    /// nobody opened yet counts as well: the next job adopts every post that any scan saw and
    /// that is not complete, so none is lost. One after the cutoff was not collected and
    /// stays new.
    pub fn close_scan<'a>(&mut self, seen: impl IntoIterator<Item = SeenPost<'a>>) {
        let done = seen.into_iter().filter(|post| !post.after_cutoff);
        self.0.extend(done.map(|post| post.post_code.to_owned()));
    }
}

#[cfg(test)]
mod tests;
