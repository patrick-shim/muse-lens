//! Connecting this computer.
use super::*;
use crate::{
    app::server_address::ConnectionCode,
    campaign::enrollment::{PendingEnrollment, connect},
};
use muselens_core::base::refusals::Refusal;

#[test]
fn chromium_pending_enrollment_replays_original_browser_request_without_rewriting_context() {
    let runtime = runtime();
    let earlier = *Current::BROWSERS_BEFORE.first().unwrap_or(&BROWSER);
    let mut pending = PendingEnrollment {
        version: 2,
        idempotency_key: Uuid::new_v4(),
        agent_name: "Historical client".into(),
        os_name: Current::NAME.into(),
        browser: earlier.into(),
        app_version: "1.6.28".into(),
        protocol_version: 1,
        architecture: "arm64-original".into(),
        os_version: "original-os".into(),
        processing_model_manifest: runtime.readiness.model_manifest.clone(),
        capabilities: None,
    };
    let original = muselens_core::base::canonical::to_string(&pending).unwrap();
    let code = "fixture-enrollment-code-01234567890123456789";
    let request = pending.request(&runtime, Some(code), None).unwrap();
    let mut expected = json!({"enrollment_code":code,"name":"Historical client","os_name":Current::NAME,
            "app_version":"1.6.28","protocol_version":1,"capabilities":{
                "browser":earlier,"architecture":"arm64-original","os_version":"original-os",
                "client_processing_contracts":[1],"analysis_policy_contracts":[2],"profile_scope_contracts":[1],
                "claim_conflict_reasons":true,"resume_discovery_contracts":[1],"ownership_skip_contracts":[1],
                "post_skip_contracts":[2,1],"content_hashes":["sha256","sha512","blake3"],
                "model_manifests":[runtime.readiness.model_manifest],"analysis_providers":["onnx_cpu"]}});
    // The Windows engine did not advertise these before the engines were joined.
    if cfg!(windows) {
        let sent = expected["capabilities"].as_object_mut().unwrap();
        sent.remove("claim_conflict_reasons");
        sent.remove("post_skip_contracts");
    }
    assert_eq!(request, expected);
    assert_eq!(
        muselens_core::base::canonical::to_string(&pending).unwrap(),
        original
    );
    assert!(!original.contains("capabilities"));
    // A file of this engine repeats what it sent, whatever a later one advertises.
    let sent = json!({"browser":earlier,"architecture":"arm64-original","os_version":"original-os","earlier":[1]});
    pending.capabilities = sent.as_object().cloned();
    let stored: PendingEnrollment =
        serde_json::from_str(&muselens_core::base::canonical::to_string(&pending).unwrap())
            .unwrap();
    assert_eq!(
        stored.request(&runtime, Some(code), None).unwrap()["capabilities"],
        sent
    );
    pending.capabilities = None;
    assert_eq!(runtime.heartbeat()["capabilities"]["browser"], BROWSER);
    pending.browser = BROWSER.into();
    assert_eq!(
        pending.request(&runtime, Some(code), None).unwrap()["capabilities"]["browser"],
        BROWSER
    );
    pending.browser = "edge".into();
    assert!(pending.request(&runtime, Some(code), None).is_err());
}

/// The owner takes this computer out on the server, or the server gets another address. With a
/// new code the app is connected again, whatever it still has of the connection before.
#[tokio::test]
async fn a_new_code_always_connects() {
    const SECRET: &str = "fixture-enrollment-code-01234567890123456789";
    let runtime = runtime();
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path().canonicalize().unwrap().join("client");
    bootstrap::private_directory(&parent, true).unwrap();
    let path = parent.join("bootstrap.toml");
    let key = |agent: Uuid| format!("iga1.{agent}.{}", "f".repeat(48));
    let removed = || {
        let body = json!({"code":"invalid_agent_credential","message":"Not known."});
        Reply::Json(401, body)
    };
    let new = |agent: Uuid| {
        Reply::Json(
            201,
            json!({"agent_id":agent,"agent_token":key(agent),"protocol_version":1}),
        )
    };
    let known = || {
        let now = "2026-12-28T00:00:00Z";
        let body = json!({"agent_status":"online","protocol_version":1,"server_time":now});
        Reply::Json(200, body)
    };
    let comes = async |replies: Vec<Reply>, agent: Uuid| {
        let peer = Peer::start(replies, agent).await;
        let code = ConnectionCode {
            server: peer.origin.clone(),
            secret: SECRET,
        };
        let ended = connect(&path, &parent, &runtime, Some(code), None).await;
        let connection = bootstrap::load(&path).unwrap();
        assert_eq!(connection.control_plane.agent_id, agent);
        assert_eq!(connection.control_plane.api_url, peer.origin);
        assert_eq!(bootstrap::token(&connection).unwrap(), key(agent));
        assert!(!parent.join("enrollment-pending.json").exists());
        ended.unwrap()["enrollments"]
    };
    let first = Uuid::new_v4();
    assert_eq!(comes(vec![new(first)], first).await, 1);
    // The same computer at another address of the server stays who it was.
    assert_eq!(comes(vec![known()], first).await, 0);
    // The server does not know it any more.
    let second = Uuid::new_v4();
    assert_eq!(comes(vec![removed(), new(second)], second).await, 1);
    // The app ended between its two files, or one of them was lost.
    bootstrap::remove_private(&parent.join("agent.token")).unwrap();
    let third = Uuid::new_v4();
    assert_eq!(comes(vec![new(third)], third).await, 1);
    // Without a code nothing is given up.
    let peer = Peer::start(vec![removed()], third).await;
    let mut there = bootstrap::load(&path).unwrap();
    there.control_plane.api_url.clone_from(&peer.origin);
    let text = toml::to_string(&there).unwrap();
    bootstrap::atomic_private(&path, text.as_bytes(), true).unwrap();
    let refused = connect(&path, &parent, &runtime, None, None).await;
    assert_eq!(refused.unwrap_err().kind, Kind::Authentication);
    assert_eq!(
        bootstrap::token(&bootstrap::load(&path).unwrap()).unwrap(),
        key(third)
    );
}

