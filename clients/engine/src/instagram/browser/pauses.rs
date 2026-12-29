//! When the app may act, and how long it stays on what it opened.
use super::*;

/// Only operator review and intentional safety pacing extend readiness.
/// Requests, observations and ordinary work still consume their original budget.
pub(super) struct DwellDeadline {
    pub(super) end: Instant,
    pacing_mark: Duration,
}
/// A page that Instagram has not answered yet.
#[derive(Clone, Copy)]
pub(super) struct Load {
    pub(super) started: Instant,
    /// The pauses before it, which are not Instagram's time.
    pub(super) pauses: Duration,
    /// Has its own HTTP answer, unlike a page that the open one shows by itself.
    pub(super) document: bool,
}
/// How a page came, for the shared pace.
pub(super) enum Loaded {
    Ready(Instant),
    Blank,
    /// Not ready in time.
    Late,
    /// Seen only after the app's own wait, so its time says nothing.
    Unmeasured,
}

impl Browser {
    pub(super) fn pacing_elapsed(&self) -> Duration {
        Duration::from_nanos(self.pacing_nanoseconds.load(Ordering::Relaxed))
    }
    pub(super) fn budget_pauses(&self) -> Duration {
        self.pacing_elapsed()
    }
    /// The time before an action, and then its permit. All of it is outside the budgets
    /// of the browser work.
    pub(super) async fn action_pause(&self, action: Action) -> Result<Duration> {
        self.cancellation.check()?;
        let duration = self
            .settings
            .action_pacing
            .announce(Some(&self.pipe), action)
            .await?;
        self.pause_for(action, duration).await
    }
    pub(super) async fn pause_for(&self, action: Action, duration: Duration) -> Result<Duration> {
        if duration.is_zero() && self.settings.action_pacing.pace().is_none() {
            return Ok(Duration::ZERO);
        }
        self.paused(async {
            if !duration.is_zero() {
                self.wait(duration.as_secs_f64()).await?;
            }
            self.ask(action).await
        })
        .await
    }
    pub(super) async fn paused(&self, work: impl Future<Output = Result<()>>) -> Result<Duration> {
        let started = Instant::now();
        let result = work.await;
        let elapsed = started.elapsed();
        let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        let _ =
            self.pacing_nanoseconds
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    Some(value.saturating_add(nanos))
                });
        result?;
        Ok(elapsed)
    }
    pub(super) async fn ask(&self, action: Action) -> Result<()> {
        let permit = self
            .settings
            .action_pacing
            .permit(action, &self.cancellation)
            .await?;
        if let Ok(mut current) = self.permit.lock() {
            *current = Some((action, permit));
        }
        Ok(())
    }
    pub(super) fn permitted(&self, action: Action) -> bool {
        match action {
            Action::Navigation | Action::Profile | Action::Scroll => {
                self.permit.lock().is_ok_and(|current| {
                    current.is_some_and(|(kind, permit)| kind == action && permit.valid())
                })
            }
            Action::Carousel | Action::LoadedPosts | Action::Photo => {
                self.settings.action_pacing.at_work()
            }
        }
    }
    /// The last thing before an action. A permit that was used or is over is asked for
    /// again, so no action starts without one.
    pub(super) async fn admit(&self, action: Action) -> Result<()> {
        if self.settings.action_pacing.pace().is_some() {
            while !self.permitted(action) {
                self.paused(self.ask(action)).await?;
            }
        }
        if let Ok(mut current) = self.permit.lock() {
            *current = None;
        }
        #[cfg(all(test, unix))]
        if action == Action::LoadedPosts {
            crate::pace::permits::tests::lend();
        }
        Ok(())
    }
    pub(super) fn begin_load(&self, document: bool) {
        if let Ok(mut load) = self.load.lock() {
            *load = Some(Load {
                started: Instant::now(),
                pauses: self.budget_pauses(),
                document,
            });
        }
    }
    pub(super) fn take_load(&self) -> Option<Load> {
        self.load.lock().ok()?.take()
    }
    /// Tell the shared pace how quickly Instagram answered. A page without any answer is a
    /// lost network and no sign.
    pub(super) async fn finish_load(&self, loaded: Loaded) {
        let (Some(load), Some(pace)) = (self.take_load(), self.settings.action_pacing.pace())
        else {
            return;
        };
        let end = match loaded {
            Loaded::Ready(end) => end,
            _ => Instant::now(),
        };
        let time = end
            .saturating_duration_since(load.started)
            .saturating_sub(self.budget_pauses().saturating_sub(load.pauses));
        let answer = if load.document {
            let status = self
                .evaluate(scripts::DOCUMENT_STATUS)
                .await
                .ok()
                .and_then(|status| status.parse::<u16>().ok())
                .unwrap_or(0);
            match (loaded, status) {
                // A post that is gone is no sign, and a 429 has its own message.
                (_, 404 | 410 | 429) => return,
                (_, 400..) => None,
                (Loaded::Unmeasured, _) => return,
                (Loaded::Ready(_), _) => Some(time),
                (_, 0) => return,
                (Loaded::Blank, _) => None,
                (Loaded::Late, _) => Some(time),
            }
        } else if matches!(loaded, Loaded::Ready(_)) {
            Some(time)
        } else {
            return;
        };
        pace.page_answered(answer).await;
    }
    pub(super) fn dwell_deadline(&self, base: f64) -> DwellDeadline {
        DwellDeadline {
            end: Instant::now() + self.dwell_duration(base),
            pacing_mark: self.pacing_elapsed(),
        }
    }
    pub async fn wait(&self, seconds: f64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        loop {
            self.cancellation.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(Duration::from_millis(250))).await;
        }
    }
    pub async fn dwell(&self, base: f64) -> Result<()> {
        self.wait(self.dwell_duration(base).as_secs_f64()).await
    }
    /// The rest after a post, when the pace has one.
    pub async fn rest_after_post(&self) -> Result<()> {
        if self.settings.action_pacing.rests_after_a_post() {
            self.dwell(self.settings.post_delay).await?;
        }
        Ok(())
    }
    fn dwell_duration(&self, base: f64) -> Duration {
        let variation = if self.settings.rhythm == "steady" {
            0.0
        } else {
            (rand::random::<f64>() * 2.0 - 1.0) * self.settings.variation
        };
        let pacing = &self.settings.action_pacing;
        let slower = if pacing.pace().is_some() {
            pacing.factor()
        } else {
            1.0 / self.settings.speed
        };
        Duration::from_secs_f64((base * slower * (1.0 + variation)).max(0.0))
    }
    pub(super) async fn remaining_dwell(&self, deadline: DwellDeadline) -> Result<()> {
        let end = deadline.end + self.pacing_elapsed().saturating_sub(deadline.pacing_mark);
        self.wait(end.saturating_duration_since(Instant::now()).as_secs_f64())
            .await
    }
}
