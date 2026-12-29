//! Photos that are in the archive more than once, photos that look alike, and the trash.
//! Every move is one that the owner asked for. Open at home only, as the gallery is.
use super::{ApiResult, WebV1State, changing, pages, profiles::body_up_to, signed_in};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{FromRef, RawQuery, Request, State},
    http::HeaderMap,
};
use muselens_core::{
    Error, Result,
    archive::cleanup::{Cleanup, LARGEST_PAGE, SIDE_BY_SIDE},
    contracts::cleanup::{
        CleanupAnswer, DeleteForGood, FromTrash, KeepAll, KeepOne, NotSimilar, SamePage, SamePlan,
        SimilarPage, ToTrash, TrashPage,
    },
};
use serde::de::DeserializeOwned;
use std::{str::FromStr, sync::Arc};
use uuid::Uuid;

const PAGE: u16 = 20;
/// Files of one photo in one request.
const FILES: usize = 1_000;
/// Files that go for good in one request.
const DELETED: usize = 500;
const BODY: usize = 32 * 1024;

#[derive(Clone)]
pub struct CleanupState {
    pub page: WebV1State,
    pub library: Arc<dyn Cleanup>,
}
impl FromRef<CleanupState> for WebV1State {
    fn from_ref(state: &CleanupState) -> Self {
        state.page.clone()
    }
}

pub(crate) fn routes() -> Routes<CleanupState> {
    Routes::new()
        .get("/app/cleanup", pages::page)
        .get("/web/v1/duplicates/same", same)
        .get("/web/v1/duplicates/same/plan", same_plan)
        .post("/web/v1/duplicates/same/keep-one", keep_one)
        .post("/web/v1/duplicates/same/keep-all", keep_all)
        .get("/web/v1/duplicates/similar", similar)
        .post("/web/v1/duplicates/similar/dismiss", not_similar)
        .get("/web/v1/trash", trash)
        .post("/web/v1/trash", to_trash)
        .post("/web/v1/trash/restore", from_trash)
        .post("/web/v1/trash/delete", delete_for_good)
}

fn wrong() -> Error {
    Error::invalid("The question is not known.")
}
/// Where the last page ended, and how many are wanted.
fn part<T: FromStr>(query: Option<&str>) -> Result<(Option<T>, u16)> {
    let (mut cursor, mut limit) = (None, None);
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "cursor" if cursor.is_none() => cursor = Some(value.parse().map_err(|_| wrong())?),
            "limit" if limit.is_none() => {
                let wanted = value.parse().map_err(|_| wrong())?;
                if !(1..=LARGEST_PAGE).contains(&wanted) {
                    return Err(wrong());
                }
                limit = Some(wanted);
            }
            _ => return Err(wrong()),
        }
    }
    Ok((cursor, limit.unwrap_or(PAGE)))
}
/// Who asks, checked before the body is read, and what they ask for.
pub(super) async fn asked<T: DeserializeOwned>(
    page: &WebV1State,
    request: Request,
    id: impl Fn(&T) -> Uuid,
) -> ApiResult<(String, T)> {
    let (parts, content) = request.into_parts();
    let admin = changing(page, &parts.headers).await?;
    let input = body_up_to(&parts.headers, content, BODY).await?;
    if id(&input).is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    Ok((admin.username, input))
}
fn several(numbers: &[i64], least: usize, most: usize) -> Result<()> {
    if (least..=most).contains(&numbers.len()) {
        Ok(())
    } else {
        Err(Error::invalid("Request validation failed."))
    }
}

async fn same(
    State(s): State<CleanupState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<SamePage>> {
    signed_in(&s.page, &headers).await?;
    let (before, limit) = part(query.as_deref())?;
    Ok(Json(s.library.same(before, limit).await?))
}
async fn same_plan(
    State(s): State<CleanupState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<SamePlan>> {
    signed_in(&s.page, &headers).await?;
    let (before, limit) = part(query.as_deref())?;
    Ok(Json(s.library.same_plan(before, limit).await?))
}
async fn similar(
    State(s): State<CleanupState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<SimilarPage>> {
    signed_in(&s.page, &headers).await?;
    let (before, limit) = part(query.as_deref())?;
    Ok(Json(s.library.similar(before, limit).await?))
}
async fn trash(
    State(s): State<CleanupState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<TrashPage>> {
    signed_in(&s.page, &headers).await?;
    let (after, limit) = part(query.as_deref())?;
    Ok(Json(s.library.trash(after.unwrap_or(0), limit).await?))
}

async fn keep_one(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (who, input) = asked(&s.page, request, |input: &KeepOne| input.request_id).await?;
    several(&input.trash, 1, FILES)?;
    let moving = s
        .library
        .keep_one(input.photo, input.keep, &input.trash, &who)
        .await?;
    Ok(Json(CleanupAnswer { moving }))
}
async fn keep_all(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (who, input) = asked(&s.page, request, |input: &KeepAll| input.request_id).await?;
    several(&input.places, 2, FILES)?;
    s.library.keep_all(input.photo, &input.places, &who).await?;
    Ok(Json(CleanupAnswer { moving: 0 }))
}
async fn not_similar(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (_, input) = asked(&s.page, request, |input: &NotSimilar| input.request_id).await?;
    several(&input.photos, 2, SIDE_BY_SIDE)?;
    s.library.not_similar(&input.photos).await?;
    Ok(Json(CleanupAnswer { moving: 0 }))
}
async fn to_trash(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (who, input) = asked(&s.page, request, |input: &ToTrash| input.request_id).await?;
    s.library
        .to_trash(input.photo, input.place, input.last, &who)
        .await?;
    Ok(Json(CleanupAnswer { moving: 1 }))
}
async fn from_trash(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (who, input) = asked(&s.page, request, |input: &FromTrash| input.request_id).await?;
    s.library.restore(input.place, &who).await?;
    Ok(Json(CleanupAnswer { moving: 1 }))
}
async fn delete_for_good(
    State(s): State<CleanupState>,
    request: Request,
) -> ApiResult<Json<CleanupAnswer>> {
    let (who, input) = asked(&s.page, request, |input: &DeleteForGood| input.request_id).await?;
    several(&input.places, 1, DELETED)?;
    let moving = s.library.delete_for_good(&input, &who).await?;
    tracing::info!(event="trash_delete_asked",request_id=%input.request_id,files=moving,"The owner deletes files out of the trash");
    Ok(Json(CleanupAnswer { moving }))
}
