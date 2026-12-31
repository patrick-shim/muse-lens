//! What each speed allows. These numbers and the ones of the parent are to be corrected after the
//! first weeks of normal use. The waits after a 429 are in `base/limits.rs`.
use crate::contracts::pace::{Lowered, Speed};

/// Seconds, and how much may be done in them.
pub type Limits = [(i64, i64); 3];
/// What one of the speeds allows, as the owner chose the days: 300, 500 and 1,000 posts. In the
/// records of real runs a 429 came mostly after 320 to 1,138 posts in 24 hours, and after every
/// hour above 200. So the ten minutes and the hour do not follow the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    pub posts: Limits,
    /// Starts of profiles and scrolls that load more of a list, counted beside the posts. An
    /// estimate.
    pub lists_a_day: i64,
    /// So many of them in a row, and then [`LIST_REST`] seconds without one. The owner chose
    /// five minutes after 1,000 posts, and one of them shows about 12.
    pub lists_in_a_row: i64,
    /// About how long 100 posts take, from a simulation with 12 seconds for a post. To correct
    /// with real runs.
    pub minutes_for_100_posts: u32,
}
const SLOW: Stage = Stage {
    posts: [(600, 15), (3_600, 60), (86_400, 300)],
    lists_a_day: 250,
    lists_in_a_row: 42,
    minutes_for_100_posts: 140,
};
const NORMAL: Stage = Stage {
    posts: [(600, 25), (3_600, 100), (86_400, 500)],
    lists_a_day: 400,
    lists_in_a_row: 70,
    minutes_for_100_posts: 60,
};
const FAST: Stage = Stage {
    posts: [(600, 35), (3_600, 150), (86_400, 1_000)],
    lists_a_day: LISTS_A_DAY,
    lists_in_a_row: 84,
    minutes_for_100_posts: 30,
};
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
