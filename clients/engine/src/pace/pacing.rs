//! The time between two actions on Instagram, and the permit of the shared pace for each.
use crate::{
    app::pipe::NativePipe,
    base::{error::Result, shown::Pause},
    pace::permits::{Pace, Until},
    waiting::cancellation::Cancellation,
};
use muselens_core::collection::pace::Wanted;
use std::{sync::Arc, time::Duration};

/// The list of a profile is read in one go: this many scrolls, then one short rest.
const SCROLLS_IN_A_ROW: u32 = 5;
/// Scrolls through posts that the page has already, before the next one counts in any case: so far
/// down, which is a little more than a group of posts is high, or so many of them.
pub(crate) const FREE_WAY: f64 = 1_400.0;
pub(crate) const FREE_SCROLLS: u32 = 8;
/// The page shows below a list that its next posts are on their way. The sign was 88 pixels high,
/// and a row of posts 332.
pub(crate) const LOADING_SIGN: f64 = 120.0;
/// Milliseconds before the next post, and before the next slide of the open one, at every pace.
/// The owner chose them. How many posts are opened is held by the limits, which a slowed pace
/// divides.
const BEFORE_A_POST: std::ops::RangeInclusive<u64> = 1_000..=3_000;
const BEFORE_A_SLIDE: std::ops::RangeInclusive<u64> = 1_000..=5_000;
/// Milliseconds before a list.
const BEFORE_A_LIST: std::ops::RangeInclusive<u64> = 1_000..=3_000;
/// Milliseconds before a list, and before each scroll in it, while the pace is slowed.
const SLOWED: std::ops::RangeInclusive<u64> = 1_000..=15_000;
/// Milliseconds in which the next posts of a list may still come by themselves.
const MORE_POSTS: std::ops::RangeInclusive<u64> = 1_000..=10_000;
const LIST_REST: std::ops::RangeInclusive<u64> = 1_000..=3_000;
/// How soon the page is looked at again after such a scroll.
pub(crate) const LIST_POLL: f64 = 0.4;

