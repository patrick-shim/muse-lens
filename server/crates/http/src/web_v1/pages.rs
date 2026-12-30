//! The profile and progress screens. Their sources are in `web/`, which builds `web/dist`.
use super::{ApiError, WebV1State, signed_in};
use axum::{
    extract::{Path, State},
    http::{StatusCode, Uri, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use muselens_language::{Language, spoken};

include!("../../../../web/dist/assets.rs");

const PHONE_PROGRAM: &str = include_str!("../../../../web/dist/phone.js");
const PHONE_MANIFEST: &str = include_str!("../../../../web/dist/phone.webmanifest");
const PAGE: &str = include_str!("../../../../web/dist/index.html");

/// The screens. Each opens at home and outside: the page holds nothing, and what it shows comes
/// from `/web/v1`, where each address answers only what it opens.
pub(crate) const SCREENS: [&str; 9] = [
    "/app",
    "/app/cleanup",
    "/app/collections",
    "/app/computers",
    "/app/gallery",
    "/app/profiles",
    "/app/progress",
    "/app/server",
    "/app/settings",
];

/// The page tells its program which language the server speaks.
fn page_in(language: Language) -> String {
    let told = format!("<html lang=\"{}\">", language.name());
    PAGE.replacen("<html lang=\"ko\">", &told, 1)
}

/// Every screen is one page. Without a session it leads to signing in and back.
pub(super) async fn page(
    State(s): State<WebV1State>,
    uri: Uri,
    headers: axum::http::HeaderMap,
) -> Response {
    match signed_in(&s, &headers).await {
        Ok(_) => Html(page_in(spoken())).into_response(),
        Err(ApiError(error))
            if matches!(
                error.status,
                StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED
            ) =>
        {
            let here = uri.path_and_query().map_or(uri.path(), |all| all.as_str());
            let next: String = url::form_urlencoded::byte_serialize(here.as_bytes()).collect();
            Redirect::to(&format!("/login?next={next}")).into_response()
        }
        Err(error) => error.into_response(),
    }
}

/// It shows the notifications, also while no page is open. It keeps its address, as a browser
/// asks there for a newer one.
pub(super) async fn phone_program() -> Response {
    let kind = "text/javascript; charset=utf-8";
    ([(header::CONTENT_TYPE, kind)], PHONE_PROGRAM).into_response()
}
/// What a phone needs to put this page on its home screen.
pub(super) async fn phone_manifest() -> Response {
    let kind = "application/manifest+json";
    ([(header::CONTENT_TYPE, kind)], PHONE_MANIFEST).into_response()
}

/// Code, styles and fonts. They hold nothing of the owner's, so no session is needed.
pub(super) async fn asset(Path(name): Path<String>) -> Response {
    match ASSETS.iter().find(|(file, _, _)| *file == name) {
        Some((_, kind, content)) => ([(header::CONTENT_TYPE, *kind)], *content).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_tells_the_language_of_the_server() {
        for language in Language::ALL {
            let told = format!("<html lang=\"{}\">", language.name());
            assert_eq!(page_in(language).matches(&told).count(), 1);
        }
    }
}
