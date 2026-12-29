//! Search, add, edit, pause, resume, archive, restore and prioritize profiles. The server
//! pages and the connected apps come in through different doors and meet the same rules.
use super::{ApiError, ApiResult, WebV1State, changing, signed_in};
use crate::{HttpError, api::authenticated};
use async_trait::async_trait;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, RawQuery, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use muselens_core::{
    Error,
    contracts::{
        decode_json_value,
        web::{
            ProfileAction, ProfileChanged, ProfileCreate, ProfilePage, ProfilePriorityChange,
            ProfileState, ProfileUpdate, SkippedPage, SkippedRetry,
        },
    },
    services::{
        control::{Agents, AuthenticationMode},
        web_views::{Caller, Change, ChangeOutcome, ProfileDirectory, ProfileFilter},
    },
};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use uuid::Uuid;

/// Longest change: a username, a folder and two identities.
const BODY: usize = 8 * 1024;

fn invalid() -> ApiError {
    Error::invalid("Request validation failed.").into()
}

/// One JSON object without duplicate or unknown keys.
pub(super) async fn body<T: DeserializeOwned>(headers: &HeaderMap, body: Body) -> ApiResult<T> {
    body_up_to(headers, body, BODY).await
}
pub(super) async fn body_up_to<T: DeserializeOwned>(
    headers: &HeaderMap,
    body: Body,
    largest: usize,
) -> ApiResult<T> {
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim() == "application/json");
    if !json {
        return Err(invalid());
    }
    let bytes = to_bytes(body, largest).await.map_err(|_| {
        ApiError::from(HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            "The request is too large.",
        ))
    })?;
    let value = decode_json_value(&bytes).map_err(|_| invalid())?;
    serde_json::from_value(value).map_err(|_| invalid())
}

enum Who {
    /// The token of an administrator session.
    Session(String),
    App(Uuid),
}

/// Somebody who may change profiles.
pub(crate) struct Changer {
    who: Who,
    /// The name that the history keeps.
    name: String,
}

impl Changer {
    fn change(&self, request_id: Uuid) -> ApiResult<Change<'_>> {
        if request_id.is_nil() {
            return Err(invalid());
        }
        Ok(Change {
            caller: match &self.who {
                Who::Session(token) => Caller::Session(token),
                Who::App(id) => Caller::App(*id),
            },
            actor: &self.name,
            request_id,
        })
    }
}

/// How somebody proves that they may see or change profiles.
#[async_trait]
pub(crate) trait Door: Clone + Send + Sync + 'static {
    fn directory(&self) -> &dyn ProfileDirectory;
    async fn reader(&self, headers: &HeaderMap) -> ApiResult<()>;
    async fn changer(&self, headers: &HeaderMap) -> ApiResult<Changer>;
}

#[async_trait]
impl Door for WebV1State {
    fn directory(&self) -> &dyn ProfileDirectory {
        self.profiles.as_ref()
    }
    async fn reader(&self, headers: &HeaderMap) -> ApiResult<()> {
        signed_in(self, headers).await.map(drop)
    }
    async fn changer(&self, headers: &HeaderMap) -> ApiResult<Changer> {
        let admin = changing(self, headers).await?;
        Ok(Changer {
            who: Who::Session(admin.session),
            name: admin.username,
        })
    }
}

/// A connected computer comes in with its own key. It opens profiles and nothing else of
/// the administration.
#[derive(Clone)]
pub struct AppProfiles {
    pub agents: Arc<dyn Agents>,
    pub profiles: Arc<dyn ProfileDirectory>,
}

#[async_trait]
impl Door for AppProfiles {
    fn directory(&self) -> &dyn ProfileDirectory {
        self.profiles.as_ref()
    }
    async fn reader(&self, headers: &HeaderMap) -> ApiResult<()> {
        authenticated(
            self.agents.as_ref(),
            headers,
            None,
            AuthenticationMode::ReadOnly,
        )
        .await?;
        Ok(())
    }
    async fn changer(&self, headers: &HeaderMap) -> ApiResult<Changer> {
        let agent = authenticated(
            self.agents.as_ref(),
            headers,
            None,
            AuthenticationMode::RecordUse,
        )
        .await?;
        Ok(Changer {
            who: Who::App(agent.id),
            name: agent.id.to_string(),
        })
    }
}

/// The profile routes of the connected apps, open at home only like all of `/api/v1`.
pub fn app_router(state: AppProfiles) -> Router {
    type App = AppProfiles;
    Router::new()
        .route("/api/v1/profiles", get(list::<App>).post(create::<App>))
        .route("/api/v1/profiles/{id}", put(update::<App>))
        .route("/api/v1/profiles/{id}/pause", post(pause::<App>))
        .route("/api/v1/profiles/{id}/resume", post(resume::<App>))
        .route("/api/v1/profiles/{id}/archive", post(archive::<App>))
        .route("/api/v1/profiles/{id}/restore", post(restore::<App>))
        .route("/api/v1/profiles/{id}/priority", post(prioritize::<App>))
        .route("/api/v1/profiles/{id}/skipped", get(skipped::<App>))
        .route("/api/v1/profiles/{id}/skipped/retry", post(retry::<App>))
        .with_state(state)
}