#[derive(Clone)]
pub struct ActionPacing {
    fixed: Option<Duration>,
    /// Only the offline fixture and tests work without it.
    shared: Option<Shared>,
}
#[derive(Clone)]
struct Shared {
    pace: Arc<Pace>,
    gentler: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    Navigation,
    /// The start of a profile, which loads the first posts of its list.
    Profile,
    Carousel,
    Scroll,
    /// A scroll through posts that the page has already.
    LoadedPosts,
    Photo,
}
impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Navigation | Self::Profile => "navigation",
            Self::Carousel => "carousel advance",
            Self::Scroll | Self::LoadedPosts => "grid scroll",
            Self::Photo => "photo request",
        }
    }
    /// A page or a scroll for more. Slides, photos and posts that are loaded belong to a
    /// page that is open.
    fn counts(self) -> bool {
        matches!(self, Self::Navigation | Self::Profile | Self::Scroll)
    }
}
/// Allows one action until a time.
#[derive(Clone, Copy)]
pub(crate) struct Permit(Option<Until>);
impl Permit {
    pub(crate) fn valid(self) -> bool {
        self.0.is_none_or(|until| !until.over())
    }
}
impl ActionPacing {
    pub(crate) fn shared(pace: Arc<Pace>, gentler: bool) -> Self {
        Self {
            #[cfg(all(test, unix))]
            fixed: pace.hurried.then_some(Duration::ZERO),
            #[cfg(not(all(test, unix)))]
            fixed: None,
            shared: Some(Shared { pace, gentler }),
        }
    }
    pub(crate) fn disabled() -> Self {
        Self {
            fixed: Some(Duration::ZERO),
            shared: None,
        }
    }
    #[cfg(all(test, unix))]
    pub(crate) fn fixed(duration: Duration) -> Self {
        Self {
            fixed: Some(duration),
            ..Self::asking(crate::pace::permits::tests::generous())
        }
    }
    #[cfg(all(test, unix))]
    pub(crate) fn resting(self, before_each: Duration) -> Self {
        Self {
            fixed: Some(before_each),
            ..self
        }
    }
    /// The real questions without the time between the actions.
    #[cfg(all(test, unix))]
    pub(crate) fn asking(pace: Arc<Pace>) -> Self {
        Self {
            fixed: Some(Duration::ZERO),
            ..Self::shared(pace, false)
        }
    }
    /// Divides the limits, and multiplies the waits after something failed. The gentler setting is
    /// in it already.
    pub(crate) fn factor(&self) -> f64 {
        self.pace().map_or(1.0, |pace| pace.factor())
    }
    pub(crate) fn pace(&self) -> Option<&Arc<Pace>> {
        self.shared.as_ref().map(|shared| &shared.pace)
    }
    /// The time before an action, and the only one: nothing else waits between two posts or two
    /// photos. The photo of a slide follows at once. A slowed pace waits longer in the lists, and
    /// its limits hold how much is opened.
    pub(crate) fn sample(&self, action: Action) -> Duration {
        let between = |milliseconds| self.between(milliseconds);
        match action {
            Action::Navigation => between(BEFORE_A_POST),
            Action::Carousel => between(BEFORE_A_SLIDE),
            Action::Photo => self.fixed.unwrap_or_default(),
            Action::Profile | Action::Scroll | Action::LoadedPosts => {
                if self.fixed.is_some() || self.factor() > 1.0 {
                    between(SLOWED)
                } else if action.counts() {
                    between(BEFORE_A_LIST)
                } else {
                    Duration::ZERO
                }
            }
        }
    }
    fn between(&self, milliseconds: std::ops::RangeInclusive<u64>) -> Duration {
        self.fixed
            .unwrap_or_else(|| Duration::from_millis(rand::random_range(milliseconds)))
    }
    /// How long to look for the next posts at the end of a list before it is scrolled again.
    pub(crate) fn time_for_more(&self) -> Duration {
        self.between(MORE_POSTS)
    }
    /// The list is only read in one go at the normal pace. After a sign or a 429, and with
    /// the gentler setting, every scroll waits like any other action.
    pub(crate) fn reads_in_one_go(&self) -> bool {
        self.factor() <= 1.0
    }
    /// The rest before the next scroll down the list, after this many without one.
    pub(crate) fn list_rest(&self, scrolls: u32) -> Duration {
        if scrolls < SCROLLS_IN_A_ROW {
            Duration::ZERO
        } else {
            self.between(LIST_REST)
        }
    }
    /// The usual time before an action.
    pub(crate) async fn announce(
        &self,
        pipe: Option<&NativePipe>,
        action: Action,
    ) -> Result<Duration> {
        self.announce_for(pipe, action, self.sample(action)).await
    }
    pub(crate) async fn announce_for(
        &self,
        pipe: Option<&NativePipe>,
        action: Action,
        duration: Duration,
    ) -> Result<Duration> {
        if !duration.is_zero()
            && let Some(pipe) = pipe
        {
            pipe.event(
                &format!(
                    "Request pacing: waiting {:.3} seconds before {}.",
                    duration.as_secs_f64(),
                    action.label()
                ),
                false,
            )
            .await?;
            pipe.show_pause(Pause::Step, false, duration).await;
        }
        Ok(duration)
    }
    /// Waits until the server allows this action. A page or a scroll uses the permit up;
    /// the others only wait for the end of a rest.
    pub(crate) async fn permit(&self, action: Action, cancel: &Cancellation) -> Result<Permit> {
        let Some(shared) = &self.shared else {
            return Ok(Permit(None));
        };
        if action.counts() {
            let wants = match action {
                Action::Profile | Action::Scroll => Wanted::List,
                _ => Wanted::Action,
            };
            let until = shared
                .pace
                .permit(wants, shared.gentler, cancel)
                .await
                .map_err(|error| match wants {
                    Wanted::List => error.of_lists(),
                    _ => error,
                })?;
            Ok(Permit(Some(until)))
        } else if action == Action::LoadedPosts {
            // The last scroll may have met a 429 that only the app saw, so ask every time.
            shared.pace.photos_now(shared.gentler, cancel).await?;
            Ok(Permit(None))
        } else {
            shared.pace.photos(shared.gentler, cancel).await?;
            Ok(Permit(None))
        }
    }
    /// Before a list is read whose first so many loads show nothing new.
    pub(crate) async fn list_fits(
        &self,
        loads: i64,
        leaves: super::permits::Leaves,
        cancel: &Cancellation,
    ) -> Result<bool> {
        let Some(shared) = &self.shared else {
            return Ok(true);
        };
        let fits = (shared.pace.list_fits(loads, leaves, shared.gentler, cancel)).await;
        fits.map_err(|error| error.of_lists())
    }
    /// Slides and photos may go on without a question.
    pub(crate) fn at_work(&self) -> bool {
        self.pace().is_none_or(|pace| pace.at_work())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn production_samples_are_bounded_and_not_a_fixed_interval() {
        let pacing = ActionPacing {
            fixed: None,
            shared: None,
        };
        let samples: std::collections::BTreeSet<_> =
            (0..256).map(|_| pacing.time_for_more()).collect();
        assert!(samples.len() > 1);
        assert!(
            samples
                .iter()
                .all(|sample| (Duration::from_secs(1)..=Duration::from_secs(10)).contains(sample))
        );
        assert_eq!(ActionPacing::disabled().time_for_more(), Duration::ZERO);
    }
    fn all_within(pacing: &ActionPacing, action: Action, least: u64, most: u64) -> bool {
        let allowed = Duration::from_secs(least)..=Duration::from_secs(most);
        (0..256).all(|_| allowed.contains(&pacing.sample(action)))
    }
    #[test]
    fn at_the_normal_pace_lists_wait_shortly() {
        let pacing = ActionPacing {
            fixed: None,
            shared: None,
        };
        for action in [Action::Profile, Action::Scroll] {
            assert!(all_within(&pacing, action, 1, 3));
        }
        assert!(pacing.sample(Action::LoadedPosts).is_zero());
    }
    #[cfg(unix)]
    #[test]
    fn a_slowed_pace_waits_longer_in_lists_but_not_between_posts_and_photos() {
        for factor in [1, 2, 4, 8] {
            for gentler in [false, true] {
                let pace = crate::pace::permits::tests::slowed(factor);
                let pacing = ActionPacing::shared(pace, gentler);
                assert!(all_within(&pacing, Action::Navigation, 1, 3));
                assert!(all_within(&pacing, Action::Carousel, 1, 5));
                assert!(pacing.sample(Action::Photo).is_zero());
                if factor > 1 {
                    for action in [Action::Profile, Action::Scroll, Action::LoadedPosts] {
                        assert!(all_within(&pacing, action, 1, 15));
                    }
                }
            }
        }
    }
    #[test]
    fn the_list_rests_shortly_after_some_scrolls() {
        let pacing = ActionPacing {
            fixed: None,
            shared: None,
        };
        assert!(pacing.reads_in_one_go());
        #[cfg(unix)]
        for factor in [2, 4, 8] {
            let slowed = ActionPacing::shared(crate::pace::permits::tests::slowed(factor), false);
            assert!(!slowed.reads_in_one_go());
        }
        assert!((0..SCROLLS_IN_A_ROW).all(|scrolls| pacing.list_rest(scrolls).is_zero()));
        assert!((0..256).all(|_| {
            (Duration::from_secs(1)..=Duration::from_secs(3))
                .contains(&pacing.list_rest(SCROLLS_IN_A_ROW))
        }));
    }
}
