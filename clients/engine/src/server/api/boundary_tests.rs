use super::*;
use crate::{
    records::journal::Journal,
    test_http::{Peer, Reply},
    waiting::cancellation::Cancellation,
};
#[test]
fn exact_route_boundaries_reject_normalization_and_extra_lookup_exemptions() {
    for path in [
        "/api/v1/jobs/../claim",
        "/api/v1/jobs//claim",
        "/api/v1/jobs\\claim",
        "/api/v1/jobs/%2e/claim",
        "/api/v1/jobs/claim#secret",
        "/api/v1/agents/no/profiles?limit=001",
        "/api/v1/agents/00000000-0000-4000-8000-000000000001/profiles?limit=1&limit=2",
    ] {
        assert!(validate_path(path).is_err());
    }
    assert!(read_only_worklist(
        "/api/v1/jobs/00000000-0000-4000-8000-000000000001/worklist"
    ));
    assert!(!read_only_worklist("/api/v1/agents/not-a-job/worklist"));
}
#[tokio::test]
async fn cancellation_during_retry_backoff_prevents_second_exchange() {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Journal::open(dir.path().join("journal.json")).unwrap();
    let run = Uuid::new_v4();
    journal.begin(run, None, &"a".repeat(64)).unwrap();
    let peer = Peer::start(
        vec![Reply::Json(
            503,
            json!({"code":"service_unavailable","message":"Temporarily unavailable."}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let cancel = Cancellation::default();
    let stop = cancel.clone();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        stop.cancel();
    });
    let body = json!({"fixture":true});
    let policy = Mutation {
        journal: &journal,
        run,
        operation: "agent.heartbeat",
        receipt: &body,
        attempts: 2,
        backoff: 1.0,
        max_backoff: 1.0,
        guard: None,
        response_binding: None,
    }
    .fenced(&cancel);
    let start = std::time::Instant::now();
    let error = peer
        .client
        .mutation(
            &policy,
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
            &body,
            false,
            required,
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Stopped);
    assert!(start.elapsed() < Duration::from_millis(500));
    trigger.await.unwrap();
    assert_eq!(peer.finish().await.len(), 1);
    assert_eq!(journal.state().unwrap().records.len(), 1);
}
#[tokio::test]
async fn retry_bounds_are_validated_before_journal_or_network() {
    let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Journal::open(dir.path().join("journal.json")).unwrap();
    let run = Uuid::new_v4();
    journal.begin(run, None, &"a".repeat(64)).unwrap();
    let body = json!({});
    for (backoff, max_backoff, attempts) in [
        (f64::NAN, 1.0, 1),
        (1.0, f64::INFINITY, 1),
        (1.0, 0.0, 1),
        (0.0, 0.0, 0),
    ] {
        let policy = Mutation {
            journal: &journal,
            run,
            operation: "job.claim",
            receipt: &body,
            attempts,
            backoff,
            max_backoff,
            guard: None,
            response_binding: None,
        };
        assert!(
            ApiClient::enrollment("http://192.168.0.10:8081")
                .unwrap()
                .mutation(&policy, "/api/v1/jobs/claim", &body, true, required)
                .await
                .is_err()
        );
        assert!(journal.state().unwrap().records.is_empty());
    }
}
