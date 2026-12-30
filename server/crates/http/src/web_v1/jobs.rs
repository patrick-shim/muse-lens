//! The jobs of the collection, for the command of the owner: which there are, and ending them.
use super::{ApiResult, OperatorState, cleanup::asked, signed_in};
use axum::{
    Json,
    extract::{Path, RawQuery, Request, State},
    http::HeaderMap,
};
use chrono::{DateTime, Datelike, Utc};
use muselens_core::{
    Error, Result,
    names::profiles::normalize_username,
    services::control::{
        AllEnabledSchedule, JobListCursor, JobListItem, JobListPosition, JobListQuery, JobListView,
        QueueCancelTarget,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

const LONGEST_QUERY: usize = 512;

/// `GET /web/v1/jobs?view=history&profile=&older=`.
#[derive(Serialize)]
pub(super) struct JobPage {
    jobs: Vec<JobListItem>,
    /// Which profiles the last collection of all of them left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    all_enabled_schedule: Option<AllEnabledSchedule>,
    /// Asks for the page after this one.
    older: Option<String>,
}
/// `POST /web/v1/jobs/{job_id}/cancel`: a computer works on it and is told to end it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CancelJob {
    request_id: Uuid,
}
/// `POST /web/v1/jobs/cancel`: jobs that wait, as the owner saw them. All of them end, or none.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CancelWaiting {
    request_id: Uuid,
    jobs: Vec<QueueCancelTarget>,
}
#[derive(Serialize)]
pub(super) struct Cancelled {
    cancelled: usize,
}

fn invalid() -> Error {
    Error::invalid("Request validation failed.")
}
fn cursor(text: &str) -> Result<JobListCursor> {
    let (created, id) = text.split_once('.').ok_or_else(invalid)?;
    let micros: i64 = created.parse().map_err(|_| invalid())?;
    let created_at = DateTime::<Utc>::from_timestamp_micros(micros)
        .filter(|time| created == micros.to_string() && (1..=9999).contains(&time.year()))
        .ok_or_else(invalid)?;
    let parsed = Uuid::parse_str(id).map_err(|_| invalid())?;
    if parsed.is_nil() || id != parsed.to_string() {
        return Err(invalid());
    }
    Ok(JobListCursor {
        created_at,
        id: parsed,
    })
}
fn written(cursor: JobListCursor) -> String {
    format!("{}.{}", cursor.created_at.timestamp_micros(), cursor.id)
}
pub(super) fn question(query: Option<&str>) -> Result<JobListQuery> {
    let query = query.unwrap_or_default();
    if query.len() > LONGEST_QUERY {
        return Err(invalid());
    }
    let mut fields = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if !["view", "profile", "older"].contains(&key.as_ref())
            || fields.insert(key, value).is_some()
        {
            return Err(invalid());
        }
    }
    let field = |name: &str| fields.get(name).map(AsRef::as_ref);
    Ok(JobListQuery {
        view: match field("view") {
            None => JobListView::Active,
            Some("history") => JobListView::History,
            _ => return Err(invalid()),
        },
        pinned_username: field("profile").map(normalize_username).transpose()?,
        position: match field("older") {
            Some(older) => JobListPosition::Older(cursor(older)?),
            None => JobListPosition::Newest,
        },
    })
}

pub(super) async fn list(
    State(s): State<OperatorState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<JobPage>> {
    signed_in(&s.page, &headers).await?;
    let page = s.jobs.list_jobs(&question(query.as_deref())?).await?;
    Ok(Json(JobPage {
        jobs: page.jobs,
        all_enabled_schedule: page.all_enabled_schedule,
        older: page.older.map(written),
    }))
}
pub(super) async fn cancel(
    State(s): State<OperatorState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> ApiResult<Json<Cancelled>> {
    let (who, _) = asked(&s.page, request, |input: &CancelJob| input.request_id).await?;
    s.jobs.cancel_job(id, &who).await?;
    Ok(Json(Cancelled { cancelled: 1 }))
}
pub(super) async fn cancel_waiting(
    State(s): State<OperatorState>,
    request: Request,
) -> ApiResult<Json<Cancelled>> {
    let (who, input) = asked(&s.page, request, |input: &CancelWaiting| input.request_id).await?;
    let cancelled = s.jobs.cancel_queue_jobs(&input.jobs, &who).await?;
    Ok(Json(Cancelled { cancelled }))
}
