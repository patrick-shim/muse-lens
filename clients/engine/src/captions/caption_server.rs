//! What the caption program asks of the server, with the key of this computer.
use crate::{
    app::bootstrap::Bootstrap,
    base::{
        error::{Error, Kind, Result},
        hash::hash_bytes,
    },
    server::api::ApiClient,
};
use muselens_core::{
    base::retry::Backoff,
    captions::training::Outcome,
    contracts::{
        JsonSchema,
        captions::{
            CaptionClaimWish, CaptionClaimed, CaptionEnd, CaptionFinish, CaptionFinished,
            CaptionOffers,
        },
        read_answer,
        web::PhotoChoiceState,
    },
    photos::media::ByteIdentity,
};
use reqwest::Method;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::time::Duration;
use uuid::Uuid;

/// An answer that was lost is asked for again. The claim of the photo lasts longer.
const TRIES: u32 = 7;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// It cannot be reached, or does not know this computer or these routes. With the reason.
    Away(&'static str),
    /// It is there and gives out no photos now: it is about to be replaced or without its
    /// archive.
    Rests,
    /// It answered, and this program could not read it. With the field that does not fit.
    Unread(String),
    /// It answered with something else.
    Failed,
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Away(reason) => write!(f, "The caption program cannot use the server: {reason}"),
            Self::Rests => f.write_str("The server gives out no photos now."),
            Self::Unread(place) => {
                write!(f, "An answer of the server could not be read: {place}")
            }
            Self::Failed => f.write_str("The server refused a request for captions."),
        }
    }
}
impl std::error::Error for Refusal {}
type Asked<T> = std::result::Result<T, Refusal>;

pub struct CaptionServer {
    client: ApiClient,
    first_wait: Duration,
}
impl CaptionServer {
    pub fn enrolled(bootstrap: &Bootstrap) -> Result<Self> {
        Ok(Self::of(ApiClient::enrolled(bootstrap)?))
    }
    fn of(client: ApiClient) -> Self {
        Self {
            client,
            first_wait: Duration::from_secs(1),
        }
    }

    /// Which photos the owner keeps.
    pub async fn photo_choice(&self) -> Asked<PhotoChoiceState> {
        self.ask(Method::GET, "/api/v1/photo-choice", None).await
    }
    /// The next photos that wait for a caption, newest first.
    pub async fn waiting(&self, before: i64) -> Asked<CaptionOffers> {
        let path = format!("/api/v1/captions/waiting?before={before}");
        self.ask(Method::GET, &path, None).await
    }
    /// Of them those that the owner asked for. A server from before this refuses the question.
    pub async fn asked(&self, before: i64) -> Asked<CaptionOffers> {
        let path = format!("/api/v1/captions/waiting?asked=true&before={before}");
        self.ask(Method::GET, &path, None).await
    }
    /// The bytes of a photo, or `None` when the archive no longer has exactly these.
    pub async fn photo(&self, id: i64, identity: &ByteIdentity) -> Asked<Option<Vec<u8>>> {
        let path = format!("/api/v1/photos/{id}/file");
        let (status, bytes) = self.client.photo(&path).await.map_err(away)?;
        match status {
            200 => {
                let same = hash_bytes(&bytes).is_ok_and(|hashes| hashes == *identity);
                Ok(same.then_some(bytes))
            }
            // The server says so about this photo alone.
            404 | 500 => Ok(None),
            status => Err(refused(status)),
        }
    }
    pub async fn claim(&self, id: i64, writer: &CaptionClaimWish) -> Asked<Option<Uuid>> {
        let path = format!("/api/v1/photos/{id}/caption/claim");
        let body = content(writer)?;
        let claimed: CaptionClaimed = self.ask(Method::POST, &path, Some(&body)).await?;
        Ok(claimed.ticket)
    }
    /// It means the same when it is said twice, so a server that starts again in this moment
    /// costs no caption.
    pub async fn finish(&self, id: i64, ticket: Uuid, outcome: &Outcome) -> Asked<CaptionEnd> {
        let path = format!("/api/v1/photos/{id}/caption/finish");
        let outcome = outcome.clone();
        let body = content(&CaptionFinish { ticket, outcome })?;
        let mut waits = Backoff::new(self.first_wait, self.first_wait * 16);
        loop {
            let answer: Asked<CaptionFinished> = self.ask(Method::POST, &path, Some(&body)).await;
            let lost = matches!(answer, Err(Refusal::Away("no_answer") | Refusal::Rests));
            let wait = waits.next_delay();
            if !lost || waits.failures() == TRIES {
                return answer.map(|finished| finished.ended);
            }
            tokio::time::sleep(wait).await;
        }
    }

