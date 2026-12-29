//! What is running and waiting, and the stream that says something changed.
use super::{ApiError, ApiResult, WebV1State, signed_in};
use crate::HttpError;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::sse::{Event as SseEvent, KeepAlive, Sse},
};
use futures_util::{Stream, StreamExt, stream};
use muselens_core::{
    contracts::web::{Event, EventKind, Progress},
    services::web_views::{WatchKind, Watermarks},
};
use std::{collections::VecDeque, convert::Infallible, time::Duration};
use tokio::{sync::OwnedSemaphorePermit, time::Instant};

/// How often the database is asked whether something changed.
const WATCH: Duration = Duration::from_secs(2);
/// A stream ends this long after its session ended, at the latest.
const SESSION_CHECK: Duration = Duration::from_secs(15);

pub(super) async fn progress(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Json<Progress>> {
    signed_in(&s, &headers).await?;
    Ok(Json(s.progress.progress().await?))
}

/// The events between two readings: everything added, removed or different.
fn changes(before: &Watermarks, after: &Watermarks) -> VecDeque<Event> {
    let differs = |(key, mark): (&(WatchKind, String), &String), other: &Watermarks| {
        (other.get(key) != Some(mark)).then(|| key.clone())
    };
    let mut keys: std::collections::BTreeSet<_> = after
        .iter()
        .filter_map(|entry| differs(entry, before))
        .collect();
    keys.extend(
        before
            .keys()
            .filter(|key| !after.contains_key(*key))
            .cloned(),
    );
    keys.into_iter()
        .map(|(kind, id)| Event {
            kind: match kind {
                WatchKind::Profile => EventKind::Profile,
                WatchKind::Progress => EventKind::Progress,
            },
            id,
        })
        .collect()
}

pub(super) type Reading =
    std::sync::Arc<tokio::sync::Mutex<Option<(Instant, std::sync::Arc<Watermarks>)>>>;

/// One database reading serves every stream that asks within the same interval.
async fn reading(state: &WebV1State) -> muselens_core::Result<std::sync::Arc<Watermarks>> {
    let mut last = state.reading.lock().await;
    if let Some((at, marks)) = &*last
        && at.elapsed() < WATCH
    {
        return Ok(marks.clone());
    }
    let marks = std::sync::Arc::new(state.progress.watermarks().await?);
    *last = Some((Instant::now(), marks.clone()));
    Ok(marks)
}

struct Watch {
    state: WebV1State,
    headers: HeaderMap,
    seen: std::sync::Arc<Watermarks>,
    ready: VecDeque<Event>,
    checked: Instant,
    _permit: OwnedSemaphorePermit,
}

/// The next event, or `None` when the stream has to end. The page connects again and
/// then loads everything, so nothing is lost with an ended stream.
async fn next(mut watch: Watch) -> Option<(Result<SseEvent, Infallible>, Watch)> {
    loop {
        if let Some(event) = watch.ready.pop_front() {
            let data = serde_json::to_string(&event).ok()?;
            return Some((Ok(SseEvent::default().data(data)), watch));
        }
        tokio::select! {
            _ = tokio::time::sleep(WATCH) => {}
            _ = watch.state.stop.wait_for(|stopped| *stopped) => return None,
        }
        if watch.checked.elapsed() >= SESSION_CHECK {
            signed_in(&watch.state, &watch.headers).await.ok()?;
            watch.checked = Instant::now();
        }
        let now = reading(&watch.state).await.ok()?;
        watch.ready = changes(&watch.seen, &now);
        watch.seen = now;
    }
}

pub(super) async fn events(
    State(s): State<WebV1State>,
    headers: HeaderMap,
) -> ApiResult<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>> {
    signed_in(&s, &headers).await?;
    let permit = std::sync::Arc::clone(&s.streams)
        .try_acquire_owned()
        .map_err(|_| {
            ApiError::from(HttpError::protocol(
                StatusCode::SERVICE_UNAVAILABLE,
                "too_many_streams",
                "Too many pages are watching at once.",
            ))
        })?;
    let seen = reading(&s).await?;
    let watch = Watch {
        state: s,
        headers,
        seen,
        ready: VecDeque::new(),
        checked: Instant::now(),
        _permit: permit,
    };
    // A compressing proxy holds the response back until something is sent.
    let opening = stream::once(async { Ok(SseEvent::default().comment("open")) });
    let events = opening.chain(stream::unfold(watch, next));
    Ok(Sse::new(events).keep_alive(KeepAlive::default()))
}
