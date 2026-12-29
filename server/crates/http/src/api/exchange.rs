//! What every call shares: who asks, the key of a change, a checked body, the answer.
use super::*;
use muselens_core::computers::connecting::parse_credential;
use muselens_core::contracts::read_answer;
use muselens_core::photos::media::AssetReceiptSnapshot;
use serde::Serialize;

/// `place`: which header or part of the request, for the log.
pub(super) fn invalid(place: &str) -> HttpError {
    Error::invalid("Request validation failed.")
        .at_misfit(format!("{place}:invalid"), false)
        .into()
}
pub(super) fn header<'a>(headers: &'a HeaderMap, name: &str) -> HttpResult<&'a str> {
    let wrong = || invalid(&format!("header.{name}"));
    let mut values = headers.get_all(name).iter();
    let first = values.next().ok_or_else(wrong)?;
    if values.next().is_some() {
        return Err(wrong());
    }
    first.to_str().map_err(|_| wrong())
}
pub(super) fn parsed_header<T: FromStr>(headers: &HeaderMap, name: &str) -> HttpResult<T> {
    header(headers, name)?
        .parse()
        .map_err(|_| invalid(&format!("header.{name}")))
}
pub(super) fn key(headers: &HeaderMap) -> HttpResult<Uuid> {
    if !headers.contains_key("idempotency-key") {
        return Err(HttpError::protocol(
            StatusCode::BAD_REQUEST,
            "missing_idempotency_key",
            "Idempotency-Key is required.",
        ));
    }
    parsed_header(headers, "idempotency-key")
}
pub(super) async fn agent(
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
    let id = match parse_credential(token) {
        // It names the request with which the computer came. The database knows whose key it is.
        Ok(_) => parsed_header(headers, "x-agent-id")
            .map_err(|_| HttpError::from(Error::unauthorized("Agent identity is required.")))?,
        Err(_) => security::parse_agent_token(token)?,
    };
    if expected.is_some_and(|expected| expected != id) {
        return Err(Error::unauthorized("Agent credential does not match route identity.").into());
    }
    Ok(agents.authenticate_agent(id, token, mode).await?)
}
pub(super) async fn body<T: Validate>(request: Request, maximum: usize) -> HttpResult<T> {
    if let Some(content_type) = request.headers().get("content-type")
        && content_type
            .to_str()
            .ok()
            .and_then(|s| s.split(';').next())
            .is_none_or(|s| s.trim() != "application/json")
    {
        return Err(invalid("header.content-type"));
    }
    Ok(T::decode_json(&whole(request, maximum).await?)?)
}
/// The body of a request that is not too large.
pub(super) async fn whole(request: Request, maximum: usize) -> HttpResult<Bytes> {
    to_bytes(request.into_body(), maximum).await.map_err(|_| {
        HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            format!("Request body exceeds the configured limit of {maximum} bytes."),
        )
    })
}
/// An app refuses an answer that breaks the contract as a whole, so every test that gets here
/// fails for one. A server in use says so in its log, and the app gets it as it is.
fn note<T>(checked: Result<(), Error>) {
    let Err(error) = checked else { return };
    let misfit = error.misfit().map(|misfit| misfit.place.as_str());
    tracing::error!(
        event = "answer_breaks_contract",
        misfit,
        "An answer breaks the contract"
    );
    debug_assert!(false, "{} breaks the contract", std::any::type_name::<T>());
}
fn checked<T: Serialize>(answer: T, check: fn(&T) -> Result<(), Error>) -> Response {
    note::<T>(check(&answer));
    Json(answer).into_response()
}
pub(super) fn said<T: Validate>(answer: T) -> Response {
    checked(answer, T::validate)
}
pub(super) fn receipt(answer: AssetReceiptSnapshot) -> Response {
    checked(answer, AssetReceiptSnapshot::validate)
}
pub(super) fn response<T: Validate>(reply: MutationReply<T>) -> HttpResult<Response> {
    match reply {
        MutationReply::Fresh(value) => Ok(said(value)),
        MutationReply::Replayed(replay) => replayed::<T>(replay),
    }
}
pub(super) fn receipt_response(reply: MutationReply<AssetReceiptSnapshot>) -> HttpResult<Response> {
    match reply {
        MutationReply::Fresh(value) => Ok(receipt(value)),
        MutationReply::Replayed(replay) => {
            let read = read_answer::<AssetReceiptSnapshot>(replay.body.clone());
            note::<AssetReceiptSnapshot>(read.and_then(|answer| answer.validate()));
            again(replay)
        }
    }
}
/// The answer that the same request got before, perhaps from another server.
pub(super) fn replayed<T: Validate>(replay: ReplayResponse) -> HttpResult<Response> {
    note::<T>(T::decode(replay.body.clone()).map(drop));
    again(replay)
}
fn again(replay: ReplayResponse) -> HttpResult<Response> {
    let status = StatusCode::from_u16(replay.status)
        .map_err(|_| Error::internal("Stored response status is invalid."))?;
    Ok((status, Json(replay.body)).into_response())
}