    async fn ask<T: DeserializeOwned + JsonSchema>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Asked<T> {
        let (status, answer) = self.client.relay(method, path, body).await.map_err(away)?;
        if status != 200 {
            return Err(refused(status));
        }
        read_answer(answer).map_err(|error| {
            let place = error.misfit().map_or("answer", |misfit| &misfit.place);
            Refusal::Unread(place.to_owned())
        })
    }
}
fn content(value: &impl Serialize) -> Asked<Value> {
    serde_json::to_value(value).map_err(|_| Refusal::Failed)
}
fn away(error: Error) -> Refusal {
    match error.kind {
        Kind::Transport => Refusal::Away("no_answer"),
        Kind::Authentication => Refusal::Away("not_accepted"),
        _ => Refusal::Failed,
    }
}
fn refused(status: u16) -> Refusal {
    match status {
        401 | 403 => Refusal::Away("not_accepted"),
        // A server from before these routes.
        404 => Refusal::Away("server_too_old"),
        // Its front answers so while the server behind it starts.
        502 | 504 => Refusal::Away("no_answer"),
        503 => Refusal::Rests,
        _ => Refusal::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{Peer, Reply};
    use serde_json::json;

    async fn server(replies: Vec<Reply>) -> (CaptionServer, Peer) {
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let server = CaptionServer {
            client: peer.client.clone(),
            first_wait: Duration::from_millis(1),
        };
        (server, peer)
    }

    #[tokio::test]
    async fn a_photo_is_offered_read_claimed_and_finished() {
        let bytes = b"a photo".to_vec();
        let identity = hash_bytes(&bytes).unwrap();
        let ticket = Uuid::new_v4();
        let archive = Uuid::new_v4();
        let offer = json!({"photo":9,"identity":identity,"person_checked":true});
        let (server, peer) = server(vec![
            Reply::Json(200, json!({"archive":archive,"photos":[offer]})),
            Reply::Photo(identity.sha256.clone(), bytes.clone()),
            Reply::Json(200, json!({"ticket":ticket})),
            Reply::Json(200, json!({"ended":"saved"})),
        ])
        .await;
        let page = server.waiting(10).await.unwrap();
        assert_eq!((page.archive, page.photos[0].photo), (archive, 9));
        assert_eq!(page.photos[0].request, None);
        let photo = server.photo(9, &page.photos[0].identity).await;
        assert_eq!(photo.unwrap(), Some(bytes));
        let writer = CaptionClaimWish {
            provider: "ollama".into(),
            model: "m".into(),
            recipe: "r".into(),
        };
        assert_eq!(server.claim(9, &writer).await.unwrap(), Some(ticket));
        let outcome = Outcome::Caption("Text.".into());
        let ended = server.finish(9, ticket, &outcome).await.unwrap();
        assert_eq!(ended, CaptionEnd::Saved);
        let seen = peer.observed.lock().unwrap();
        assert!(seen.iter().all(|request| request.authenticated));
        let paths: Vec<_> = seen.iter().map(|request| request.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/api/v1/captions/waiting?before=10",
                "/api/v1/photos/9/file",
                "/api/v1/photos/9/caption/claim",
                "/api/v1/photos/9/caption/finish"
            ]
        );
        assert_eq!(
            seen[3].body,
            json!({"ticket":ticket,"outcome":{"caption":"Text."}})
        );
    }

    #[tokio::test]
    async fn a_lost_answer_is_asked_for_again_and_a_refusal_is_not() {
        let refused = Outcome::Refused {
            reason: "late".into(),
        };
        let (one, peer) = server(vec![
            Reply::Disconnect,
            Reply::Json(502, json!({})),
            Reply::Json(503, json!({})),
            Reply::Json(200, json!({"ended":"rejected"})),
        ])
        .await;
        let ended = one.finish(1, Uuid::new_v4(), &refused).await;
        assert_eq!(ended, Ok(CaptionEnd::Rejected));
        assert_eq!(peer.observed.lock().unwrap().len(), 4);
        for (status, refusal) in [
            (401, Refusal::Away("not_accepted")),
            (404, Refusal::Away("server_too_old")),
            (422, Refusal::Failed),
            (
                200,
                Refusal::Unread("CaptionFinished.ended:required".into()),
            ),
        ] {
            let (one, _peer) = server(vec![Reply::Json(status, json!({}))]).await;
            let ended = one.finish(1, Uuid::new_v4(), &refused).await;
            assert_eq!(ended, Err(refusal), "{status}");
        }
    }

    #[tokio::test]
    async fn other_bytes_are_not_the_photo() {
        let identity = hash_bytes(b"a photo").unwrap();
        let other = b"another".to_vec();
        let (one, _peer) = server(vec![
            Reply::Photo(hash_bytes(&other).unwrap().sha256, other),
            Reply::Json(404, json!({"code":"photo_changed"})),
            Reply::Json(503, json!({})),
        ])
        .await;
        assert_eq!(one.photo(1, &identity).await, Ok(None));
        assert_eq!(one.photo(1, &identity).await, Ok(None));
        assert_eq!(one.photo(1, &identity).await, Err(Refusal::Rests));
    }
}
