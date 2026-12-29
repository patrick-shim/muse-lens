//! The list of jobs and cancelling them.
use super::*;

pub(super) fn parse_jobs_cursor(cursor: &str) -> HttpResult<JobListCursor> {
    let (created, id) = cursor.split_once('.').ok_or_else(invalid)?;
    let micros: i64 = created.parse().map_err(|_| invalid())?;
    if created != micros.to_string() {
        return Err(invalid());
    }
    let created_at = DateTime::<Utc>::from_timestamp_micros(micros)
        .filter(|timestamp| (1..=9999).contains(&timestamp.year()))
        .ok_or_else(invalid)?;
    let parsed_id = Uuid::parse_str(id).map_err(|_| invalid())?;
    if parsed_id.is_nil() || id != parsed_id.to_string() {
        return Err(invalid());
    }
    Ok(JobListCursor {
        created_at,
        id: parsed_id,
    })
}
pub(super) fn parse_jobs_query(raw: Option<&str>) -> HttpResult<JobListQuery> {
    let raw = raw.unwrap_or_default();
    let bytes = raw.as_bytes();
    if bytes.len() > 512
        || (!raw.is_empty() && raw.split('&').any(|part| !part.contains('=')))
        || bytes.iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && bytes
                    .get(index + 1..index + 3)
                    .is_none_or(|hex| !hex.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(invalid());
    }
    let mut fields = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        if !["view", "profile", "older", "newer"].contains(&key.as_ref())
            || value.bytes().any(|byte| byte.is_ascii_control())
            || fields.insert(key, value).is_some()
        {
            return Err(invalid());
        }
    }
    let view = match fields.get("view").map(|value| value.as_ref()) {
        None | Some("active") => JobListView::Active,
        Some("history") => JobListView::History,
        _ => return Err(invalid()),
    };
    let pinned_username = fields
        .get("profile")
        .filter(|value| !value.trim().is_empty())
        .map(|value| muselens_core::names::profiles::normalize_username(value))
        .transpose()?;
    let position = match (fields.get("older"), fields.get("newer")) {
        (Some(cursor), None) => JobListPosition::Older(parse_jobs_cursor(cursor)?),
        (None, Some(cursor)) => JobListPosition::Newer(parse_jobs_cursor(cursor)?),
        (None, None) => JobListPosition::Newest,
        (Some(_), Some(_)) => return Err(invalid()),
    };
    Ok(JobListQuery {
        view,
        pinned_username,
        position,
    })
}
pub(super) fn jobs_query_string(
    view: JobListView,
    profile: Option<&str>,
    position: JobListPosition,
) -> String {
    let mut encoded = url::form_urlencoded::Serializer::new(String::new());
    if view == JobListView::History {
        encoded.append_pair("view", "history");
    }
    if let Some(profile) = profile {
        encoded.append_pair("profile", profile);
    }
    let cursor = match position {
        JobListPosition::Older(cursor) => Some(("older", cursor)),
        JobListPosition::Newer(cursor) => Some(("newer", cursor)),
        JobListPosition::Newest => None,
    };
    if let Some((name, cursor)) = cursor {
        encoded.append_pair(
            name,
            &format!("{}.{}", cursor.created_at.timestamp_micros(), cursor.id),
        );
    }
    let encoded = encoded.finish();
    if encoded.is_empty() {
        encoded
    } else {
        format!("?{encoded}")
    }
}
pub(super) fn jobs_url(
    view: JobListView,
    profile: Option<&str>,
    position: JobListPosition,
) -> String {
    format!("/jobs{}", jobs_query_string(view, profile, position))
}
pub(super) fn jobs_page_context(selection: &JobListQuery, page: JobListPage) -> Value {
    let profile = selection.pinned_username.as_deref();
    let latest_page = selection.position == JobListPosition::Newest;
    let active = selection.view == JobListView::Active;
    let queue_cleanup_available = active
        && page.jobs.iter().any(|job| {
            job.can_cancel
                && job.queue_cancel_blocker.is_none()
                && matches!(job.state.as_str(), "queued" | "paused")
        });
    json!({
        "title": "Jobs",
        "jobs": page.jobs,
        "all_enabled_schedule": page.all_enabled_schedule,
        "active": active,
        "queue_cleanup_available": queue_cleanup_available,
        "profile_filter": profile,
        "active_url": jobs_url(JobListView::Active, profile, JobListPosition::Newest),
        "history_url": jobs_url(JobListView::History, profile, JobListPosition::Newest),
        "clear_url": jobs_url(selection.view, None, JobListPosition::Newest),
        "first_url": (!latest_page).then(|| jobs_url(selection.view, profile, JobListPosition::Newest)),
        "older_url": page.older.map(|cursor| jobs_url(selection.view, profile, JobListPosition::Older(cursor))),
        "newer_url": page.newer.map(|cursor| jobs_url(selection.view, profile, JobListPosition::Newer(cursor))),
        "query_suffix": jobs_query_string(selection.view, profile, selection.position),
        "refresh_url": jobs_url(selection.view, profile, selection.position),
    })
}
pub(super) async fn jobs(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let query = parse_jobs_query(request.uri().query())?;
    let page = s.jobs.list_jobs(&query).await?;
    render(
        &s,
        "jobs.html",
        jobs_page_context(&query, page),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn job_cancel(
    State(s): State<WebState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let query = parse_jobs_query(request.uri().query())?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.jobs.cancel_job(id, &a.username).await?;
    Ok(Redirect::to(&jobs_url(
        query.view,
        query.pinned_username.as_deref(),
        query.position,
    ))
    .into_response())
}
