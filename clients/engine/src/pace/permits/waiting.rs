//! Sitting out a wait, or giving the job back when it is too long.
use super::*;

pub(super) fn held(answer: &PaceAnswer, sent: Sent) -> Option<Hold> {
    answer
        .wait
        .as_ref()
        .map(|wait| Hold::left(wait, sent.0.elapsed().as_secs()))
}
pub(super) fn is_stopped(answer: &PaceAnswer) -> bool {
    answer
        .wait
        .as_ref()
        .is_some_and(|wait| wait.reason == WaitReason::Stopped)
}

impl Pace {
    pub(super) async fn sit_out(
        &self,
        answer: &PaceAnswer,
        sent: Sent,
        (wants, gentler): (Wanted, bool),
        cancel: &Cancellation,
    ) -> Result<()> {
        let hold = held(answer, sent).ok_or_else(|| Error::new(Kind::Protocol))?;
        // Only for the scrolls of that list: whatever is asked next says it anew.
        let most = if self.holds_list.load(Ordering::Relaxed) {
            HOLD_LIST_WAIT
        } else {
            KEEP_LIST_WAIT
        };
        let keeps_page = wants == Wanted::List
            && hold.reason == WaitReason::Limit
            && hold.seconds.is_some_and(|seconds| seconds <= most);
        if !hold.keeps_job() && !keeps_page {
            let mut stored = self.stored.lock().await;
            let login = locked(&self.current)
                .clone()
                .ok_or_else(|| Error::new(Kind::Login))?;
            return Err(self.leave(&mut stored, &login, hold)?);
        }
        self.host.tell(News::Rests, &hold.notice(), false).await?;
        let seconds = hold.seconds.unwrap_or(0).max(1);
        self.host.rest(hold.reason, wants, seconds).await;
        let time = seconds as f64;
        #[cfg(all(test, unix))]
        let time = match self.long_waits {
            Some(_) if hold.keeps_job() => 0.0,
            Some(long) => long,
            None => time,
        };
        if !hold.keeps_job() {
            self.stay_on_the_page(time, cancel).await
        } else if wants == Wanted::Action && hold.reason == WaitReason::Limit {
            self.wait_for_the_limit(time, gentler, cancel).await
        } else if wants == Wanted::Action {
            self.wait_before_a_page(time, cancel).await
        } else {
            cancel.wait(time).await
        }
    }
    /// Nothing is half done before a page is opened, so an update need not wait for the rest and
    /// one more post. The server knows the rest, and it goes on after the update.
    async fn wait_before_a_page(&self, seconds: f64, cancel: &Cancellation) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let mut asked = Instant::now();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            cancel.wait(left.min(HEARS_THE_APP).as_secs_f64()).await?;
            if left <= HEARS_THE_APP {
                return Ok(());
            }
            // The app is only heard while it is asked something.
            self.host.facts().await?;
            let server = asked.elapsed() >= LOOK_AGAIN;
            if server {
                asked = Instant::now();
            }
            self.no_update(server, cancel).await?;
        }
    }
    async fn no_update(&self, server: bool, cancel: &Cancellation) -> Result<()> {
        if self.host.updates() {
            return Err(Error::new(Kind::AppUpdate));
        }
        if server {
            tokio::select! {
                () = cancel.cancelled() => cancel.check()?,
                updates = self.server.updates() => if updates {
                    return Err(Error::new(Kind::ServerUpdate));
                },
            }
        }
        Ok(())
    }
    /// The owner may choose another speed meanwhile, which can end a wait for a limit.
    async fn wait_for_the_limit(
        &self,
        seconds: f64,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left <= LOOK_AGAIN {
                return cancel.wait(left.as_secs_f64()).await;
            }
            self.wait_before_a_page(LOOK_AGAIN.as_secs_f64(), cancel)
                .await?;
            self.no_update(true, cancel).await?;
            let (answer, _) = self.ask(Wanted::Nothing, gentler, cancel).await?;
            if answer
                .wait
                .is_none_or(|wait| wait.reason != WaitReason::Limit)
            {
                return Ok(());
            }
        }
    }
    /// Nothing else can happen while a job waits this long, so an update ends the wait and
    /// gives the job back. A 429 that the owner met meanwhile is reported at once.
    async fn stay_on_the_page(&self, seconds: f64, cancel: &Cancellation) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let look = LOOK_AGAIN.as_secs_f64().min(seconds / 8.0);
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_secs_f64();
            if left <= look {
                return cancel.wait(left).await;
            }
            cancel.wait(look).await?;
            self.no_update(true, cancel).await?;
            let seen = self.host.facts().await?.slow_down;
            if seen.is_some_and(|seen| seen.at_ms > now_ms().saturating_sub(SAME_SLOW_DOWN_MS))
                && seen.map(|seen| seen.at_ms) != Some(self.stored.lock().await.slow_down_at_ms)
            {
                return Ok(());
            }
        }
    }
    /// The run ends here. Remember for whom, and what the owner was told.
    pub(super) fn leave(&self, stored: &mut Stored, login: &Current, hold: Hold) -> Result<Error> {
        stored.held = Some(login.mark.clone());
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if hold.reason == WaitReason::Stopped {
            known.stopped_shown = Some(known.round);
        }
        self.save(stored)?;
        Ok(Error::held(hold))
    }
}