/// Otherwise the same request would be repeated with every new code.
#[tokio::test]
async fn a_request_that_the_server_never_takes_is_not_kept() {
    let mut runtime = runtime();
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path().canonicalize().unwrap().join("client");
    bootstrap::private_directory(&parent, true).unwrap();
    let pending = parent.join("enrollment-pending.json");
    let connects = async |runtime: &Runtime, replies: Vec<Reply>| {
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let code = ConnectionCode {
            server: peer.origin.clone(),
            secret: "fixture-enrollment-code-01234567890123456789",
        };
        let path = parent.join("bootstrap.toml");
        let ended = connect(&path, &parent, runtime, Some(code), None).await;
        peer.finish().await;
        ended.unwrap_err()
    };
    let name = std::mem::replace(&mut runtime.name, "one\ntwo".into());
    let error = connects(&runtime, vec![]).await;
    // It is named, and it is no answer of the server.
    assert_eq!(error.misfit(), Some("EnrollmentRequest:together"));
    assert!(!error.is_unread() && !pending.exists());
    runtime.name = name;
    let refused = Refusal::RequestInvalid;
    let error = connects(&runtime, vec![Reply::Refused(422, refused)]).await;
    assert!(error.definite() && !pending.exists());
    // The code is used up by this very request, so only it can still get the answer.
    let error = connects(&runtime, vec![Reply::Json(201, json!({"agent_id":1}))]).await;
    assert!(error.is_unread() && pending.exists());
}

/// The first try may have reached the server, so it is repeated. One that cannot be sent, or that
/// has another name, would stand in the way of every later one.
#[tokio::test]
async fn a_request_of_before_is_repeated_and_never_in_the_way_of_another() {
    let mut runtime = runtime();
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path().canonicalize().unwrap().join("client");
    bootstrap::private_directory(&parent, true).unwrap();
    let pending = parent.join("enrollment-pending.json");
    let mut connects = async |name: &str, given: Option<&str>, reply: Reply| {
        runtime.name = name.into();
        let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
        let code = ConnectionCode {
            server: peer.origin.clone(),
            secret: "fixture-enrollment-code-01234567890123456789",
        };
        let path = parent.join("bootstrap.toml");
        let ended = connect(&path, &parent, &runtime, Some(code), given).await;
        let asked = peer.finish().await.pop().unwrap();
        (ended, asked.idempotency.unwrap(), asked.body)
    };
    let lost = || Reply::Raw(503, "application/json", b"");
    let (ended, first, body) = connects("One", Some("One"), lost()).await;
    assert!(ended.is_err() && pending.exists());
    let (_, again, same) = connects("One", Some("One"), lost()).await;
    assert_eq!((again, same), (first.clone(), body));
    let (_, other, body) = connects("Two", Some("Two"), lost()).await;
    assert_ne!(other, first);
    assert_eq!(body["name"], "Two");
    // An earlier app kept a name that the server never takes, or something that is no request.
    let kept = std::fs::read_to_string(&pending).unwrap();
    for left in [kept.replace("Two", "one\\ntwo"), "{}".to_owned()] {
        assert_ne!(left, kept);
        bootstrap::atomic_private(&pending, left.as_bytes(), true).unwrap();
        let (_, anew, body) = connects("Three", None, lost()).await;
        assert_ne!(anew, other);
        assert_eq!(body["name"], "Three");
        assert!(std::fs::read_to_string(&pending).unwrap().contains(&anew));
    }
}
