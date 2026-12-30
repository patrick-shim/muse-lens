//! Another password for the administrator.
use super::{ApiResult, WebV1State, changing, profiles::body};
use crate::HttpError;
use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
};
use muselens_core::{
    Error,
    contracts::password::{PasswordChange, PasswordChanged},
    setup::admin_password::may_be_new,
};

fn refused(status: StatusCode, code: &'static str, message: &'static str) -> HttpError {
    HttpError::protocol(status, code, message)
}

pub(super) async fn change(
    State(s): State<WebV1State>,
    request: Request,
) -> ApiResult<Json<PasswordChanged>> {
    use crate::sign_in::Attempt;
    let (parts, content) = request.into_parts();
    let admin = changing(&s, &parts.headers).await?;
    let change: PasswordChange = body(&parts.headers, content).await?;
    if change.request_id.is_nil() {
        return Err(Error::invalid("Request validation failed.").into());
    }
    if !may_be_new(&change.new) {
        return Err(refused(
            StatusCode::UNPROCESSABLE_ENTITY,
            "password_too_simple",
            "The new password is too short or cannot be typed.",
        )
        .into());
    }
    // A session alone is not enough: somebody may sit at a screen that was left open.
    match s.sign_in.password(&admin.username, &change.current)? {
        Attempt::Proven(_) => {}
        Attempt::Wrong => {
            return Err(refused(
                StatusCode::FORBIDDEN,
                "wrong_password",
                "The current password is wrong.",
            )
            .into());
        }
        Attempt::Held { .. } => {
            return Err(refused(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                "Too many wrong passwords.",
            )
            .into());
        }
    }
    s.sign_in.change_password(&admin, &change.new).await?;
    Ok(Json(PasswordChanged { changed: true }))
}
