//! What the app shows and changes on the server itself: its profiles, how many captions are
//! missing, which photos are saved, how fast is collected, the settings of this computer, its name
//! and that it is connected, which profiles it collects from by itself, the pictures of the profiles, which version answers and where its screens open. The lines of its log go the same way. One request in, the answer of the server out. The key of
//! this computer never leaves the engine, and nothing but these routes can be asked.
use crate::{
    app::bootstrap,
    base::error::{Error, Kind, Result},
    server::api::{ApiClient, PROBE},
};
use reqwest::Method;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

const ROOT: &str = "/api/v1/profiles";
const HEALTH: &str = "/api/v1/health";
const COMPUTERS: &str = "/api/v1/computers";
const OWN_NAME: &str = "/api/v1/computers/own/name";
const LEAVE: &str = "/api/v1/computers/own/disconnect";
const STATE: &str = "/api/v1/computers/own/state";
const CAPTIONS: &str = "/api/v1/captions";
const CHOICE: &str = "/api/v1/photo-choice";
const SPEED: &str = "/api/v1/speed";
const SETTINGS: &str = "/api/v1/settings";
const LOGS: &str = "/api/v1/logs";
const CHOSEN: &str = "/api/v1/chosen";
const PASSED: &str = "/api/v1/chosen/passed";
const LEFT: &str = "/api/v1/chosen/left";
const PICKED: &str = "/api/v1/chosen/now";
const NEXT: &str = "/api/v1/rota/next";
const FACES: &str = "/api/v1/faces";
const PICTURES: &str = "/api/v1/faces/pictures";
/// No route: where the screens of the server open, and the key that has to answer there.
const SCREENS: &str = "screens";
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

/// Whether it asks another computer for something. A computer is known by its number alone.
fn orders(path: &str) -> bool {
    path.strip_prefix(COMPUTERS)
        .and_then(|rest| rest.strip_prefix('/')?.strip_suffix("/order"))
        .is_some_and(|id| uuid::Uuid::try_parse(id).is_ok_and(|one| one.to_string() == id))
}

/// The method, if this is a request of a screen of the app.
fn allowed(method: &str, path: &str, has_body: bool) -> Option<Method> {
    match (method, path, has_body) {
        (
            "GET",
            PROBE | HEALTH | COMPUTERS | CAPTIONS | CHOICE | SPEED | SETTINGS | CHOSEN | FACES,
            false,
        ) => {
            return Some(Method::GET);
        }
        ("PUT", CHOICE | SPEED | SETTINGS | CHOSEN | PICKED | OWN_NAME | STATE, true) => {
            return Some(Method::PUT);
        }
        ("POST", LOGS | PASSED | LEFT | NEXT | LEAVE | PICTURES, true) => {
            return Some(Method::POST);
        }
        ("POST", _, true) if orders(path) => return Some(Method::POST),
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
    if (&*request.method, &*request.path, &request.body) == ("GET", SCREENS, &None) {
        return said(async {
            let (address, key) = client.screens().await?;
            let key = key.map(hex::encode);
            Ok((200, json!({"address":address,"key":key})))
        })
        .await;
    }
    let method = allowed(&request.method, &request.path, request.body.is_some())
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    said(client.relay(method, &request.path, request.body.as_ref())).await
}
async fn said(answer: impl Future<Output = Result<(u16, Value)>>) -> Result<Value> {
    // Status 0 says that no answer came, which is not the same as a refusal.
    Ok(match tokio::time::timeout(PATIENCE, answer).await {
        Ok(Ok((status, body))) => json!({"status":status,"body":body}),
        Ok(Err(error)) if error.kind == Kind::Protocol => return Err(error),
        // Refused before the request itself went out.
        Ok(Err(Error {
            status: Some(status),
            code: Some(code),
            ..
        })) => json!({"status":status,"body":{"code":code}}),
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
mod tests;
