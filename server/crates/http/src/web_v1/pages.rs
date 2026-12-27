//! The profile and progress screens. Their sources are in `web/`, which builds `web/dist`.
use super::{ApiError, WebV1State, signed_in};
use axum::{
    extract::{Path, State},
    http::{StatusCode, Uri, header},
    response::{Html, IntoResponse, Redirect, Response},
};

include!("../../../../web/dist/assets.rs");

const PAGE: &str = include_str!("../../../../web/dist/index.html");

/// Every screen is one page. Without a session it leads to signing in and back.
pub(super) async fn page(
    State(s): State<WebV1State>,
    uri: Uri,
    headers: axum::http::HeaderMap,
) -> Response {
    match signed_in(&s, &headers).await {
        Ok(_) => Html(PAGE).into_response(),
        Err(ApiError(error))
            if matches!(
                error.status,
                StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED
            ) =>
        {
            Redirect::to(&format!("/login?next={}", uri.path())).into_response()
        }
        Err(error) => error.into_response(),
    }
}

/// Code, styles and fonts. They hold nothing of the owner's, so no session is needed.
pub(super) async fn asset(Path(name): Path<String>) -> Response {
    match ASSETS.iter().find(|(file, _, _)| *file == name) {
        Some((_, kind, content)) => ([(header::CONTENT_TYPE, *kind)], *content).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
