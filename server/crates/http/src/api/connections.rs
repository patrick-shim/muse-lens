//! A computer asks to be connected and hears what the owner answered. Whoever asks has shown
//! nothing yet, so only the request itself and its key count here.
use super::*;
use muselens_core::{
    base::refusals::Refusal,
    computers::connecting::{ConnectionDesk, parse_credential},
    contracts::computers::ConnectionAsk,
};

#[derive(Clone)]
pub struct ConnectionsState {
    pub desk: Arc<dyn ConnectionDesk>,
    pub protocol_version: i64,
}
pub fn connections_router(state: ConnectionsState) -> Router {
    Router::new()
        .route("/api/v1/connections", post(ask))
        .route("/api/v1/connections/{id}", get(answer).delete(withdraw))
        .with_state(state)
}
/// Longest request. The boundary allows no more to a caller without a credential either.
const BODY: usize = 8 * 1024;

async fn ask(State(s): State<ConnectionsState>, request: Request) -> HttpResult<Response> {
    let asked: ConnectionAsk = body(request, BODY).await?;
    if asked.protocol_version != s.protocol_version {
        return Err(Error::refused(
            Refusal::AppUnsupported,
            "Client protocol version is unsupported.",
        )
        .into());
    }
    Ok(said(s.desk.ask(&asked).await?))
}
async fn answer(
    State(s): State<ConnectionsState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let key = own(id, &request)?;
    Ok(said(s.desk.state(id, &key).await?))
}
async fn withdraw(
    State(s): State<ConnectionsState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let key = own(id, &request)?;
    Ok(said(s.desk.withdraw(id, &key).await?))
}
/// The hash of the key that only the computer with this request has.
fn own(id: Uuid, request: &Request) -> HttpResult<[u8; 32]> {
    let supplied = header(request.headers(), "authorization")
        .map_err(|_| HttpError::from(Error::unauthorized("Computer credential is required.")))?;
    let (named, key) = parse_credential(security::bearer_token(Some(supplied))?)?;
    if named != id {
        return Err(Error::unauthorized("The credential belongs to another request.").into());
    }
    Ok(key.hash())
}
