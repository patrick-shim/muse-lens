//! What the apps say arrives here and goes on to the log of this server. Nothing of it is kept.
use super::*;
use axum::http::header::RETRY_AFTER;
use muselens_core::{
    contracts::logs::{LogBatch, LogLine, LogValue, LogsTaken},
    services::control::LogNaming,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct LogsState {
    agents: Arc<dyn Agents>,
    names: Arc<dyn LogNaming>,
    limit: Arc<Limit>,
    /// What is taken here is known to arrive in the central log.
    arrives: bool,
}
impl LogsState {
    pub fn new(agents: Arc<dyn Agents>, names: Arc<dyn LogNaming>, arrives: bool) -> Self {
        Self {
            agents,
            names,
            limit: Arc::default(),
            arrives,
        }
    }
}
pub fn logs_router(state: LogsState) -> Router {
    Router::new()
        .route("/api/v1/logs", post(take))
        .with_state(state)
}
/// Longest batch and longest line.
const BATCH: usize = 256 * 1024;
const WINDOW: Duration = Duration::from_secs(60);
const IN_A_WINDOW: u32 = 90;
/// The journal of a host leaves out what is more than 10,000 lines in 30 seconds. After a server
/// was away, the apps have more than that. They keep what they may not send yet.
const JOURNAL: Duration = Duration::from_secs(30);
const LINES: usize = 8_000;

/// An app sends once a second at most, so only one that does something wrong is held back.
#[derive(Default)]
struct Limit {
    computers: Mutex<HashMap<Uuid, (Instant, u32)>>,
    lines: Mutex<Option<(Instant, usize)>>,
}
impl Limit {
    /// How long lines have to wait before the journal takes that many more, from whomever.
    fn full(&self, more: usize, now: Instant) -> Option<Duration> {
        let mut lines = self
            .lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (since, taken) = lines
            .filter(|(since, _)| now.duration_since(*since) < JOURNAL)
            .unwrap_or((now, 0));
        if taken > 0 && taken + more > LINES {
            return Some(JOURNAL.saturating_sub(now.duration_since(since)));
        }
        *lines = Some((since, taken + more));
        None
    }
    /// How long this computer has to wait before it may send again.
    fn wait(&self, computer: Uuid, now: Instant) -> Option<Duration> {
        let mut asked = self
            .computers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        asked.retain(|_, (since, _)| now.duration_since(*since) < WINDOW);
        let (since, times) = asked.entry(computer).or_insert((now, 0));
        *times = times.saturating_add(1);
        (*times > IN_A_WINDOW).then(|| WINDOW.saturating_sub(now.duration_since(*since)))
    }
}

async fn take(State(s): State<LogsState>, request: Request) -> HttpResult<Response> {
    let headers = request.headers();
    let computer = authenticated(
        s.agents.as_ref(),
        headers,
        None,
        AuthenticationMode::ReadOnly,
    )
    .await?;
    if let Some(wait) = s.limit.wait(computer.id, Instant::now()) {
        return Ok(later(StatusCode::TOO_MANY_REQUESTS, wait));
    }
    let bytes = whole(request, BATCH).await?;
    let batch: LogBatch<Value> = LogBatch::decode(&bytes)
        .map_err(|error| HttpError::protocol(StatusCode::BAD_REQUEST, error.code, error.message))?;
    let sent = batch.lines.len();
    if let Some(wait) = s.limit.full(sent, Instant::now()) {
        return Ok(later(StatusCode::TOO_MANY_REQUESTS, wait));
    }
    let lines: Vec<LogLine> = batch.lines.into_iter().filter_map(line).collect();
    let taken = LogsTaken {
        accepted: lines.len() as u64,
        refused: (sent - lines.len()) as u64,
        arrives: s.arrives,
    };
    let posts: Vec<(String, String)> = lines
        .iter()
        .filter_map(post_of)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let photos: Vec<i64> = lines
        .iter()
        .filter_map(LogLine::photo_without_job)
        .collect();
    let names = s.names.log_names(&posts, &photos).await?;
    let written = tokio::task::spawn_blocking(move || {
        let sender = muselens_logs::Sender::new(computer.id, chrono::Utc::now(), &names);
        muselens_logs::forward(lines.iter().map(|line| sender.line(line)).collect())
    })
    .await
    .map_err(|_| Error::internal("The log lines could not be written."))?;
    if !written {
        return Ok(later(StatusCode::SERVICE_UNAVAILABLE, WINDOW));
    }
    if batch.dropped > 0 || taken.refused > 0 {
        tracing::warn!(event="app_lines_lost",computer_id=%computer.id,lines=batch.dropped,refused=taken.refused,"A computer could not keep all of its lines, or sent wrong ones");
    }
    Ok(Json(taken).into_response())
}
fn line(sent: Value) -> Option<LogLine> {
    if sent.to_string().len() > muselens_logs::LINE_BYTES {
        return None;
    }
    let line: LogLine = serde_json::from_value(sent).ok()?;
    line.validate().is_ok().then_some(line)
}
fn post_of(line: &LogLine) -> Option<(String, String)> {
    let text = |name: &str| match line.fields.get(name)? {
        // The database cannot be asked for a text with this letter.
        LogValue::Text(text) if !text.contains('\0') => Some(text.clone()),
        _ => None,
    };
    text("profile").zip(text("shortcode"))
}
fn later(status: StatusCode, wait: Duration) -> Response {
    let answer = json!({"code":"later","message":"Send these lines again later."});
    let seconds = wait.as_secs().max(1).to_string();
    (status, [(RETRY_AFTER, seconds)], Json(answer)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_that_never_stops_waits_and_the_others_do_not() {
        let (limit, now) = (Limit::default(), Instant::now());
        let (busy, other) = (Uuid::new_v4(), Uuid::new_v4());
        for _ in 0..IN_A_WINDOW {
            assert_eq!(limit.wait(busy, now), None);
        }
        let soon = now + Duration::from_secs(20);
        assert_eq!(limit.wait(busy, soon), Some(Duration::from_secs(40)));
        assert_eq!(limit.wait(other, soon), None);
        assert_eq!(limit.wait(busy, now + WINDOW), None);
    }

    #[test]
    fn all_computers_together_send_no_more_than_the_journal_takes() {
        let (limit, now) = (Limit::default(), Instant::now());
        for _ in 0..LINES / 1_000 {
            assert_eq!(limit.full(1_000, now), None);
        }
        let soon = now + Duration::from_secs(10);
        assert_eq!(limit.full(1, soon), Some(Duration::from_secs(20)));
        assert_eq!(limit.full(1_000, now + JOURNAL), None);
    }
}
