//! What each speed allows. These numbers and the ones of the parent are to be corrected after the
//! first weeks of normal use. The waits after a 429 are in `base/limits.rs`.
use crate::contracts::pace::{Lowered, Speed};

/// Seconds, and how much may be done in them.
pub type Spans = [(i64, i64); 3];
/// What one of the speeds allows: in an hour, in three and in a day. The owner chose the days: 300,
/// 500 and 1,000 posts. Before both refusals with a known pace the hours had at most 151 posts, as
/// many as hours without one, but the last three together had 425 and 402. The most that three hours
/// had without a refusal are 317. After every hour above 200 a 429 came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    pub posts: Spans,
    /// Starts of profiles and scrolls that load more of a list, counted beside the posts. An
    /// estimate.
    pub lists_a_day: i64,
    /// So many of them in a row, and then [`LIST_REST`] seconds without one. The owner chose
    /// five minutes after 1,000 posts, and one of them shows about 12.
    pub lists_in_a_row: i64,
    /// About how long one computer takes for 100 posts at an even pace, with the long rest between them.
    pub minutes_for_100_posts: u32,
}
const SLOW: Stage = Stage {
    posts: [(3_600, 40), (10_800, 110), (86_400, 300)],
    lists_a_day: 250,
    lists_in_a_row: 42,
    minutes_for_100_posts: 250,
};
const NORMAL: Stage = Stage {
    posts: [(3_600, 60), (10_800, 170), (86_400, 500)],
    lists_a_day: 400,
    lists_in_a_row: 70,
    minutes_for_100_posts: 185,
};
const FAST: Stage = Stage {
    posts: [(3_600, 100), (10_800, 250), (86_400, 1_000)],
    lists_a_day: LISTS_A_DAY,
    lists_in_a_row: 84,
    minutes_for_100_posts: 145,
};
/// So many posts may follow each other at once. Then they come evenly, so that an hour is not used
/// up in its first minutes and waited out. A slowed pace divides it.
pub const POSTS_AT_ONCE: i64 = 5;
/// The most of any speed. The apps judge with it whether a list can be read in one day.
pub const LISTS_A_DAY: i64 = 500;
pub const LIST_REST: i64 = 5 * 60;
/// Multiplies the waits of the apps at [`Speed::Slow`].
pub const SLOW_FACTOR: i64 = 2;

impl Speed {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];
    pub const fn stage(self) -> Stage {
        match self {
            Self::Slow => SLOW,
            Self::Normal => NORMAL,
            Self::Fast => FAST,
        }
    }
    /// Posts in 24 hours.
    pub const fn posts_a_day(self) -> i64 {
        self.stage().posts[2].1
    }
    /// What was chosen under this name with a server up to build 203. Its normal and its fast
    /// one both had 500 posts in a day, and the owner keeps them.
    pub const fn from_before(self) -> Self {
        match self {
            Self::Slow => Self::Slow,
            Self::Normal | Self::Fast => Self::Normal,
        }
    }
    /// The name under which such a server allows the nearest to this one.
    pub const fn for_before(self) -> Self {
        match self {
            Self::Slow => Self::Slow,
            Self::Normal | Self::Fast => Self::Normal,
        }
    }
}
impl Lowered {
    /// The same share of another number for a whole day.
    pub fn share(self, whole: i64, speed: Speed) -> i64 {
        whole * self.posts_a_day / speed.posts_a_day()
    }
}
