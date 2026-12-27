//! The time between two actions on Instagram, and the permit of the shared pace for each.
use crate::{
    error::Result,
    lease::Cancellation,
    pace::{Pace, Until},
    pipe::NativePipe,
    shown::Pause,
};
use std::{sync::Arc, time::Duration};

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
    Carousel,
    Scroll,
    Photo,
}
impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Navigation => "navigation",
            Self::Carousel => "carousel advance",
            Self::Scroll => "grid scroll",
            Self::Photo => "photo request",
        }
    }
    /// A page or a scroll for more. Slides and photos belong to a page that is open.
    fn counts(self) -> bool {
        matches!(self, Self::Navigation | Self::Scroll)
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
            ..Self::asking(crate::pace::tests::generous())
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
    /// Multiplies every wait of the app. The server's factor includes the gentler setting.
    pub(crate) fn factor(&self) -> f64 {
        self.pace().map_or(1.0, |pace| pace.factor())
    }
    pub(crate) fn pace(&self) -> Option<&Arc<Pace>> {
        self.shared.as_ref().map(|shared| &shared.pace)
    }
    fn sample(&self) -> Duration {
        self.fixed
            .unwrap_or_else(|| Duration::from_millis(rand::random_range(1000..=10_000)))
            .mul_f64(self.factor())
    }
    pub(crate) async fn announce(
        &self,
        pipe: Option<&NativePipe>,
        action: Action,
    ) -> Result<Duration> {
        let duration = self.sample();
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
            pipe.show_pause(Pause::Step, duration).await;
        }
        Ok(duration)
    }
    /// Waits until the server allows this action. A page or a scroll uses the permit up;
    /// slides and photos only wait for the end of a rest.
    pub(crate) async fn permit(&self, action: Action, cancel: &Cancellation) -> Result<Permit> {
        let Some(shared) = &self.shared else {
            return Ok(Permit(None));
        };
        if action.counts() {
            let until = shared.pace.permit(shared.gentler, cancel).await?;
            Ok(Permit(Some(until)))
        } else {
            shared.pace.photos(shared.gentler, cancel).await?;
            Ok(Permit(None))
        }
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
        let samples: std::collections::BTreeSet<_> = (0..256).map(|_| pacing.sample()).collect();
        assert!(samples.len() > 1);
        assert!(
            samples
                .iter()
                .all(|sample| (Duration::from_secs(1)..=Duration::from_secs(10)).contains(sample))
        );
        assert_eq!(ActionPacing::disabled().sample(), Duration::ZERO);
    }
}