fn answer(outcome: ChangeOutcome, created: bool) -> Response {
    match outcome {
        ChangeOutcome::Done(profile) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            (status, Json(*profile)).into_response()
        }
        ChangeOutcome::Changed(profile) => (
            StatusCode::CONFLICT,
            Json(ProfileChanged {
                code: "profile_changed".into(),
                message: "The profile was changed elsewhere.".into(),
                retryable: false,
                profile: *profile,
            }),
        )
            .into_response(),
    }
}

fn filter(query: Option<&str>) -> ApiResult<ProfileFilter> {
    let mut filter = ProfileFilter::default();
    let mut seen = Vec::new();
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        if value.len() > 256 || seen.contains(&key.to_string()) {
            return Err(invalid());
        }
        seen.push(key.to_string());
        match key.as_ref() {
            "q" => filter.search = value.into_owned(),
            "cursor" => filter.cursor = (!value.is_empty()).then(|| value.into_owned()),
            "state" => {
                filter.state = match value.as_ref() {
                    "" => None,
                    "on" => Some(ProfileState::On),
                    "paused" => Some(ProfileState::Paused),
                    "archived" => Some(ProfileState::Archived),
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        }
    }
    Ok(filter)
}

pub(super) async fn list<D: Door>(
    State(door): State<D>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<ProfilePage>> {
    door.reader(&headers).await?;
    let filter = filter(query.as_deref())?;
    Ok(Json(door.directory().page(&filter).await?))
}

/// Who asks, checked before the body is read, and what they ask for.
async fn asked<D: Door, T: DeserializeOwned>(
    door: &D,
    request: Request,
) -> ApiResult<(Changer, T)> {
    let (parts, content) = request.into_parts();
    let changer = door.changer(&parts.headers).await?;
    Ok((changer, body(&parts.headers, content).await?))
}

pub(super) async fn create<D: Door>(
    State(door): State<D>,
    request: Request,
) -> ApiResult<Response> {
    let (who, input): (_, ProfileCreate) = asked(&door, request).await?;
    let change = who.change(input.request_id)?;
    let outcome = door
        .directory()
        .create(change, &input.username, &input.folder)
        .await?;
    Ok(answer(outcome, true))
}

pub(super) async fn update<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    let (who, input): (_, ProfileUpdate) = asked(&door, request).await?;
    let change = who.change(input.request_id)?;
    let outcome = door
        .directory()
        .update(change, id, input.version, &input.username, &input.folder)
        .await?;
    Ok(answer(outcome, false))
}

pub(super) async fn prioritize<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    let (who, input): (_, ProfilePriorityChange) = asked(&door, request).await?;
    let change = who.change(input.request_id)?;
    let outcome = door
        .directory()
        .prioritize(change, id, input.version, input.priority)
        .await?;
    Ok(answer(outcome, false))
}

enum Step {
    Pause,
    Resume,
    Archive,
    Restore,
}

async fn act<D: Door>(door: D, id: i64, request: Request, step: Step) -> ApiResult<Response> {
    let (who, input): (_, ProfileAction) = asked(&door, request).await?;
    let change = who.change(input.request_id)?;
    let profiles = door.directory();
    let outcome = match step {
        Step::Pause => profiles.set_on(change, id, input.version, false).await?,
        Step::Resume => profiles.set_on(change, id, input.version, true).await?,
        Step::Archive => profiles.archive(change, id, input.version).await?,
        Step::Restore => profiles.restore(change, id, input.version).await?,
    };
    Ok(answer(outcome, false))
}

pub(super) async fn pause<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    act(door, id, request, Step::Pause).await
}

pub(super) async fn resume<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    act(door, id, request, Step::Resume).await
}

pub(super) async fn archive<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    act(door, id, request, Step::Archive).await
}

pub(super) async fn restore<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    act(door, id, request, Step::Restore).await
}

/// The only word of the query is `cursor`.
fn cursor(query: Option<&str>) -> ApiResult<Option<String>> {
    let filter = filter(query)?;
    if !filter.search.is_empty() || filter.state.is_some() {
        return Err(invalid());
    }
    Ok(filter.cursor)
}

pub(super) async fn skipped<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<SkippedPage>> {
    door.reader(&headers).await?;
    let cursor = cursor(query.as_deref())?;
    Ok(Json(door.directory().skipped(id, cursor.as_deref()).await?))
}

pub(super) async fn retry<D: Door>(
    State(door): State<D>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Response> {
    let (who, input): (_, SkippedRetry) = asked(&door, request).await?;
    let change = who.change(input.request_id)?;
    let directory = door.directory();
    let outcome = match (input.slide, input.larger, input.posts.as_slice()) {
        (None, None, posts) => directory.ask_again(change, id, posts).await?,
        (None, Some(photos), posts) => directory.want_larger(change, id, posts, &photos).await?,
        (Some(slide), None, [post]) => directory.want_photo(change, id, post, slide).await?,
        _ => return Err(invalid()),
    };
    Ok(answer(outcome, false))
}
