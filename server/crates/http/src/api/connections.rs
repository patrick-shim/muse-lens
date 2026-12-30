//! A computer asks to be connected and hears what the owner answered. Whoever asks has shown
//! nothing yet, so only the request itself and its key count here.
use super::*;
use crate::base::updates::Updates;
use muselens_core::{
    base::refusals::Refusal,
    computers::{
        connecting::{ConnectionDesk, parse_credential},
        numbers::{Numbers, Offers},
        server_identity::hash_of,
    },
    contracts::computers::{ConnectionAsk, ConnectionState, NumberOffer, NumberOffers},
};

#[derive(Clone)]
pub struct ConnectionsState {
    pub desk: Arc<dyn ConnectionDesk>,
    pub protocol_version: i64,
    /// Only a server that encrypts makes any. Otherwise the route is not there, as before.
    pub offers: Option<Arc<Offers>>,
}
pub fn connections_router(state: ConnectionsState) -> Router {
    let mut router = Router::new();
    if state.offers.is_some() {
        router = router.route("/api/v1/connections/offers", post(offer));
    }
    router
        .route("/api/v1/connections", post(ask))
        .route("/api/v1/connections/{id}", get(answer).delete(withdraw))
        .with_state(state)
}
/// Longest request. The boundary allows no more to a caller without a credential either.
const BODY: usize = 8 * 1024;

async fn offer(State(s): State<ConnectionsState>) -> HttpResult<Response> {
    let made = s.offers.as_ref().and_then(|offers| offers.make());
    let offer = made.map(|(offer, sealed)| NumberOffer {
        offer,
        sealed: hex::encode(sealed),
    });
    Ok(Json(NumberOffers { offer }).into_response())
}
async fn ask(State(s): State<ConnectionsState>, request: Request) -> HttpResult<Response> {
    let asked: ConnectionAsk = body(request, BODY).await?;
    if asked.protocol_version != s.protocol_version {
        return Err(Error::refused(
            Refusal::AppUnsupported,
            "Client protocol version is unsupported.",
        )
        .into());
    }
    let numbers = match (&asked.number, &s.offers) {
        (Some(said), Some(offers)) => {
            let computer = hash_of(&said.number)?;
            // Without the offer only a request that is there already goes on.
            offers.take(said.offer).map(|server| Numbers {
                computer,
                server,
                key: offers.key,
            })
        }
        // Its digits say nothing of the key of this server, so whoever stands between could have
        // made them. A request that is there already goes on.
        (None, Some(_)) => {
            let key = hash_of(&asked.key_sha256)?;
            let reply = s.desk.state(asked.request_id, &key).await?;
            if reply.state == ConnectionState::Expired {
                return Err(Updates::too_old().into());
            }
            return Ok(said(reply));
        }
        (_, None) => None,
    };
    Ok(said(s.desk.ask(&asked, numbers.as_ref()).await?))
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
