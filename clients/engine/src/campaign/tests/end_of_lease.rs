//! Why the lease ended, for work that saw only that it did.
use super::*;

/// The first beat of a running job counts, the next one tells what the owner did on the server
/// meanwhile. Work that was going on sees only that the lease ended.
async fn ended_by(status: u16, answer: Value) -> Kind {
    let mut job = crate::test_http::claim(Uuid::new_v4());
    job.lease_expires_at = serde_json::from_value(later(3)).unwrap();
    let mut beats = 0;
    let peer = Peer::answering(Uuid::new_v4(), move |request| {
        assert!(request.path.ends_with("/heartbeat"), "{}", request.path);
        beats += 1;
        if beats == 1 {
            Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":later(120)}),
            )
        } else {
            Reply::Json(status, answer.clone())
        }
    })
    .await;
    let folder = private_fixture();
    let journal = Arc::new(Journal::open(folder.path().join("journal.json")).unwrap());
    journal
        .begin(job.campaign_id, None, &"0".repeat(64))
        .unwrap();
    let end = job.lease_expires_at.utc();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, end)
        .unwrap();
    let operator = Cancellation::default();
    let mut lease = Lease::start(peer.client.clone(), job, journal, operator, 0, 0.0, 0.0)
        .await
        .unwrap();
    let seen = lease.browser_cancellation().wait(20.0).await.unwrap_err();
    assert_eq!(seen.kind, Kind::LeaseLost);
    let reason = lease.reason(seen).await.kind;
    let other = lease.reason(Error::new(Kind::Download)).await.kind;
    assert_eq!(other, Kind::Download);
    lease.stop().await.unwrap();
    reason
}
fn later(seconds: i64) -> Value {
    let end = Utc::now() + chrono::Duration::seconds(seconds);
    json!(end.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
}
#[tokio::test]
async fn work_that_saw_only_the_end_of_the_lease_learns_why_it_ended() {
    let refused = |code: &str| json!({"code":code,"message":"Fixture refusal."});
    let removed = ended_by(401, refused("invalid_agent_credential")).await;
    assert_eq!(removed, Kind::Authentication);
    let taken = ended_by(409, refused("lease_lost")).await;
    assert_eq!(taken, Kind::LeaseLost);
    let asked = json!({"cancel_requested":true,"lease_expires_at":later(120)});
    assert_eq!(ended_by(200, asked).await, Kind::Cancelled);
}
