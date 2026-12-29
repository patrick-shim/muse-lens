use super::*;
use muselens_media::base::bytes::hash_bytes;
use std::os::unix::fs::PermissionsExt;

#[test]
fn maintained_api_documentation_lists_every_registered_route() {
    let documentation = include_str!("../../../../API.md");
    for (method, path) in ROUTES {
        let row_prefix = format!("| `{method}` | `{path}` |");
        assert!(
            documentation.contains(&row_prefix),
            "API.md is missing {method} {path}"
        );
    }
}

#[tokio::test]
async fn raw_post_seal_transport_rejects_nested_and_escaped_duplicate_keys() {
    let request = |text: &str| {
        Request::builder()
            .header("content-type", "application/json")
            .body(Body::from(text.to_owned()))
            .unwrap()
    };
    let valid = r#"{"run_id":"11111111-1111-4111-8111-111111111111","lease_token":"01234567890123456789012345678901","fence_generation":1,"slides":[{"slide_index":1,"stable_key":"observed:1","kind":"photo"}]}"#;
    assert_eq!(
        body::<PostSealRequest>(request(valid), 1_048_576)
            .await
            .unwrap()
            .slides
            .len(),
        1
    );
    for raw in [
        valid.replace(
            "\"fence_generation\":1",
            "\"fence_generation\":2,\"fence_generation\":1",
        ),
        valid.replace("\"slide_index\":1", "\"slide_index\":2,\"slide_index\":1"),
        valid.replace(
            "\"kind\":\"photo\"",
            "\"kind\":\"photo\",\"k\\u0069nd\":\"photo\"",
        ),
    ] {
        let error = body::<PostSealRequest>(request(&raw), 1_048_576)
            .await
            .err()
            .unwrap();
        assert_eq!(
            error.into_response().status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}
#[tokio::test]
async fn post_seal_transport_retains_media_type_and_body_size_limits() {
    let request = Request::builder()
        .header("content-type", "text/plain")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(
        body::<PostSealRequest>(request, 1024)
            .await
            .err()
            .unwrap()
            .into_response()
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let request = Request::builder()
        .header("content-type", "application/json")
        .body(Body::from("x".repeat(1025)))
        .unwrap();
    let response = body::<PostSealRequest>(request, 1024)
        .await
        .err()
        .unwrap()
        .into_response();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("1024 bytes"));
}
fn fixture() -> (tempfile::TempDir, Arc<StagingStore>, String) {
    let root = tempfile::TempDir::new().expect("directory");
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700))
        .expect("permissions");
    let id = Uuid::new_v4();
    let key = format!("{}/{}.ready", &id.simple().to_string()[..2], id);
    let store = Arc::new(StagingStore::new(root.path().into(), 1024));
    (root, store, key)
}
#[tokio::test]
async fn complete_http_stream_publishes_exact_original_triple_hashes() {
    let (root, store, key) = fixture();
    let payload = b"original photo bytes";
    let expected = hash_bytes(payload).expect("identity");
    let actual = receive(
        store,
        key.clone(),
        payload.len() as u64,
        expected.sha256.clone(),
        Body::from(payload.to_vec()),
    )
    .await
    .expect("receive");
    assert_eq!(actual, expected);
    assert_eq!(
        std::fs::read(root.path().join(key)).expect("ready"),
        payload
    );
}
#[tokio::test]
async fn interrupted_stream_never_creates_ready_or_acks_partial_content() {
    let (root, store, key) = fixture();
    let expected = hash_bytes(b"complete photo").expect("identity");
    let stream = futures_util::stream::iter(vec![
        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"incomplete")),
        Err(std::io::Error::other("synthetic private transport failure")),
    ]);
    assert!(
        receive(
            store,
            key.clone(),
            14,
            expected.sha256,
            Body::from_stream(stream)
        )
        .await
        .is_err()
    );
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let shard = root.path().join(key.split('/').next().expect("shard"));
            let empty = std::fs::read_dir(shard)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true);
            if empty {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("cleanup");
    assert!(!root.path().join(key).exists());
}
#[tokio::test]
async fn cancelling_request_drops_the_single_blocking_writer() {
    let (root, store, key) = fixture();
    let expected = hash_bytes(b"complete photo").expect("identity");
    let task = tokio::spawn(receive(
        store,
        key.clone(),
        14,
        expected.sha256,
        Body::from_stream(futures_util::stream::pending::<
            std::result::Result<Bytes, std::io::Error>,
        >()),
    ));
    let shard = root.path().join(key.split('/').next().expect("shard"));
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if std::fs::read_dir(&shard).is_ok_and(|mut items| items.next().is_some()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("writerstarted");
    task.abort();
    assert!(task.await.expect_err("cancelled").is_cancelled());
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if std::fs::read_dir(&shard).is_ok_and(|mut items| items.next().is_none()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("writercleanup");
    assert!(!root.path().join(key).exists());
}

#[test]
fn an_answer_that_breaks_the_contract_is_an_error_in_the_log() {
    let log = crate::base::test_log::LogLines::default();
    let _guard = tracing::subscriber::set_default(log.clone());
    // A test stops there. A server in use goes on.
    let stopped = |answer: &dyn Fn() -> Response| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(answer)).is_err()
    };
    let profiles = |id| AgentProfilesResponse {
        agent_id: Uuid::new_v4(),
        next_after_profile_id: None,
        profiles: vec![AgentProfileChoice {
            id,
            username: "sample.account".into(),
            folder: None,
        }],
    };
    assert!(!stopped(&|| said(profiles(1))));
    assert!(log.take("answer_breaks_contract").is_empty());
    let kept = |body| ReplayResponse { body, status: 200 };
    assert!(stopped(&|| said(profiles(0))));
    assert!(stopped(&|| {
        replayed::<UploadContentResponse>(kept(json!({"state":"staged"}))).unwrap()
    }));
    assert!(stopped(&|| {
        receipt_response(MutationReply::Replayed(kept(json!({"asset_id":0})))).unwrap()
    }));
    let lines = log.take("answer_breaks_contract");
    let places: Vec<&str> = lines.iter().map(|line| line["misfit"].as_str()).collect();
    assert!(lines.iter().all(|line| line["level"] == "ERROR"));
    assert_eq!(places.len(), 3, "{places:?}");
    assert!(places[0].starts_with("AgentProfilesResponse.profiles.0.id:"));
    assert!(
        places[1].starts_with("UploadContentResponse."),
        "{places:?}"
    );
    assert!(places[2].starts_with("AssetReceiptSnapshot."), "{places:?}");
}
