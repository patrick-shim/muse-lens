//! The calls about an app itself: signing up, its state, its profiles, its version, its pace.
use super::*;

pub(super) async fn enroll(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let id = key(request.headers())?;
    let payload: EnrollmentRequest = body(request, s.max_json_bytes).await?;
    Ok((
        StatusCode::CREATED,
        said(s.agents.enroll_agent(&payload, id).await?),
    )
        .into_response())
}
pub(super) async fn agent_status(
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
    Ok(said(AgentConnectionStatusResponse {
        agent_id: a.id,
        agent_status: AgentConnectionStatusResponseAgentStatus::Authenticated,
        protocol_version: s.protocol_version,
        server_time: chrono::Utc::now().into(),
    }))
}
pub(super) fn canonical_page_number(text: &str) -> HttpResult<i64> {
    if text.is_empty()
        || text.len() > 19
        || !text.bytes().all(|c| c.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return Err(invalid("query.number"));
    }
    text.parse().map_err(|_| invalid("query.number"))
}
pub(super) async fn agent_profiles(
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
    let headers = request.headers();
    let mut folder_headers = headers.get_all("x-muselens-profile-folders").iter();
    let include_folder = match (folder_headers.next(), folder_headers.next()) {
        (None, None) => false,
        (Some(value), None) if value.as_bytes() == b"1" => true,
        _ => return Err(invalid("header.x-muselens-profile-folders")),
    };
    let mut values = serde_json::Map::new();
    if let Some(query) = query {
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let value = match k.as_ref() {
                "after_profile_id" | "limit" => json!(canonical_page_number(&v)?),
                "search" => json!(v),
                _ => return Err(invalid("query.other")),
            };
            if values.insert(k.into_owned(), value).is_some() {
                return Err(invalid("query.twice"));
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
    Ok(said(result))
}
pub(super) async fn agent_heartbeat(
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
pub(super) async fn reconcile(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: IdempotencyReconcileRequest = body(request, s.max_json_bytes).await?;
    Ok(said(s.agents.reconcile_idempotency(a.id, &p).await?))
}
pub(super) async fn app_updates(
    State(s): State<ApiState>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    // Every app asks this from its first minute on, also one that collects nothing for weeks.
    let version = request
        .headers()
        .get(muselens_core::base::contract::VERSION);
    let version = version.and_then(|version| version.to_str().ok());
    if let Some(version) = version.filter(|version| (1..=128).contains(&version.len())) {
        // It is only shown. The app gets its answer also from a database that takes no changes.
        if let Err(error) = s.agents.agent_runs(a.id, version).await {
            tracing::warn!(event = "app_version_not_recorded", error_type = %error.code);
        }
    }
    Ok(Json(s.updates.for_apps().await?).into_response())
}
pub(super) async fn app_package(
    State(s): State<ApiState>,
    Path((build, file)): Path<(i64, String)>,
    request: Request,
) -> HttpResult<Response> {
    agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    s.updates.package(build, &file, request.headers()).await
}
pub(super) async fn pace_ask(State(s): State<ApiState>, request: Request) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceAskRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(said(s.pace.ask(a.id, k, &p).await?))
}
pub(super) async fn pace_slow_down(
    State(s): State<ApiState>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceSlowDownRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(said(s.pace.slow_down(a.id, k, &p).await?))
}
pub(super) async fn pace_go_on(
    State(s): State<ApiState>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: PaceGoOnRequest = body(request, s.max_json_bytes.min(4096)).await?;
    Ok(said(s.pace.go_on(a.id, k, &p).await?))
}
