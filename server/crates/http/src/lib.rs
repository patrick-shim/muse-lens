//! Client API and administration applications composed from narrow domain ports.
pub mod api;
pub mod boundary;
mod database_service;
mod former;
mod health;
mod routers;
pub mod startup;
pub mod updates;
pub mod web;
pub mod web_v1;
use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use muselens_core::{Error, ErrorKind};

/// Only bounded domain diagnostics cross the HTTP boundary.
#[derive(Debug)]
pub struct HttpError {
    status: StatusCode,
    error: Error,
}
impl HttpError {
    pub fn redirect_login() -> Self {
        Self {
            status: StatusCode::SEE_OTHER,
            error: Error::unauthorized("Sign in required."),
        }
    }
    pub fn protocol(
        status: StatusCode,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            error: Error::new(ErrorKind::Invalid, code, message),
        }
    }
}
impl From<Error> for HttpError {
    fn from(error: Error) -> Self {
        let status = match error.kind {
            ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorKind::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self { status, error }
    }
}
impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        if self.status == StatusCode::SEE_OTHER {
            return axum::response::Redirect::to("/login").into_response();
        }
        let mut response = (
            self.status,
            Json(serde_json::json!({"code":self.error.code,"message":self.error.message})),
        )
            .into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}
pub type HttpResult<T> = std::result::Result<T, HttpError>;
