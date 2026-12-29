//! The calls about collecting: a job, its posts, what was found in them.
use super::*;

pub(super) async fn claim(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: ClaimRequest = body(request, s.max_json_bytes).await?;
    Updates::understands(&p.capabilities, Contract::SERVER)?;
    s.updates.admit_job(&p.capabilities).await?;
    match s.jobs.claim_job(&a, &p, k).await? {
        ClaimOutcome::NoWork => Ok(StatusCode::NO_CONTENT.into_response()),
        ClaimOutcome::Fresh(value) => Ok(said(*value)),
        ClaimOutcome::Replayed(value) => replayed::<ClaimResponse>(value),
    }
}
pub(super) async fn processing_upgrade(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: ProcessingUpgradeRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.upgrade_processing(id, &a, &p, k).await?)
}
pub(super) async fn discover(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: DiscoveryRequest = body(request, s.max_json_bytes).await?;
    response(s.discovery.discover_posts(id, a.id, k, &p).await?)
}
pub(super) async fn inspect(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostInspectionRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.inspect_post(id, a.id, k, &code, &p).await?)
}
pub(super) async fn resume(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostResumeRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.resume_post(id, a.id, k, &code, &p).await?)
}
pub(super) async fn skip(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostSkipRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.skip_post(id, a.id, k, &code, &p).await?)
}
pub(super) async fn defer(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostDeferRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.defer_post(id, a.id, k, &code, &p).await?)
}
pub(super) async fn seal(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostSealRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.seal_post(id, a.id, k, &code, &p).await?)
}
pub(super) async fn preflight(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: AssetPreflightRequest = body(request, s.max_json_bytes).await?;
    let descriptor: AssetDescriptor =
        serde_json::from_value(p.descriptor).map_err(|_| invalid("descriptor"))?;
    let identity: ByteIdentity =
        serde_json::from_value(p.byte_identity).map_err(|_| invalid("byte_identity"))?;
    let context = LeaseContext {
        job_id: id,
        agent_id: a.id,
        run_id: p.run_id,
        lease_token: p.lease_token,
        fence_generation: p.fence_generation,
    };
    receipt_response(
        s.receipts
            .preflight(&context, k, &descriptor, &identity)
            .await?,
    )
}
pub(super) async fn analysis(
    State(s): State<ApiState>,
    Path((id, asset)): Path<(Uuid, i64)>,
    request: Request,
) -> HttpResult<Response> {
    if asset < 1 {
        return Err(HttpError::protocol(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_asset_identity",
            "Asset identity must be positive.",
        ));
    }
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: AssetAnalysisRequest = body(request, s.max_json_bytes).await?;
    let report: ProcessingReport =
        serde_json::from_value(p.report).map_err(|_| invalid("report"))?;
    let context = LeaseContext {
        job_id: id,
        agent_id: a.id,
        run_id: p.run_id,
        lease_token: p.lease_token,
        fence_generation: p.fence_generation,
    };
    receipt_response(
        s.receipts
            .submit_analysis(&context, k, asset, p.receipt_id, &report)
            .await?,
    )
}
pub(super) async fn heartbeat(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobHeartbeatRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.heartbeat_job(id, a.id, &p, k).await?)
}
pub(super) async fn worklist(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    if request.headers().contains_key("idempotency-key") {
        return Err(HttpError::protocol(
            StatusCode::BAD_REQUEST,
            "unexpected_idempotency_key",
            "Worklist is read-only and does not accept Idempotency-Key.",
        ));
    }
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    let p: JobWorklistRequest = body(request, s.max_json_bytes).await?;
    Ok(said(s.jobs.job_worklist(id, a.id, &p).await?))
}
pub(super) async fn job_status(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(said(s.jobs.job_status(id, a.id).await?))
}
pub(super) async fn complete(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobCompleteRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.complete_job(id, a.id, &p, k).await?)
}
pub(super) async fn fail(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobFailRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.fail_job(id, a.id, &p, k).await?)
}
pub(super) async fn release(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobReleaseRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.release_job(id, a.id, &p, k).await?)
}
pub(super) async fn events(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: EventBatchRequest = body(request, s.max_json_bytes).await?;
    if p.request_id != k {
        return Err(HttpError::protocol(
            StatusCode::CONFLICT,
            "idempotency_mismatch",
            "Idempotency-Key must match request_id.",
        ));
    }
    response(s.jobs.ingest_events(id, a.id, &p).await?)
}
