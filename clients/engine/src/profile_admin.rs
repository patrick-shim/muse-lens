//! What the app shows and changes on the server itself: its profiles, how many captions are
//! missing, which photos are saved and how fast is collected. One request in, the answer of the server out. The key
//! of this computer never leaves the engine, and nothing but these routes can be asked.
use crate::{
    api::ApiClient,
    bootstrap,
    error::{Error, Kind, Result},
};
use reqwest::Method;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

const ROOT: &str = "/api/v1/profiles";
const CAPTIONS: &str = "/api/v1/captions";
const CHOICE: &str = "/api/v1/photo-choice";
const SPEED: &str = "/api/v1/speed";
const STEPS: [&str; 5] = ["pause", "resume", "archive", "restore", "priority"];
const RETRY: &str = "skipped/retry";
/// Longest wait for an answer. The screen repeats a change as the same request.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub bootstrap: PathBuf,
    pub method: String,
    pub path: String,
    pub body: Option<Value>,
}

/// The method, if this is a request of a screen of the app.
fn allowed(method: &str, path: &str, has_body: bool) -> Option<Method> {
    match (method, path, has_body) {
        ("GET", CAPTIONS | CHOICE | SPEED, false) => return Some(Method::GET),
        ("PUT", CHOICE | SPEED, true) => return Some(Method::PUT),
        _ => {}
    }
    let rest = path.strip_prefix(ROOT)?;
    let id = |text: &str| {
        text.parse::<i64>()
            .is_ok_and(|id| id > 0 && id.to_string() == text)
    };
    match (method, has_body) {
        // The posts that were skipped.
        ("GET", false) if rest.starts_with('/') => {
            let (profile, list) = rest.strip_prefix('/')?.split_once('/')?;
            let page = list.strip_prefix("skipped")?;
            let cursor = page.strip_prefix("?cursor=");
            (id(profile) && (page.is_empty() || cursor.is_some_and(id))).then_some(Method::GET)
        }
        ("GET", false) => {
            let query = rest.strip_prefix('?').unwrap_or(rest);
            let plain = query
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"=&%+-_.*".contains(&b));
            ((rest.is_empty() || rest.starts_with('?')) && plain && path.len() <= 2048)
                .then_some(Method::GET)
        }
        ("POST", true) if rest.is_empty() => Some(Method::POST),
        ("PUT", true) => id(rest.strip_prefix('/')?).then_some(Method::PUT),
        ("POST", true) => {
            let (profile, step) = rest.strip_prefix('/')?.split_once('/')?;
            (id(profile) && (STEPS.contains(&step) || step == RETRY)).then_some(Method::POST)
        }
        _ => None,
    }
}

async fn send(client: &ApiClient, request: &Request) -> Result<Value> {
    let method = allowed(&request.method, &request.path, request.body.is_some())
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let answer = client.relay(method, &request.path, request.body.as_ref());
    // Status 0 says that no answer came, which is not the same as a refusal.
    Ok(match tokio::time::timeout(PATIENCE, answer).await {
        Ok(Ok((status, body))) => json!({"status":status,"body":body}),
        Ok(Err(error)) if error.kind == Kind::Protocol => return Err(error),
        _ => json!({"status":0,"body":null}),
    })
}

