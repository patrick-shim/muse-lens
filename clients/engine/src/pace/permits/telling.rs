//! Telling the server what was seen here, also what could not be told at once.
use super::*;

/// The server names only the longest wait. When a 429 ended the work, it stays the reason,
/// also if a limit lasts longer.
pub(super) fn after_slow_down(mut answer: PaceAnswer) -> PaceAnswer {
    if let Some(wait) = &mut answer.wait
        && wait.reason != WaitReason::Stopped
    {
        wait.reason = WaitReason::SlowDown;
    }
    answer
}

impl Pace {
    pub(super) fn note_slow_down(
        &self,
        stored: &mut Stored,
        login: &Current,
        at_ms: u64,
        retry_after: Option<u64>,
    ) {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        // With an old round the server would take it for one that it knows.
        let recent = at_ms <= known.answered_at_ms.saturating_add(SAME_SLOW_DOWN_MS);
        let (round, progress) = (recent.then_some(known.round), known.progress);
        let waiting = known.slow_down.get_or_insert_with(|| SlowDown {
            key: Uuid::new_v4(),
            round,
            retry_after_at_ms: None,
            progress,
        });
        waiting.retry_after_at_ms = waiting.retry_after_at_ms.max(retry_after);
        known.progress = false;
        locked(&self.live).rest = None;
    }
    /// The same 429 again, but now Instagram named a later time. Its old round tells the
    /// server that only the wait is new.
    pub(super) fn note_longer_wait(
        &self,
        stored: &mut Stored,
        login: &Current,
        retry_after: Option<u64>,
    ) {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        if let Some(waiting) = &mut known.slow_down {
            waiting.retry_after_at_ms = waiting.retry_after_at_ms.max(retry_after);
        } else if let (Some((round, told)), Some(asked)) = (known.told, retry_after)
            && asked > told
        {
            known.slow_down = Some(SlowDown {
                key: Uuid::new_v4(),
                round: Some(round),
                retry_after_at_ms: Some(asked),
                progress: false,
            });
        }
    }
    /// Tell the server about a 429 that it does not know.
    pub(super) async fn deliver(
        &self,
        stored: &mut Stored,
        login: &Current,
        cancel: &Cancellation,
    ) -> Result<Option<(PaceAnswer, Sent)>> {
        let waiting = stored
            .logins
            .get(&login.mark)
            .and_then(|known| known.slow_down.clone());
        let Some(waiting) = waiting else {
            return Ok(None);
        };
        let round = match waiting.round {
            Some(round) => round,
            None => {
                let (answer, _) = self
                    .report(stored, login, Wanted::Nothing, false, cancel)
                    .await?;
                answer.round
            }
        };
        if let Some(known) = stored.logins.get_mut(&login.mark)
            && let Some(waiting) = &mut known.slow_down
        {
            waiting.round = Some(round);
        }
        self.save(stored)?;
        let (answer, sent) = self
            .send(PATIENCE, cancel, || {
                // What is left of it when this message goes out.
                let left = waiting
                    .retry_after_at_ms
                    .map(|at| (at.saturating_sub(now_ms()).div_ceil(1000)).min(LONGEST_RETRY_AFTER))
                    .filter(|seconds| *seconds > 0);
                self.server.slow_down(
                    waiting.key,
                    PaceSlowDownRequest {
                        login: login.number.clone(),
                        round,
                        retry_after_seconds: left.map(|seconds| seconds as i64),
                        progress: waiting.progress,
                    },
                )
            })
            .await?;
        if let Some(known) = stored.logins.get_mut(&login.mark) {
            known.slow_down = None;
            known.told = Some((round, waiting.retry_after_at_ms.unwrap_or(0)));
        }
        self.learn(stored, login, &answer, sent)?;
        Ok(Some((answer, sent)))
    }
    pub(super) async fn report(
        &self,
        stored: &mut Stored,
        login: &Current,
        wants: Wanted,
        gentler: bool,
        cancel: &Cancellation,
    ) -> Result<(PaceAnswer, Sent)> {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        let by_hand = known.by_hand.min(MOST_BY_HAND);
        let requests = known.requests.min(MOST_REQUESTS);
        let mut request = PaceAskRequest {
            login: login.number.clone(),
            wants,
            gentler,
            by_hand: by_hand as i64,
            requests: requests as i64,
            sign_since_change: known.sign,
            progress_since_round: known.progress.then_some(known.round),
        };
        let key = Uuid::new_v4();
        if wants == Wanted::List && self.without_lists.load(Ordering::Relaxed) {
            request.wants = Wanted::Action;
        }
        let mut result = self
            .send(PATIENCE, cancel, || self.server.ask(key, request.clone()))
            .await;
        if request.wants == Wanted::List
            && result
                .as_ref()
                .is_err_and(|error| error.status == Some(422))
        {
            // A server up to 0.00.14 counts a scroll like a page.
            request.wants = Wanted::Action;
            let key = Uuid::new_v4();
            result = self
                .send(PATIENCE, cancel, || self.server.ask(key, request.clone()))
                .await;
            self.without_lists.store(result.is_ok(), Ordering::Relaxed);
        }
        let (answer, sent) = result?;
        let known = stored.logins.entry(login.mark.clone()).or_default();
        known.by_hand -= by_hand;
        known.requests -= requests;
        known.sign = None;
        known.progress = false;
        if answer.granted {
            stored.held = None;
        }
        self.learn(stored, login, &answer, sent)?;
        Ok((answer, sent))
    }
    pub(super) fn learn(
        &self,
        stored: &mut Stored,
        login: &Current,
        answer: &PaceAnswer,
        sent: Sent,
    ) -> Result<()> {
        let known = stored.logins.entry(login.mark.clone()).or_default();
        known.round = answer.round;
        known.change = answer.change;
        known.answered_at_ms = now_ms();
        {
            let mut live = locked(&self.live);
            live.factor = answer.factor;
            // A question that was not granted allows nothing, so it ends no rest either.
            if let Some(seconds) = answer.rest_in_seconds.filter(|_| answer.granted) {
                live.rest = Some(Until::since(sent, seconds));
            } else if answer
                .wait
                .as_ref()
                .is_some_and(|wait| wait.reason != WaitReason::Limit)
            {
                live.rest = None;
            }
        }
        self.save(stored)
    }
}
