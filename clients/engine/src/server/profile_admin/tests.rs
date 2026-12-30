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
        ("GET", "/api/v1/logs", false),
        ("POST", "/api/v1/logs?x=1", true),
        ("PUT", "/api/v1/health", true),
        ("GET", "/api/v1/healthz", false),
        ("GET", "/healthz?x=1", false),
        ("POST", "/healthz", true),
        ("GET", "/readyz", false),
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

/// The app and this engine are tested alone, so only this sees that they do not agree.
const ONE: &str = "11111111-2222-4333-8444-555555555555";

#[test]
fn another_computer_is_named_by_its_number_alone() {
    let order = |id: &str| allowed("POST", &format!("/api/v1/computers/{id}/order"), true);
    assert!(order(ONE).is_some());
    for wrong in [
        "",
        "own",
        "../photos",
        "%2e%2e",
        "{11111111-2222-4333-8444-555555555555}",
    ] {
        assert!(order(wrong).is_none(), "{wrong}");
    }
}

#[test]
fn every_route_of_the_app_can_be_asked() {
    let source = include_str!("../../../../desktop/src/main/server/server-routes.ts");
    let list = source.split_once("ROUTES = [").unwrap().1;
    let list = list.split_once(']').unwrap().0;
    let routes: Vec<_> = list
        .split('\'')
        .filter_map(|route| route.split_once(' '))
        .filter(|(method, _)| ["GET", "PUT", "POST"].contains(method))
        .collect();
    assert_eq!(
        routes.len(),
        list.matches(',').count(),
        "every line is read"
    );
    assert!(routes.contains(&("GET", "/health")));
    for (method, path) in routes {
        let path = format!("/api/v1{path}").replace("{id}", ONE);
        assert!(
            allowed(method, &path, method != "GET").is_some(),
            "{method} {path}"
        );
    }
    assert!(source.contains(&format!("VERSION = {{ method: 'GET', path: '{PROBE}' }}")));
    assert!(allowed("GET", PROBE, false).is_some());
    assert!(source.contains(&format!("SCREENS = {{ method: 'GET', path: '{SCREENS}' }}")));
    // What the screen of the profiles may ask for.
    let shared = include_str!("../../../../desktop/tests/fixtures/profile-requests.json");
    let requests: Vec<Value> = serde_json::from_str(shared).unwrap();
    assert!(!requests.is_empty());
    for request in requests {
        let method = request["method"].as_str().unwrap();
        let path = format!("{ROOT}{}", request["path"].as_str().unwrap());
        assert!(
            allowed(method, &path, request["body"].is_object()).is_some(),
            "{method} {path}"
        );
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
async fn the_version_is_asked_without_the_key() {
    let says = json!({"version":"0.00.31","contract":{"number":9,"accepts_from":9}});
    let peer = Peer::start(vec![Reply::Json(200, says.clone())], Uuid::new_v4()).await;
    let version = request("GET", PROBE, None);
    assert_eq!(
        send(&peer.client, &version).await.unwrap(),
        json!({"status":200,"body":says})
    );
    assert!(!peer.observed.lock().unwrap()[0].authenticated);
}

#[tokio::test]
async fn the_app_hears_where_the_screens_open() {
    let nobody = ApiClient::nobody("https://photos.example.com").unwrap();
    let screens = request("GET", SCREENS, None);
    assert_eq!(
        send(&nobody, &screens).await.unwrap(),
        json!({"status":200,"body":{"address":"https://photos.example.com","key":null}})
    );
    // They are no route of the server.
    let with_body = request("GET", SCREENS, Some(json!({})));
    assert!(send(&nobody, &with_body).await.is_err());
    assert!(allowed("GET", SCREENS, false).is_none());
}

#[tokio::test]
async fn an_app_that_is_not_connected_says_so() {
    let list = request("GET", "/api/v1/profiles", None);
    assert_eq!(answer(&list).await.unwrap()["status"], 401);
}
