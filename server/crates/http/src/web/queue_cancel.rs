//! Cancelling many waiting jobs: first a list to confirm, then exactly that list.
use super::*;

pub(super) fn queue_cancel_query(raw: Option<&str>) -> HttpResult<JobListQuery> {
    let query = parse_jobs_query(raw)?;
    if query.view != JobListView::Active {
        return Err(invalid());
    }
    Ok(query)
}
pub(super) fn queue_cancel_review_fields(bytes: &[u8]) -> HttpResult<(Form, Vec<Uuid>)> {
    let mut csrf = BTreeMap::new();
    let mut selection = Vec::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        match key.as_ref() {
            "csrf_token" => {
                if csrf.insert(key.into_owned(), value.into_owned()).is_some() {
                    return Err(invalid());
                }
            }
            "job_id" if selection.len() < MAX_QUEUE_CANCEL_JOBS => {
                let id = Uuid::parse_str(&value).map_err(|_| invalid())?;
                if value.as_ref() != id.to_string() {
                    return Err(invalid());
                }
                selection.push(id);
            }
            _ => return Err(invalid()),
        }
    }
    validate_queue_cancel_job_ids(&selection)?;
    Ok((Form(csrf), selection))
}
fn queue_cancel_review_proof(
    s: &WebState,
    admin: &Admin,
    query_suffix: &str,
    selection_json: &str,
) -> HttpResult<String> {
    s.sign_in.shown(
        admin,
        b"admin-queue-cancel-review-v1",
        &[query_suffix, selection_json],
    )
}
fn validate_queue_cancel_preview(
    ids: &[Uuid],
    query: &JobListQuery,
    preview: &[QueueCancelPreview],
) -> HttpResult<()> {
    let expected: BTreeSet<_> = ids.iter().copied().collect();
    let actual: BTreeSet<_> = preview.iter().map(|job| job.target.job_id).collect();
    if preview.len() != expected.len() || actual != expected {
        return Err(Error::internal("The queue cancellation review is inconsistent.").into());
    }
    if let Some(profile) = &query.pinned_username
        && preview
            .iter()
            .any(|job| job.pinned_username.as_ref() != Some(profile))
    {
        return Err(Error::conflict("Select jobs that match the current profile filter.").into());
    }
    Ok(())
}
fn queue_cancel_result(
    s: &WebState,
    admin: &Admin,
    query: &JobListQuery,
    cancelled: Option<usize>,
) -> HttpResult<Response> {
    let return_url = jobs_url(query.view, query.pinned_username.as_deref(), query.position);
    render(
        s,
        "queue_cancel.html",
        json!({
            "title": if cancelled.is_some() { "Queue updated" } else { "Queue cleanup blocked" },
            "cancelled": cancelled,
            "blocked": cancelled.is_none(),
            "return_url": return_url,
        }),
        Some(admin),
        if cancelled.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        },
    )
}
pub(super) async fn queue_cancel_confirmation(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let admin = admin(&s, &h).await?;
    let query = queue_cancel_query(request.uri().query())?;
    let bytes = form_body(request, s.max_json_bytes.min(4_096)).await?;
    let (fields, ids) = queue_cancel_review_fields(&bytes)?;
    origin_bound_csrf(&s, &admin, &h, &fields)?;
    let preview = match s.jobs.preview_queue_cancel(&ids).await {
        Ok(preview) => preview,
        Err(error) if matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound) => {
            return queue_cancel_result(&s, &admin, &query, None);
        }
        Err(error) => return Err(error.into()),
    };
    validate_queue_cancel_preview(&ids, &query, &preview)?;
    let selection: Vec<_> = preview.iter().map(|job| &job.target).collect();
    let selection_json = serde_json::to_string(&selection)
        .map_err(|_| Error::internal("The queue cancellation review could not be encoded."))?;
    let suffix = jobs_query_string(query.view, query.pinned_username.as_deref(), query.position);
    let review_proof = queue_cancel_review_proof(&s, &admin, &suffix, &selection_json)?;
    render(
        &s,
        "queue_cancel.html",
        json!({
            "title": "Review queue cancellation",
            "jobs": preview,
            "count": selection.len(),
            "selection_json": selection_json,
            "review_proof": review_proof,
            "return_url": format!("/jobs{suffix}"),
            "query_suffix": suffix,
        }),
        Some(&admin),
        StatusCode::OK,
    )
}
pub(super) async fn queue_cancel(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let admin = admin(&s, &h).await?;
    let query = queue_cancel_query(request.uri().query())?;
    let fields = form(
        request,
        s.max_json_bytes.min(16_384),
        &["csrf_token", "selection_json", "review_proof", "confirm"],
    )
    .await?;
    origin_bound_csrf(&s, &admin, &h, &fields)?;
    if fields.required("confirm", 32)? != "cancel_queued_jobs" {
        return Err(invalid());
    }
    let selection_json = fields.required("selection_json", 12_000)?;
    let proof = fields.required("review_proof", 64)?;
    let suffix = jobs_query_string(query.view, query.pinned_username.as_deref(), query.position);
    let expected = queue_cancel_review_proof(&s, &admin, &suffix, selection_json)?;
    if !security::constant_time_text(proof, &expected) {
        return Err(forbidden());
    }
    let selection: Vec<QueueCancelTarget> =
        serde_json::from_str(selection_json).map_err(|_| invalid())?;
    let cancelled = match s.jobs.cancel_queue_jobs(&selection, &admin.username).await {
        Ok(cancelled) => cancelled,
        Err(error) if matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound) => {
            return queue_cancel_result(&s, &admin, &query, None);
        }
        Err(error) => return Err(error.into()),
    };
    if cancelled != selection.len() {
        return Err(Error::internal("The queue cancellation result is inconsistent.").into());
    }
    queue_cancel_result(&s, &admin, &query, Some(cancelled))
}