/// The answer as the screen reads it: the HTTP status and the body.
pub async fn answer(request: &Request) -> Result<Value> {
    let client = bootstrap::load(&request.bootstrap).and_then(|b| ApiClient::enrolled(&b));
    match client {
        Ok(client) => send(&client, request).await,
        // The app is not connected to the server yet, or its key cannot be read.
        Err(_) => Ok(json!({"status":401,"body":{"code":"app_not_connected"}})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{Peer, Reply};
    use uuid::Uuid;

    fn request(method: &str, path: &str, body: Option<Value>) -> Request {
        Request {
            bootstrap: PathBuf::new(),
            method: method.into(),
            path: path.into(),
            body,
        }
    }

    #[test]
    fn only_the_routes_of_the_screens_can_be_asked() {
        for (method, path, body) in [
            ("GET", "/api/v1/profiles", false),
            ("GET", "/api/v1/captions", false),
            ("GET", "/api/v1/photo-choice", false),
            ("PUT", "/api/v1/photo-choice", true),
            ("GET", "/api/v1/speed", false),
            ("PUT", "/api/v1/speed", true),
            (
                "GET",
                "/api/v1/profiles?q=%ED%95%98+a&state=on&cursor=-3.1.2",
                false,
            ),
            ("POST", "/api/v1/profiles", true),
            ("PUT", "/api/v1/profiles/7", true),
            ("POST", "/api/v1/profiles/7/archive", true),
            ("POST", "/api/v1/profiles/7/priority", true),
            ("GET", "/api/v1/profiles/7/skipped", false),
            ("GET", "/api/v1/profiles/7/skipped?cursor=12", false),
            ("POST", "/api/v1/profiles/7/skipped/retry", true),
        ] {
            assert!(allowed(method, path, body).is_some(), "{method} {path}");
        }
        for (method, path, body) in [
            ("GET", "/api/v1/profiles/7", false),
            ("GET", "/api/v1/profilesx", false),
            ("GET", "/api/v1/profiles/7/skipped?cursor=x", false),
            ("GET", "/api/v1/profiles/7/skipped/retry", false),
            ("GET", "/api/v1/profiles/x/skipped", false),
            ("POST", "/api/v1/profiles/7/skipped", true),
            ("GET", "/api/v1/captions?x=1", false),
            ("POST", "/api/v1/photos/7/caption/claim", true),
            ("GET", "/api/v1/photo-choice", true),
            ("POST", "/api/v1/speed", true),
            ("GET", "/api/v1/profiles?q=a#b", false),
            ("GET", "/api/v1/profiles/../agents", false),
            ("DELETE", "/api/v1/profiles/7", true),
            ("POST", "/api/v1/profiles", false),
            ("POST", "/api/v1/profiles/7/delete", true),
            ("POST", "/api/v1/profiles/07/pause", true),
            ("POST", "/api/v1/profiles/-7/pause", true),
            ("POST", "/api/v1/profiles/7/pause/x", true),
            ("POST", "/api/v1/profiles/7/pause?x=1", true),
            ("POST", "/api/v1/jobs/claim", true),
            ("PUT", "/api/v1/profiles", true),
        ] {
            assert!(allowed(method, path, body).is_none(), "{method} {path}");
        }
    }

    #[tokio::test]
    async fn a_refusal_reaches_the_screen_as_the_server_said_it() {
        let refusal =
            json!({"code":"profile_changed","message":"m","retryable":false,"profile":{"id":7}});
        let peer = Peer::start(
            vec![
                Reply::Json(409, refusal.clone()),
                Reply::Raw(404, "text/plain", b"Not found"),
                Reply::Disconnect,
            ],
            Uuid::new_v4(),
        )
        .await;
        let change = json!({"request_id":Uuid::new_v4(),"version":3});
        let archive = request("POST", "/api/v1/profiles/7/archive", Some(change.clone()));
        assert_eq!(
            send(&peer.client, &archive).await.unwrap(),
            json!({"status":409,"body":refusal})
        );
        // A server from before these routes, and one that went away.
        let list = request("GET", "/api/v1/profiles", None);
        assert_eq!(
            send(&peer.client, &list).await.unwrap(),
            json!({"status":404,"body":null})
        );
        assert_eq!(
            send(&peer.client, &list).await.unwrap(),
            json!({"status":0,"body":null})
        );
        let claim = request("POST", "/api/v1/jobs/claim", Some(json!({})));
        assert!(send(&peer.client, &claim).await.is_err());
        let observed = peer.observed.lock().unwrap();
        assert!(observed[0].authenticated);
        assert_eq!(observed[0].body, change);
    }

    #[tokio::test]
    async fn an_app_that_is_not_connected_says_so() {
        let list = request("GET", "/api/v1/profiles", None);
        assert_eq!(answer(&list).await.unwrap()["status"], 401);
    }
}
