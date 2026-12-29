//! Client API and administration applications composed from narrow domain ports.
pub mod api;
pub mod boundary;
mod database_service;
mod former;
mod health;
mod phones;
mod push;
mod routers;
pub mod sign_in;
pub mod startup;
#[cfg(test)]
mod test_log;
pub mod updates;
pub mod web;
pub mod web_v1;
use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use muselens_core::{
    Error, ErrorKind,
    refusals::{ANSWER, REASON, Refusal},
};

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
    fn from(mut error: Error) -> Self {
        let status = match error.kind {
            ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorKind::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        // Which part of the server is away is for its own work and its log. Everybody who asks
        // it waits in the same way.
        if error.code == Error::DATABASE_AWAY {
            error.code = Error::unavailable("").code;
        }
        Self { status, error }
    }
}
impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        if self.status == StatusCode::SEE_OTHER {
            return axum::response::Redirect::to("/login").into_response();
        }
        let why = self.error.reason();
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
        if let Some(why) = why {
            for (name, value) in [(REASON, why.as_str()), (ANSWER, why.answer().as_str())] {
                response
                    .headers_mut()
                    .insert(name, header::HeaderValue::from_static(value));
            }
        }
        Refused::noted(response, &self.error)
    }
}
/// Why a request was refused, for the log.
#[derive(Clone)]
struct Refused {
    /// Or else its code.
    reason: String,
    message: String,
    /// The part of the request that breaks the contract.
    misfit: Option<String>,
    /// Whether that passes by itself.
    passes: bool,
}
impl Refused {
    /// Every answer that is made of an error goes through here.
    fn noted(mut response: Response, error: &Error) -> Response {
        let status = response.status();
        if status.is_client_error() && status != StatusCode::UNAUTHORIZED {
            let why = error.reason();
            response.extensions_mut().insert(Self {
                reason: why.map_or(error.code.clone(), |why| why.as_str().to_owned()),
                message: error.message.clone(),
                misfit: error.misfit().map(|misfit| misfit.place.clone()),
                passes: why.is_some_and(Refusal::passes_by_itself),
            });
        }
        response
    }
}
pub type HttpResult<T> = std::result::Result<T, HttpError>;
