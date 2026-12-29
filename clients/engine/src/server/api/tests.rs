use super::*;
use crate::{
    records::journal::Journal,
    test_http::{Peer, Reply},
};
fn journal() -> (tempfile::TempDir, Journal, Uuid) {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Journal::open(dir.path().join("journal.json")).unwrap();
    let campaign = Uuid::new_v4();
    journal.begin(campaign, None, &"a".repeat(64)).unwrap();
    (dir, journal, campaign)
}
fn success() -> Value {
    json!({"server_time":"2026-10-25T00:00:00Z","protocol_version":1,"agent_status":"online"})
}
fn policy<'a>(journal: &'a Journal, run: Uuid, receipt: &'a Value, attempts: u32) -> Mutation<'a> {
    Mutation {
        journal,
        run,
        operation: "agent.heartbeat",
        receipt,
        attempts,
        backoff: 0.0,
        max_backoff: 0.0,
        guard: None,
        response_binding: None,
    }
}
#[tokio::test]
async fn preflight_rejection_keeps_safe_classification_and_excludes_server_text() {
    for (reply, definite) in [
        (
            Reply::Json(
                409,
                json!({"code":"conflict","message":"PRIVATE_BODY https://private.invalid/?token=fixture"}),
            ),
            true,
        ),
        (
            Reply::Json(
                409,
                json!({"code":"private_token_fixture_value","message":"PRIVATE_BODY"}),
            ),
            false,
        ),
        (
            Reply::Raw(
                409,
                "application/json",
                b"{\"code\":\"conflict\",\"message\":\"PRIVATE_BODY\",\"message\":\"repeated\"}",
            ),
            false,
        ),
        (
            Reply::Raw(502, "text/html", b"<html>PRIVATE_BODY</html>"),
            false,
        ),
        // The server starts, and what stands before it answers for it.
        (Reply::Raw(502, "", b""), false),
        // The sign-in page of a public wifi, in each way that they come.
        (Reply::Raw(200, "text/html", b"<html>WIFI</html>"), false),
        (Reply::Raw(302, "", b""), false),
        (Reply::Raw(511, "text/html", b"<html>WIFI</html>"), false),
    ] {
        let away = matches!(reply, Reply::Raw(200 | 302 | 502 | 511, ..));
        let (_directory, journal, campaign) = journal();
        let job = crate::test_http::claim(campaign);
        journal
            .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
            .unwrap();
        let body = json!({"fixture":true});
        let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
        let mut mutation = policy(&journal, job.run_id, &body, 1);
        mutation.operation = "asset.preflight";
        let error = peer
            .client
            .mutation(
                &mutation,
                &format!("/api/v1/jobs/{}/assets/preflight", job.job_id),
                &body,
                false,
                required,
            )
            .await
            .unwrap_err();
        assert_eq!(error.definite(), definite);
        if definite {
            assert_eq!(error.kind, Kind::Conflict);
            assert_eq!(error.status, Some(409));
            assert_eq!(error.code.as_deref(), Some("conflict"));
            assert!(
                error
                    .diagnostic()
                    .starts_with("Server rejected asset.preflight (HTTP 409, conflict).")
            );
        } else {
            assert_eq!(
                error.kind,
                if away {
                    Kind::Transport
                } else {
                    Kind::Protocol
                }
            );
            assert_eq!(error.status, None);
            assert_eq!(error.code, None);
            assert!(
                error
                    .diagnostic()
                    .starts_with("asset.preflight failed while validating the API response.")
            );
        }
        for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!diagnostic.contains("PRIVATE_BODY"));
            assert!(!diagnostic.contains("private_token"));
            assert!(!diagnostic.contains("https://"));
        }
        assert_eq!(
            journal.state().unwrap().records.len(),
            usize::from(!definite)
        );
        assert_eq!(peer.finish().await.len(), 1);
    }
}

