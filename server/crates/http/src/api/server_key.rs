//! Tells a connected computer which key for encryption is that of this server. See
//! `computers/server_identity.rs` in the core for why that can be believed.
use super::*;
use muselens_core::{
    computers::server_identity::{ComputerKeys, SCREENS, ServerKeyHash, hash_of, vouch},
    contracts::computers::{ServerKeyAsk, ServerKeyReply},
};

#[derive(Clone)]
pub struct ServerKeyState {
    pub keys: Arc<dyn ComputerKeys>,
    pub server: ServerKeyHash,
}
pub fn server_key_router(state: ServerKeyState) -> Router {
    Router::new()
        .route("/api/v1/server-key", post(tell))
        .with_state(state)
}
async fn tell(State(s): State<ServerKeyState>, request: Request) -> HttpResult<Response> {
    let asked: ServerKeyAsk = serde_json::from_slice(&whole(request, 1024).await?)
        .map_err(|_| Error::invalid("Request validation failed."))?;
    let nonce = hash_of(&asked.nonce)?;
    let stored = s.keys.stored(asked.agent_id).await.map_err(|error| {
        // The app goes no further without this answer, so it tells its owner what is away.
        let away = error.code == Error::DATABASE_AWAY;
        let mut refusal = HttpError::from(error);
        if away {
            refusal.error.code = Error::DATABASE_AWAY.into();
        }
        refusal
    })?;
    let answer = |stored: &Vec<u8>| hex::encode(vouch(stored, asked.agent_id, &nonce, &s.server));
    // The same for a computer that is not known: who asks has shown nothing yet.
    let reply = Json(ServerKeyReply {
        answers: stored.iter().map(answer).collect(),
    });
    Ok(([(SCREENS, "encrypted")], reply).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use muselens_core::computers::server_identity::{is_vouched, stored_hash};
    use tower::ServiceExt as _;

    const COMPUTER: Uuid = Uuid::from_u128(5);
    const KEY: &str = "iga1.5.of-the-computer";
    struct One;
    #[async_trait::async_trait]
    impl ComputerKeys for One {
        async fn stored(&self, computer: Uuid) -> muselens_core::Result<Vec<Vec<u8>>> {
            if computer.is_nil() {
                return Err(Error::database_away());
            }
            let known = (computer == COMPUTER).then(|| stored_hash(KEY));
            Ok(known.into_iter().collect())
        }
    }
    async fn told(body: String) -> (u16, Vec<u8>) {
        let router = server_key_router(ServerKeyState {
            keys: Arc::new(One),
            server: [9; 32],
        });
        let request = Request::post("/api/v1/server-key").body(Body::from(body));
        let answer = router.oneshot(request.unwrap()).await.unwrap();
        let status = answer.status().as_u16();
        assert_eq!(answer.headers().contains_key(SCREENS), status == 200);
        let body = to_bytes(answer.into_body(), 4096).await.unwrap();
        (status, body.to_vec())
    }
    fn asked(computer: Uuid, nonce: &str) -> String {
        serde_json::json!({"agent_id": computer, "nonce": nonce}).to_string()
    }

    #[tokio::test]
    async fn it_vouches_for_its_key_to_the_computer_that_it_knows() {
        let nonce = "07".repeat(32);
        let (status, body) = told(asked(COMPUTER, &nonce)).await;
        let reply: ServerKeyReply = serde_json::from_slice(&body).unwrap();
        assert_eq!(status, 200);
        assert!(is_vouched(
            KEY,
            COMPUTER,
            &[7; 32],
            &[9; 32],
            &reply.answers
        ));
        assert!(!is_vouched(
            KEY,
            COMPUTER,
            &[7; 32],
            &[8; 32],
            &reply.answers
        ));
        let (status, body) = told(asked(Uuid::from_u128(6), &nonce)).await;
        assert_eq!((status, body.as_slice()), (200, &b"{\"answers\":[]}"[..]));
    }
    #[tokio::test]
    async fn an_app_hears_that_the_database_is_away() {
        let (status, body) = told(asked(Uuid::nil(), &"07".repeat(32))).await;
        assert_eq!(status, 503);
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "database_unavailable");
    }
    #[tokio::test]
    async fn what_is_no_question_is_refused() {
        let long = "07".repeat(600);
        for body in [
            String::new(),
            "{}".into(),
            asked(COMPUTER, "07"),
            asked(COMPUTER, &long),
        ] {
            let (status, _) = told(body.clone()).await;
            assert!((400..500).contains(&status), "{status} {body}");
        }
    }
}
