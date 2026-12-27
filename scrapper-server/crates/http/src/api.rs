//! Versioned client routes. Transport parsing, authentication and response mapping only.
use crate::{HttpError, HttpResult, updates::Updates};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, RawQuery, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use bytes::Bytes;
use futures_util::StreamExt;
use scrapper_core::{
    Error,
    contracts::{Validate, agents::*, discovery::*, jobs::*, media::*, pace::*},
    control::*,
    media::{AssetDescriptor, ByteIdentity, ProcessingReport},
    processing::LeaseContext,
    security,
};
use scrapper_media::storage::{StagingStore, UploadPreparation};
use serde::Serialize;
use serde_json::{Value, json};
use std::{str::FromStr, sync::Arc};
use tokio::sync::mpsc;
use uuid::Uuid;

/// Each dependency exposes one capability; tests can substitute it without SQL or a filesystem.
#[derive(Clone)]
pub struct ApiState {
    pub agents: Arc<dyn Agents>,
    pub profiles: Arc<dyn Profiles>,
    pub jobs: Arc<dyn Jobs>,
    pub pace: Arc<dyn Pace>,
    pub discovery: Arc<dyn Discovery>,
    pub posts: Arc<dyn Posts>,
    pub uploads: Arc<dyn Uploads>,
    pub receipts: Arc<dyn AnalysisReceipts>,
    pub staging: Arc<StagingStore>,
    pub updates: Updates,
    pub protocol_version: i64,
    pub max_json_bytes: usize,
    pub max_upload_bytes: i64,
}
pub const ROUTES: &[(&str, &str)] = &[
    ("POST", "/api/v1/agents/enroll"),
    ("GET", "/api/v1/agents/{agent_id}/status"),
    ("GET", "/api/v1/agents/{agent_id}/profiles"),
    ("POST", "/api/v1/agents/{agent_id}/heartbeat"),
    ("POST", "/api/v1/idempotency/reconcile"),
    ("GET", "/api/v1/captions/sources/{archive}/{after}"),
    ("GET", "/api/v1/profiles"),
    ("POST", "/api/v1/profiles"),
    ("PUT", "/api/v1/profiles/{id}"),
    ("POST", "/api/v1/profiles/{id}/pause"),
    ("POST", "/api/v1/profiles/{id}/resume"),
    ("POST", "/api/v1/profiles/{id}/archive"),
    ("POST", "/api/v1/profiles/{id}/restore"),
    ("POST", "/api/v1/profiles/{id}/priority"),
    ("GET", "/api/v1/updates"),
    ("GET", "/api/v1/updates/{build}/{file}"),
    ("POST", "/api/v1/captions/claim"),
    ("POST", "/api/v1/captions/complete"),
    ("POST", "/api/v1/pace/ask"),
    ("POST", "/api/v1/pace/slow-down"),
    ("POST", "/api/v1/pace/go-on"),
    ("POST", "/api/v1/jobs/claim"),
    ("POST", "/api/v1/jobs/{job_id}/discoveries"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/inspect"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/resume"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/seal"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/defer"),
    ("POST", "/api/v1/jobs/{job_id}/posts/{shortcode}/skip"),
    ("POST", "/api/v1/jobs/{job_id}/assets/preflight"),
    ("POST", "/api/v1/jobs/{job_id}/processing-upgrade"),
    ("POST", "/api/v1/jobs/{job_id}/assets/{asset_id}/analysis"),
    ("GET", "/api/v1/jobs/{job_id}/asset-receipts/{receipt_id}"),
    ("POST", "/api/v1/jobs/{job_id}/uploads/init"),
    ("PUT", "/api/v1/uploads/{upload_id}/content"),
    ("POST", "/api/v1/jobs/{job_id}/heartbeat"),
    ("POST", "/api/v1/jobs/{job_id}/worklist"),
    ("GET", "/api/v1/jobs/{job_id}/status"),
    ("POST", "/api/v1/jobs/{job_id}/complete"),
    ("POST", "/api/v1/jobs/{job_id}/fail"),
    ("POST", "/api/v1/jobs/{job_id}/release"),
    ("POST", "/api/v1/jobs/{job_id}/events"),
];
pub fn router(state: ApiState) -> Router {
    Router::new()
        .route(
            "/api/v1/jobs/{job_id}/processing-upgrade",
            post(processing_upgrade),
        )
        .route("/api/v1/agents/enroll", post(enroll))
        .route("/api/v1/agents/{agent_id}/status", get(agent_status))
        .route("/api/v1/agents/{agent_id}/profiles", get(agent_profiles))
        .route("/api/v1/agents/{agent_id}/heartbeat", post(agent_heartbeat))
        .route("/api/v1/idempotency/reconcile", post(reconcile))
        .route(
            "/api/v1/captions/sources/{archive}/{after}",
            get(caption_sources),
        )
        .route("/api/v1/updates", get(app_updates))
        .route("/api/v1/updates/{build}/{file}", get(app_package))
        .route("/api/v1/captions/claim", post(claim_caption))
        .route("/api/v1/captions/complete", post(complete_caption))
        .route("/api/v1/pace/ask", post(pace_ask))
        .route("/api/v1/pace/slow-down", post(pace_slow_down))
        .route("/api/v1/pace/go-on", post(pace_go_on))
        .route("/api/v1/jobs/claim", post(claim))
        .route("/api/v1/jobs/{job_id}/discoveries", post(discover))
        .route(
            "/api/v1/jobs/{job_id}/posts/{shortcode}/inspect",
            post(inspect),
        )
        .route(
            "/api/v1/jobs/{job_id}/posts/{shortcode}/resume",
            post(resume),
        )
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/seal", post(seal))
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/defer", post(defer))
        .route("/api/v1/jobs/{job_id}/posts/{shortcode}/skip", post(skip))
        .route("/api/v1/jobs/{job_id}/assets/preflight", post(preflight))
        .route(
            "/api/v1/jobs/{job_id}/assets/{asset_id}/analysis",
            post(analysis),
        )
        .route(
            "/api/v1/jobs/{job_id}/asset-receipts/{receipt_id}",
            get(receipt_status),
        )
        .route("/api/v1/jobs/{job_id}/uploads/init", post(upload_init))
        .route("/api/v1/uploads/{upload_id}/content", put(upload_content))
        .route("/api/v1/jobs/{job_id}/heartbeat", post(heartbeat))
        .route("/api/v1/jobs/{job_id}/worklist", post(worklist))
        .route("/api/v1/jobs/{job_id}/status", get(job_status))
        .route("/api/v1/jobs/{job_id}/complete", post(complete))
        .route("/api/v1/jobs/{job_id}/fail", post(fail))
        .route("/api/v1/jobs/{job_id}/release", post(release))
        .route("/api/v1/jobs/{job_id}/events", post(events))
        .with_state(state)
}
fn invalid() -> HttpError {
    Error::invalid("Request validation failed.").into()
}
fn header<'a>(headers: &'a HeaderMap, name: &str) -> HttpResult<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next().ok_or_else(invalid)?;
    if values.next().is_some() {
        return Err(invalid());
    }
    first.to_str().map_err(|_| invalid())
}
fn parsed_header<T: FromStr>(headers: &HeaderMap, name: &str) -> HttpResult<T> {
    header(headers, name)?.parse().map_err(|_| invalid())
}
fn key(headers: &HeaderMap) -> HttpResult<Uuid> {
    if !headers.contains_key("idempotency-key") {
        return Err(HttpError::protocol(
            StatusCode::BAD_REQUEST,
            "missing_idempotency_key",
            "Idempotency-Key is required.",
        ));
    }
    parsed_header(headers, "idempotency-key")
}
async fn agent(
    state: &ApiState,
    headers: &HeaderMap,
    expected: Option<Uuid>,
    mode: AuthenticationMode,
) -> HttpResult<AuthenticatedAgent> {
    authenticated(state.agents.as_ref(), headers, expected, mode).await
}
/// The connected computer whose key the request carries.
pub(crate) async fn authenticated(
    agents: &dyn Agents,
    headers: &HeaderMap,
    expected: Option<Uuid>,
    mode: AuthenticationMode,
) -> HttpResult<AuthenticatedAgent> {
    let supplied = header(headers, "authorization")
        .map_err(|_| HttpError::from(Error::unauthorized("Agent credential is required.")))?;
    let token = security::bearer_token(Some(supplied))?;
    let id = security::parse_agent_token(token)?;
    if expected.is_some_and(|expected| expected != id) {
        return Err(Error::unauthorized("Agent credential does not match route identity.").into());
    }
    Ok(agents.authenticate_agent(id, token, mode).await?)
}
async fn body<T: Validate>(request: Request, maximum: usize) -> HttpResult<T> {
    if let Some(content_type) = request.headers().get("content-type")
        && content_type
            .to_str()
            .ok()
            .and_then(|s| s.split(';').next())
            .is_none_or(|s| s.trim() != "application/json")
    {
        return Err(invalid());
    }
    let bytes = to_bytes(request.into_body(), maximum).await.map_err(|_| {
        HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            format!("Request body exceeds the configured limit of {maximum} bytes."),
        )
    })?;
    Ok(T::decode_json(&bytes)?)
}
fn response<T: Serialize>(reply: MutationReply<T>) -> HttpResult<Response> {
    match reply {
        MutationReply::Fresh(value) => Ok(Json(value).into_response()),
        MutationReply::Replayed(replay) => replayed(replay),
    }
}
fn replayed(replay: ReplayResponse) -> HttpResult<Response> {
    let status = StatusCode::from_u16(replay.status)
        .map_err(|_| Error::internal("Stored response status is invalid."))?;
    Ok((status, Json(replay.body)).into_response())
}
async fn enroll(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let id = key(request.headers())?;
    let payload: EnrollmentRequest = body(request, s.max_json_bytes).await?;
    Ok((
        StatusCode::CREATED,
        Json(s.agents.enroll_agent(&payload, id).await?),
    )
        .into_response())
}
async fn agent_status(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(
        &s,
        request.headers(),
        Some(id),
        AuthenticationMode::ReadOnly,
    )
    .await?;
    Ok(Json(AgentConnectionStatusResponse {
        agent_id: a.id,
        agent_status: AgentConnectionStatusResponseAgentStatus::Authenticated,
        protocol_version: s.protocol_version,
        server_time: chrono::Utc::now().into(),
    })
    .into_response())
}
fn canonical_page_number(text: &str) -> HttpResult<i64> {
    if text.is_empty()
        || text.len() > 19
        || !text.bytes().all(|c| c.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return Err(invalid());
    }
    text.parse().map_err(|_| invalid())
}
async fn agent_profiles(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    RawQuery(query): RawQuery,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(
        &s,
        request.headers(),
        Some(id),
        AuthenticationMode::ReadOnly,
    )
    .await?;
    let folder_headers = request.headers().get_all("x-scrapper-profile-folders");
    let mut folder_headers = folder_headers.iter();
    let include_folder = match (folder_headers.next(), folder_headers.next()) {
        (None, None) => false,
        (Some(value), None) if value.as_bytes() == b"1" => true,
        _ => return Err(invalid()),
    };
    let mut values = serde_json::Map::new();
    if let Some(query) = query {
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let value = match k.as_ref() {
                "after_profile_id" | "limit" => json!(canonical_page_number(&v)?),
                "search" => json!(v),
                _ => return Err(invalid()),
            };
            if values.insert(k.into_owned(), value).is_some() {
                return Err(invalid());
            }
        }
    }
    let query = AgentProfilesQuery::decode(Value::Object(values))?;
    let mut result = s.profiles.list_agent_profiles(a.id, &query).await?;
    if !include_folder {
        for profile in &mut result.profiles {
            profile.folder = None;
        }
    }
    result.validate()?;
    Ok(Json(result).into_response())
}
async fn agent_heartbeat(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(
        &s,
        request.headers(),
        Some(id),
        AuthenticationMode::RecordUse,
    )
    .await?;
    let p: AgentHeartbeatRequest = body(request, s.max_json_bytes).await?;
    response(s.agents.heartbeat_agent(a.id, &p, k).await?)
}
async fn reconcile(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: IdempotencyReconcileRequest = body(request, s.max_json_bytes).await?;
    Ok(Json(s.agents.reconcile_idempotency(a.id, &p).await?).into_response())
}
async fn caption_sources(
    State(s): State<ApiState>,
    Path((archive, after)): Path<(Uuid, i64)>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(Json(scrapper_core::control::CaptionPage {
        sources: s.receipts.caption_sources(a.id, archive, after).await?,
    })
    .into_response())
}
async fn app_updates(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(Json(s.updates.for_apps()).into_response())
}
async fn app_package(
    State(s): State<ApiState>,
    Path((build, file)): Path<(i64, String)>,
    request: Request,
) -> HttpResult<Response> {
    agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    s.updates.package(build, &file, request.headers()).await
}
async fn claim_caption(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: CaptionClaimRequest = body(request, s.max_json_bytes.min(32768)).await?;
    if !s.updates.admits_captions() {
        return Ok(Json(CaptionClaimResponse {
            existing_caption_id: None,
            attempt: None,
            replayed: false,
        })
        .into_response());
    }
    response(s.receipts.claim_caption(a.id, k, &p).await?)
}
async fn complete_caption(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: CaptionCompleteRequest = body(request, s.max_json_bytes.min(32768)).await?;
    response(s.receipts.complete_caption(a.id, k, &p).await?)
}
async fn pace_ask(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceAskRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(Json(s.pace.ask(a.id, k, &p).await?).into_response())
}
async fn pace_slow_down(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceSlowDownRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(Json(s.pace.slow_down(a.id, k, &p).await?).into_response())
}
async fn pace_go_on(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceGoOnRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(Json(s.pace.go_on(a.id, k, &p).await?).into_response())
}
async fn claim(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: ClaimRequest = body(request, s.max_json_bytes).await?;
    s.updates.admit_job(&p.capabilities)?;
    match s.jobs.claim_job(&a, &p, k).await? {
        ClaimOutcome::NoWork => Ok(StatusCode::NO_CONTENT.into_response()),
        ClaimOutcome::Fresh(value) => {
            value.validate()?;
            Ok(Json(value).into_response())
        }
        ClaimOutcome::Replayed(value) => replayed(value),
    }
}
async fn processing_upgrade(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: ProcessingUpgradeRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.upgrade_processing(id, &a, &p, k).await?)
}
async fn discover(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: DiscoveryRequest = body(request, s.max_json_bytes).await?;
    response(s.discovery.discover_posts(id, a.id, k, &p).await?)
}
async fn inspect(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostInspectionRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.inspect_post(id, a.id, k, &code, &p).await?)
}
async fn resume(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostResumeRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.resume_post(id, a.id, k, &code, &p).await?)
}
async fn skip(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostSkipRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.skip_post(id, a.id, k, &code, &p).await?)
}
async fn defer(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostDeferRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.defer_post(id, a.id, k, &code, &p).await?)
}
async fn seal(
    State(s): State<ApiState>,
    Path((id, code)): Path<(Uuid, String)>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PostSealRequest = body(request, s.max_json_bytes).await?;
    response(s.posts.seal_post(id, a.id, k, &code, &p).await?)
}
async fn preflight(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: AssetPreflightRequest = body(request, s.max_json_bytes).await?;
    let descriptor: AssetDescriptor =
        serde_json::from_value(p.descriptor).map_err(|_| invalid())?;
    let identity: ByteIdentity = serde_json::from_value(p.byte_identity).map_err(|_| invalid())?;
    let context = LeaseContext {
        job_id: id,
        agent_id: a.id,
        run_id: p.run_id,
        lease_token: p.lease_token,
        fence_generation: p.fence_generation,
    };
    response(
        s.receipts
            .preflight(&context, k, &descriptor, &identity)
            .await?,
    )
}
async fn analysis(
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
    let report: ProcessingReport = serde_json::from_value(p.report).map_err(|_| invalid())?;
    let context = LeaseContext {
        job_id: id,
        agent_id: a.id,
        run_id: p.run_id,
        lease_token: p.lease_token,
        fence_generation: p.fence_generation,
    };
    response(
        s.receipts
            .submit_analysis(&context, k, asset, p.receipt_id, &report)
            .await?,
    )
}
async fn receipt_status(
    State(s): State<ApiState>,
    Path((id, receipt)): Path<(Uuid, Uuid)>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(Json(s.receipts.status(a.id, id, receipt).await?).into_response())
}
async fn upload_init(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: UploadInitRequest = body(request, s.max_json_bytes).await?;
    response(
        s.uploads
            .initialize_upload(id, a.id, k, &p, s.max_upload_bytes)
            .await?,
    )
}
async fn heartbeat(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobHeartbeatRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.heartbeat_job(id, a.id, &p, k).await?)
}
async fn worklist(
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
    Ok(Json(s.jobs.job_worklist(id, a.id, &p).await?).into_response())
}
async fn job_status(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(Json(s.jobs.job_status(id, a.id).await?).into_response())
}
async fn complete(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobCompleteRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.complete_job(id, a.id, &p, k).await?)
}
async fn fail(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobFailRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.fail_job(id, a.id, &p, k).await?)
}
async fn release(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: JobReleaseRequest = body(request, s.max_json_bytes).await?;
    response(s.jobs.release_job(id, a.id, &p, k).await?)
}
async fn events(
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

/// Cancellation closes the channel; the sole blocking owner drops its writer and partial file.
/// Only an explicit EOF message allows the owner to fsync and publish a complete staged object.
async fn receive(
    staging: Arc<StagingStore>,
    object_key: String,
    size: u64,
    sha: String,
    body: Body,
) -> HttpResult<ByteIdentity> {
    enum Chunk {
        Data(Bytes),
        End,
    }
    let (tx, mut rx) = mpsc::channel::<Chunk>(2);
    let work = tokio::task::spawn_blocking(move || -> scrapper_core::Result<ByteIdentity> {
        match staging.begin(&object_key, size, &sha)? {
            UploadPreparation::Existing(identity) => Ok(identity),
            UploadPreparation::Writer(mut writer) => loop {
                match rx.blocking_recv() {
                    Some(Chunk::Data(bytes)) => writer.write_chunk(&bytes)?,
                    Some(Chunk::End) => return writer.finish(),
                    None => return Err(Error::invalid("Upload stream was interrupted.")),
                }
            },
        }
    });
    let mut stream = body.into_data_stream();
    let mut count = 0_u64;
    while let Some(next) = stream.next().await {
        let chunk = next.map_err(|_| invalid())?;
        count = count.checked_add(chunk.len() as u64).ok_or_else(invalid)?;
        if count > size {
            return Err(invalid());
        }
        if tx.send(Chunk::Data(chunk)).await.is_err() {
            break;
        }
    }
    if count != size && !tx.is_closed() {
        return Err(invalid());
    }
    let _ = tx.send(Chunk::End).await;
    drop(tx);
    work.await
        .map_err(|_| Error::internal("Staging task could not complete."))?
        .map_err(HttpError::from)
}
async fn upload_content(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers();
    let a = agent(&s, h, None, AuthenticationMode::RecordUse).await?;
    let p = UploadContentRequest {
        upload_id: id,
        job_id: parsed_header(h, "x-job-id")?,
        run_id: parsed_header(h, "x-run-id")?,
        agent_id: a.id,
        lease_token: header(h, "x-lease-token")?.to_owned(),
        fence_generation: parsed_header(h, "x-fence-generation")?,
        request_id: key(h)?,
        content_length: parsed_header(h, "content-length")?,
        content_type: header(h, "content-type")?.to_owned(),
        client_sha256: header(h, "x-content-sha256")?.to_owned(),
    };
    if p.fence_generation < 1
        || p.content_length < 1
        || p.content_length > s.max_upload_bytes
        || p.client_sha256.len() != 64
        || !p
            .client_sha256
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(invalid());
    }
    match s.uploads.reserve_content(&p).await? {
        UploadReservation::Replayed(reply) => replayed(reply),
        UploadReservation::Pending {
            staging_object_key,
            declared_byte_size,
            ..
        } => {
            let size = u64::try_from(declared_byte_size).map_err(|_| invalid())?;
            let identity = receive(
                s.staging,
                staging_object_key,
                size,
                p.client_sha256.clone(),
                request.into_body(),
            )
            .await?;
            response(s.uploads.commit_staged(&p, &identity).await?)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use scrapper_media::bytes::hash_bytes;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn maintained_api_documentation_lists_every_registered_route() {
        let documentation = include_str!("../../../API.md");
        for (method, path) in ROUTES {
            let row_prefix = format!("| `{method}` | `{path}` |");
            assert!(
                documentation.contains(&row_prefix),
                "API.md is missing {method} {path}"
            );
        }
    }

    #[tokio::test]
    async fn raw_post_seal_transport_rejects_nested_and_escaped_duplicate_keys() {
        let request = |text: &str| {
            Request::builder()
                .header("content-type", "application/json")
                .body(Body::from(text.to_owned()))
                .unwrap()
        };
        let valid = r#"{"run_id":"11111111-1111-4111-8111-111111111111","lease_token":"01234567890123456789012345678901","fence_generation":1,"slides":[{"slide_index":1,"stable_key":"observed:1","kind":"photo"}]}"#;
        assert_eq!(
            body::<PostSealRequest>(request(valid), 1_048_576)
                .await
                .unwrap()
                .slides
                .len(),
            1
        );
        for raw in [
            valid.replace(
                "\"fence_generation\":1",
                "\"fence_generation\":2,\"fence_generation\":1",
            ),
            valid.replace("\"slide_index\":1", "\"slide_index\":2,\"slide_index\":1"),
            valid.replace(
                "\"kind\":\"photo\"",
                "\"kind\":\"photo\",\"k\\u0069nd\":\"photo\"",
            ),
        ] {
            let error = body::<PostSealRequest>(request(&raw), 1_048_576)
                .await
                .err()
                .unwrap();
            assert_eq!(
                error.into_response().status(),
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }
    #[tokio::test]
    async fn post_seal_transport_retains_media_type_and_body_size_limits() {
        let request = Request::builder()
            .header("content-type", "text/plain")
            .body(Body::from("{}"))
            .unwrap();
        assert_eq!(
            body::<PostSealRequest>(request, 1024)
                .await
                .err()
                .unwrap()
                .into_response()
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let request = Request::builder()
            .header("content-type", "application/json")
            .body(Body::from("x".repeat(1025)))
            .unwrap();
        let response = body::<PostSealRequest>(request, 1024)
            .await
            .err()
            .unwrap()
            .into_response();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("1024 bytes"));
    }
    fn fixture() -> (tempfile::TempDir, Arc<StagingStore>, String) {
        let root = tempfile::TempDir::new().expect("directory");
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700))
            .expect("permissions");
        let id = Uuid::new_v4();
        let key = format!("{}/{}.ready", &id.simple().to_string()[..2], id);
        let store = Arc::new(StagingStore::new(root.path().into(), 1024));
        (root, store, key)
    }
    #[tokio::test]
    async fn complete_http_stream_publishes_exact_original_triple_hashes() {
        let (root, store, key) = fixture();
        let payload = b"original photo bytes";
        let expected = hash_bytes(payload).expect("identity");
        let actual = receive(
            store,
            key.clone(),
            payload.len() as u64,
            expected.sha256.clone(),
            Body::from(payload.to_vec()),
        )
        .await
        .expect("receive");
        assert_eq!(actual, expected);
        assert_eq!(
            std::fs::read(root.path().join(key)).expect("ready"),
            payload
        );
    }
    #[tokio::test]
    async fn interrupted_stream_never_creates_ready_or_acks_partial_content() {
        let (root, store, key) = fixture();
        let expected = hash_bytes(b"complete photo").expect("identity");
        let stream = futures_util::stream::iter(vec![
            Ok::<Bytes, std::io::Error>(Bytes::from_static(b"incomplete")),
            Err(std::io::Error::other("synthetic private transport failure")),
        ]);
        assert!(
            receive(
                store,
                key.clone(),
                14,
                expected.sha256,
                Body::from_stream(stream)
            )
            .await
            .is_err()
        );
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let shard = root.path().join(key.split('/').next().expect("shard"));
                let empty = std::fs::read_dir(shard)
                    .map(|mut entries| entries.next().is_none())
                    .unwrap_or(true);
                if empty {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cleanup");
        assert!(!root.path().join(key).exists());
    }
    #[tokio::test]
    async fn cancelling_request_drops_the_single_blocking_writer() {
        let (root, store, key) = fixture();
        let expected = hash_bytes(b"complete photo").expect("identity");
        let task = tokio::spawn(receive(
            store,
            key.clone(),
            14,
            expected.sha256,
            Body::from_stream(futures_util::stream::pending::<
                std::result::Result<Bytes, std::io::Error>,
            >()),
        ));
        let shard = root.path().join(key.split('/').next().expect("shard"));
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if std::fs::read_dir(&shard).is_ok_and(|mut items| items.next().is_some()) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("writerstarted");
        task.abort();
        assert!(task.await.expect_err("cancelled").is_cancelled());
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if std::fs::read_dir(&shard).is_ok_and(|mut items| items.next().is_none()) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("writercleanup");
        assert!(!root.path().join(key).exists());
    }
}
#[cfg(test)]
mod pagination_tests {
    use super::*;
    #[test]
    fn pagination_requires_canonical_decimal_text() {
        for value in [
            "+1",
            "01",
            "-1",
            " 1",
            "1 ",
            "1.0",
            "18446744073709551615",
            "",
        ] {
            assert!(canonical_page_number(value).is_err());
        }
        for (value, expected) in [
            ("0", 0),
            ("1", 1),
            ("100", 100),
            ("9223372036854775807", i64::MAX),
        ] {
            assert_eq!(canonical_page_number(value).expect("canonical"), expected);
        }
    }
}