#[tokio::test]
async fn malformed_acknowledgement_is_distinct_from_a_server_rejection() {
    let (_directory, journal, run) = journal();
    let body = json!({"fixture":true});
    let peer = Peer::start(
        vec![Reply::Json(200, json!({"PRIVATE_BODY":true}))],
        Uuid::new_v4(),
    )
    .await;
    let result: Result<muselens_core::contracts::agents::AgentHeartbeatResponse> = peer
        .client
        .mutation(
            &policy(&journal, run, &body, 1),
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            typed,
        )
        .await;
    let error = result.err().unwrap();
    assert_eq!(error.kind, Kind::Protocol);
    assert_eq!(error.status, None);
    assert!(!error.definite());
    assert!(
        error
            .diagnostic()
            .starts_with("agent.heartbeat failed while validating the server acknowledgement.")
    );
    assert!(!error.diagnostic().contains("PRIVATE_BODY"));
    assert_eq!(journal.state().unwrap().records.len(), 1);
    assert_eq!(peer.finish().await.len(), 1);
}

#[tokio::test]
async fn post_seal_dispatch_requires_the_exact_wire_envelope_before_receipt_or_network() {
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicUsize, Ordering},
    };
    use tokio::io::AsyncWriteExt;
    for case in 0..10 {
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal =
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
        let job = crate::test_http::claim(Uuid::new_v4());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
            )
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let original = journal.state().unwrap();
        let mut body = crate::server::lease::lease_body(&job);
        body["slides"] =
            json!([{"slide_index":1,"stable_key":"instagram:ExpectedPost:0001","kind":"photo"}]);
        let mut receipt =
            crate::records::journal::envelope(job.job_id, Some("ExpectedPost"), None, &body)
                .unwrap();
        let mut path = format!("/api/v1/jobs/{}/posts/ExpectedPost/seal", job.job_id);
        match case {
            0 => path = format!("/api/v1/jobs/{}/posts/AnotherPost/seal", job.job_id),
            1 => body["run_id"] = json!(Uuid::new_v4()),
            2 => body["slides"] = json!([]),
            3 => receipt["shortcode"] = json!("AnotherPost"),
            8 => body["job_id"] = json!(job.job_id),
            9 => body["shortcode"] = json!("ExpectedPost"),
            _ => {}
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = ApiClient::loopback(listener.local_addr().unwrap(), Uuid::new_v4());
        let dispatched = Arc::new(AtomicUsize::new(0));
        let observed = dispatched.clone();
        let peer = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                observed.fetch_add(1, Ordering::SeqCst);
                let response =
                    b"{\"post_id\":91,\"shortcode\":\"ExpectedPost\",\"expected_assets\":1}";
                let header = format!(
                    "HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    response.len()
                );
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(response).await;
            }
        });
        let mut policy = Mutation {
            journal: &journal,
            run: job.run_id,
            operation: if case == 6 {
                "post.resume"
            } else {
                "post.seal"
            },
            receipt: &receipt,
            attempts: 1,
            backoff: 0.0,
            max_backoff: 0.0,
            guard: None,
            response_binding: None,
        };
        if case != 5 {
            policy = policy.expect_post_seal(PostSealExpectation {
                post_id: 91,
                shortcode: "ExpectedPost".into(),
                expected_assets: 1,
            });
        }
        let error = if case == 7 {
            let payload = Arc::new(b"fixture original".to_vec());
            let identity = crate::base::hash::hash_bytes(&payload).unwrap();
            client
                .upload(
                    &policy,
                    Uuid::new_v4(),
                    &job,
                    payload,
                    "image/jpeg",
                    &identity,
                )
                .await
                .unwrap_err()
        } else {
            client
                .mutation(
                    &policy,
                    &path,
                    &body,
                    case == 4,
                    typed::<muselens_core::contracts::discovery::PostSealResponse>,
                )
                .await
                .err()
                .unwrap()
        };
        peer.abort();
        let _ = peer.await;
        assert_eq!(error.kind, Kind::Protocol);
        assert_eq!(dispatched.load(Ordering::SeqCst), 0);
        assert!(journal.state().unwrap() == original);
    }
}
#[tokio::test]
async fn ambiguous_retry_uses_same_uuid_and_body() {
    let (_dir, journal, run) = journal();
    let peer = Peer::start(
        vec![Reply::Disconnect, Reply::Json(200, success())],
        Uuid::new_v4(),
    )
    .await;
    let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
    let result: muselens_core::contracts::agents::AgentHeartbeatResponse = peer
        .client
        .mutation(
            &policy(&journal, run, &body, 2),
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            typed,
        )
        .await
        .unwrap();
    assert_eq!(result.protocol_version, 1);
    assert!(journal.state().unwrap().records.is_empty());
    let records = peer.finish().await;
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].idempotency, records[1].idempotency);
    assert!(records[0].body == records[1].body);
    // All tries stand in the log of the server under the same number.
    for record in &records {
        assert_eq!(
            record.headers.get("x-request-id"),
            record.idempotency.as_ref()
        );
    }
    assert!(
        records
            .iter()
            .all(|r| r.authenticated && r.path.ends_with("/heartbeat"))
    );
}
#[tokio::test]
async fn exhausted_ambiguity_retains_metadata_for_readonly_reconciliation() {
    let (_dir, journal, run) = journal();
    let peer = Peer::start(vec![Reply::Disconnect], Uuid::new_v4()).await;
    let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
    let error = peer
        .client
        .mutation(
            &policy(&journal, run, &body, 1),
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            required,
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Transport);
    let asked = peer.finish().await;
    let number = format!("(request {})", asked[0].headers["x-request-id"]);
    assert!(error.diagnostic().ends_with(&number));
    let record = journal.state().unwrap().records.remove(0);
    let peer=Peer::start(vec![Reply::Json(200,json!({"found":false,"request_id":record.request_id,"operation":record.operation,"request_sha256":record.request_sha256,"response_body":null,"response_status":null}))],Uuid::new_v4()).await;
    let reconciled = peer.client.reconcile(&record).await.unwrap();
    assert!(!reconciled.found);
    let requests = peer.finish().await;
    assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
    assert!(requests[0].idempotency.is_none());
    assert_eq!(journal.state().unwrap().records.len(), 1);
}
#[tokio::test]
async fn malformed_success_keeps_receipt_but_definite_rejection_closes_it() {
    let (_dir, journal, run) = journal();
    let peer = Peer::start(
        vec![
            Reply::Json(200, json!({"unexpected":true})),
            Reply::Json(
                409,
                json!({"code":"browser_busy","message":"Browser is busy."}),
            ),
        ],
        Uuid::new_v4(),
    )
    .await;
    let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
    let failed: Result<muselens_core::contracts::agents::AgentHeartbeatResponse> = peer
        .client
        .mutation(
            &policy(&journal, run, &body, 1),
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            typed,
        )
        .await;
    assert!(failed.is_err());
    assert_eq!(journal.state().unwrap().records.len(), 1);
    let failed = peer
        .client
        .mutation(
            &policy(&journal, run, &body, 1),
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            required,
        )
        .await
        .unwrap_err();
    assert_eq!(failed.kind, Kind::Busy);
    assert!(journal.state().unwrap().records.is_empty());
    peer.finish().await;
}
#[tokio::test]
async fn server_and_proxy_errors_preserve_committed_mutation_reconciliation() {
    use crate::base::error::RateLimitSource;
    for (reply, expected_kind) in [
        (
            Reply::Json(
                503,
                json!({"code":"service_unavailable","message":"Temporarily unavailable."}),
            ),
            None,
        ),
        (
            Reply::Json(429, json!({"code":"rate_limited","message":"Try later."})),
            Some(Kind::Service),
        ),
        (
            Reply::Raw(429, "text/html", b"<html>rate limit</html>"),
            Some(Kind::Protocol),
        ),
        (
            Reply::Raw(502, "text/html", b"<html>proxy error</html>"),
            None,
        ),
        (
            Reply::Raw(409, "application/json", b"{\"code\":\"conflict\"}"),
            None,
        ),
        (
            Reply::Raw(
                500,
                "application/json",
                b"{\"code\":\"internal_error\",\"message\":\"Failed.\",\"message\":\"Repeated.\"}",
            ),
            None,
        ),
    ] {
        let (_directory, journal, run) = journal();
        let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
        let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
        let error = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 1),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                required,
            )
            .await
            .unwrap_err();
        assert!(!error.definite());
        assert_eq!(
            error.rate_limit_source(),
            expected_kind.map(|_| RateLimitSource::Server)
        );
        if let Some(kind) = expected_kind {
            assert_eq!(error.kind, kind);
        }
        let requests = peer.finish().await;
        let record = journal.state().unwrap().records.remove(0);
        assert_eq!(
            requests[0].idempotency.as_deref(),
            Some(record.request_id.to_string()).as_deref()
        );
        // The owned peer models a committed mutation followed by a proxy or
        // server error. The next exchange is a lookup, never a fresh write.
        let peer = Peer::start(vec![Reply::Json(200,json!({
            "found":true,"request_id":record.request_id,"operation":record.operation,
            "request_sha256":record.request_sha256,"response_body":success(),"response_status":200
        }))],Uuid::new_v4()).await;
        let reconciled = peer.client.reconcile(&record).await.unwrap();
        assert!(reconciled.found);
        assert_eq!(reconciled.response_body, Some(success()));
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
        assert!(requests[0].idempotency.is_none());
        assert_eq!(journal.state().unwrap().records.len(), 1);
    }
}
#[tokio::test]
async fn upload_acknowledgement_binds_each_hash_before_clearing_receipt() {
    for field in ["sha256", "sha512", "blake3"] {
        let (_directory, journal, campaign) = journal();
        let claim = crate::test_http::claim(campaign);
        journal
            .checkpoint(
                campaign,
                claim.job_id,
                claim.run_id,
                claim.lease_expires_at.utc(),
            )
            .unwrap();
        let upload = Uuid::new_v4();
        let payload = Arc::new(b"unchanged fixture bytes".to_vec());
        let identity = crate::base::hash::hash_bytes(&payload).unwrap();
        let response = json!({
            "upload_id": upload, "byte_size": payload.len(), "state": "staged",
            "sha256": identity.sha256, "sha512": identity.sha512, "blake3": identity.blake3
        });
        let mut wrong = response.clone();
        wrong[field] = json!("0".repeat(if field == "sha512" { 128 } else { 64 }));
        let peer = Peer::start(
            vec![Reply::Json(200, wrong), Reply::Json(200, response)],
            Uuid::new_v4(),
        )
        .await;
        let receipt =
            json!({"job_id": claim.job_id, "upload_id": upload, "sha256": identity.sha256});
        let mutation = Mutation {
            journal: &journal,
            run: claim.run_id,
            operation: "upload.content",
            receipt: &receipt,
            attempts: 1,
            backoff: 0.0,
            max_backoff: 0.0,
            guard: None,
            response_binding: None,
        };
        let failed = peer
            .client
            .upload(
                &mutation,
                upload,
                &claim,
                payload.clone(),
                "image/jpeg",
                &identity,
            )
            .await
            .unwrap_err();
        assert_eq!(failed.kind, Kind::Protocol);
        assert_eq!(journal.state().unwrap().records.len(), 1);
        peer.client
            .upload(&mutation, upload, &claim, payload, "image/jpeg", &identity)
            .await
            .unwrap();
        assert!(journal.state().unwrap().records.is_empty());
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].idempotency, requests[1].idempotency);
    }
}
#[test]
fn error_contract_requires_exact_bounded_safe_shape() {
    for bytes in [
        b"{\"code\":\"conflict\"}".as_slice(),
        b"{\"code\":\"conflict\",\"message\":2}",
        b"{\"code\":\"conflict\",\"message\":\"\"}",
        b"{\"code\":\"conflict\",\"message\":\"a\\nb\"}",
        b"{\"code\":\"conflict\",\"message\":\"Rejected.\",\"extra\":true}",
        b"{\"code\":\"Conflict\",\"message\":\"Rejected.\"}",
    ] {
        assert!(error_code("application/json", bytes).is_err());
    }
    let oversized = json!({"code":"conflict","message":"x".repeat(513)});
    assert!(error_code("application/json", &serde_json::to_vec(&oversized).unwrap()).is_err());
    assert_eq!(
        error_code(
            "application/problem+json",
            b"{\"code\":\"conflict\",\"message\":\"Rejected.\"}"
        )
        .unwrap(),
        "conflict"
    );
}
