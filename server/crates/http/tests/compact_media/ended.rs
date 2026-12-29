//! A run that ended for good while a photo was on its way, and the next one, which the app begins
//! for the same profile. The app asks [`JobFinalStatusResponse::may_begin_again`] first.
use super::{
    arrivals::Started,
    support::{Client, Harness, PRIVATE_HOST, lease, png, request},
};
use axum::{body::Body, http::StatusCode};
use muselens_core::{
    contracts::jobs::JobFinalStatusResponse, photos::media::AnalysisDecision::Human,
};
use muselens_media::{base::bytes::hash_bytes, worker::ArchiveWorker};
use muselens_postgres::photos::worker::registry::WorkerRegistry;
use serde_json::{Value, json};
use uuid::Uuid;

/// How far the photo had come.
#[derive(Clone, Copy, Debug)]
enum Reached {
    Reported,
    Analyzed,
    LookedFor,
    Announced,
    HalfSent,
    Sent,
}
/// How its run ended.
#[derive(Clone, Copy, Debug)]
enum End {
    Failed,
    /// It was only put aside, and the same job goes on later.
    Released,
}

pub async fn post(h: &Harness, client: &Client, claim: &Value, path: &str, more: Value) -> Value {
    let mut body = lease(claim);
    for (key, value) in more.as_object().unwrap() {
        body[key] = value.clone();
    }
    let path = format!("/api/v1/jobs/{}/{path}", claim["job_id"].as_str().unwrap());
    let token = Some(client.token.as_str());
    let reply = h
        .api("POST", &path, token, Some(Uuid::new_v4()), Some(body))
        .await;
    reply.expect(StatusCode::OK);
    reply.json()
}
async fn status(h: &Harness, client: &Client, claim: &Value) -> JobFinalStatusResponse {
    serde_json::from_value(h.terminal(client, claim).await).unwrap()
}

/// Half of the bytes, and then the connection is gone.
async fn half(h: &Harness, client: &Client, slide: &Started) {
    let upload = h.announce(client, slide, Uuid::new_v4()).await;
    let claim = &slide.claim;
    let text = |name: &str| claim[name].as_str().unwrap().to_owned();
    let headers = [
        ("authorization", format!("Bearer {}", client.token)),
        ("idempotency-key", Uuid::new_v4().to_string()),
        ("x-job-id", text("job_id")),
        ("x-run-id", text("run_id")),
        ("x-lease-token", text("lease_token")),
        ("x-fence-generation", claim["fence_generation"].to_string()),
        ("content-length", slide.payload.len().to_string()),
        ("content-type", "image/png".into()),
        (
            "x-content-sha256",
            hash_bytes(&slide.payload).unwrap().sha256,
        ),
    ];
    let bytes = bytes::Bytes::copy_from_slice(&slide.payload[..slide.payload.len() / 2]);
    let gone = Err(std::io::Error::other("synthetic power cut"));
    let path = format!(
        "/api/v1/uploads/{}/content",
        upload["upload_id"].as_str().unwrap()
    );
    let body = Body::from_stream(futures_util::stream::iter([Ok(bytes), gone]));
    let reply = request(&h.api, "PUT", &path, PRIVATE_HOST, &headers, body).await;
    assert!(!reply.status.is_success());
}

/// The first run of a post, as far as told.
async fn first_run(
    h: &Harness,
    client: &Client,
    worker: &mut ArchiveWorker,
    code: &str,
    payload: &[u8],
    reached: Reached,
) -> Started {
    let claim = h.claim(client).await;
    h.discover(client, &claim, &[code]).await;
    h.inspect(client, &claim, code).await;
    if matches!(reached, Reached::Reported) {
        return Started {
            receipt: h.declare(client, &claim, code, payload).await,
            claim,
            descriptor: Value::Null,
            report: String::new(),
            payload: payload.to_vec(),
        };
    }
    let slide = analyzed(h, client, claim, code, payload).await;
    if !matches!(reached, Reached::Analyzed) {
        h.drain(worker).await;
    }
    match reached {
        Reached::Announced => drop(h.announce(client, &slide, Uuid::new_v4()).await),
        Reached::HalfSent => half(h, client, &slide).await,
        Reached::Sent => assert!(h.send(client, &slide).await.uploaded),
        _ => {}
    }
    slide
}
async fn analyzed(
    h: &Harness,
    client: &Client,
    claim: Value,
    code: &str,
    payload: &[u8],
) -> Started {
    let (receipt, descriptor, report) = h.analyze(client, &claim, code, payload, Human).await;
    Started {
        claim,
        receipt,
        descriptor,
        report: report.report_id,
        payload: payload.to_vec(),
    }
}

/// Wherever the photo was, the profile can be collected again, and the photo is there once:
/// as the same file or as the other one that Instagram sent the second time.
pub async fn ended_runs_are_begun_again(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let mut number = 0_u8;
    for reached in [
        Reached::Reported,
        Reached::Analyzed,
        Reached::LookedFor,
        Reached::Announced,
        Reached::HalfSent,
        Reached::Sent,
    ] {
        for end in [End::Failed, End::Released] {
            for another in [true, false] {
                number += 1;
                let case = format!("{reached:?} {end:?} another={another}");
                let code = format!("ENDED{number}");
                let small = png([25, number, 0, 255]);
                let large = if another {
                    png([25, number, 1, 255])
                } else {
                    small.clone()
                };
                let first = first_run(h, client, worker, &code, &small, reached).await;
                // While its run works, the photo counts as on its way.
                assert_eq!(status(h, client, &first.claim).await.processing.pending, 1);
                match end {
                    End::Failed => {
                        let why = json!({"error_type":"Conflict","error_message":"synthetic refusal","retryable":false});
                        post(h, client, &first.claim, "fail", why).await;
                    }
                    End::Released => {
                        let why = json!({"reason":"cancel_requested"});
                        post(h, client, &first.claim, "release", why).await;
                    }
                }
                // What the server has is still being checked and stored.
                let busy = matches!(reached, Reached::Analyzed | Reached::Sent);
                let ended = status(h, client, &first.claim).await;
                assert_eq!(ended.processing.pending, i64::from(busy), "{case}");
                h.drain(worker).await;
                let ended = status(h, client, &first.claim).await;
                assert_eq!(ended.processing.pending, 0, "{case}");
                assert_eq!(
                    ended.may_begin_again(),
                    matches!(end, End::Failed),
                    "{case}"
                );

                let campaign = match end {
                    End::Failed => Uuid::new_v4(),
                    End::Released => ended.campaign_id,
                };
                sqlx::query("UPDATE library.jobs SET not_before=clock_timestamp() WHERE id=$1")
                    .bind(ended.job_id)
                    .execute(&h.pool)
                    .await
                    .unwrap();
                let (claim, ..) = h.claim_campaign(client, campaign, "download_fixture").await;
                assert_eq!(
                    claim["job_id"] == first.claim["job_id"],
                    matches!(end, End::Released),
                    "{case}"
                );
                h.discover(client, &claim, &[&code]).await;
                let sent = matches!(reached, Reached::Sent);
                let resumed = h.resume(client, &claim, &code).await;
                let known = resumed["slides"][0]["state"].clone();
                let second = if sent {
                    // It is stored, and nothing is left to fetch. The same job is done with the post.
                    assert_eq!(known, "retained", "{case}");
                    if matches!(end, End::Failed) {
                        h.inspect(client, &claim, &code).await;
                        let slides = json!({"slides":[{"slide_index":1,"stable_key":format!("{code}:1"),"kind":"photo"}]});
                        post(h, client, &claim, &format!("posts/{code}/seal"), slides).await;
                    }
                    Started { claim, ..first }
                } else {
                    assert_ne!(known, "retained", "{case}");
                    h.inspect(client, &claim, &code).await;
                    // The app looks at a photo once: the same job still has its report.
                    let known = !another
                        && matches!(end, End::Released)
                        && !matches!(reached, Reached::Reported);
                    let second = if known {
                        Started {
                            receipt: h.declare(client, &claim, &code, &large).await,
                            claim,
                            ..first
                        }
                    } else {
                        analyzed(h, client, claim, &code, &large).await
                    };
                    h.drain(worker).await;
                    assert!(h.send(client, &second).await.uploaded, "{case}");
                    second
                };
                h.drain(worker).await;
                h.end(client, worker, &second).await;
                assert_eq!(h.slide(&code).await.status, "saved", "{case}");
                let kept = if sent { &small } else { &large };
                assert_eq!(h.copies(kept), 1, "{case}");
                if small != large {
                    let other = if sent { &large } else { &small };
                    assert_eq!(h.copies(other), 0, "{case}");
                }
            }
        }
    }
}

/// The power fails while the server still looks whether the NAS has the photo. It mostly has not,
/// so the next run brings it again and does not close the post without it.
pub async fn a_photo_that_is_looked_for_is_not_passed_over(
    h: &Harness,
    client: &Client,
    worker: &mut ArchiveWorker,
) {
    for closed in [false, true] {
        let code = if closed { "LOOKED2" } else { "LOOKED1" };
        let photo = png([26, u8::from(closed), 0, 255]);
        let first = first_run(h, client, worker, code, &photo, Reached::Analyzed).await;
        if closed {
            // As servers before 0.00.16 did.
            for change in [
                "UPDATE library.job_posts s SET carousel_complete=true,expected_assets=1,job_state='accepted' FROM library.posts p WHERE p.id=s.post_id AND p.shortcode=$1",
                "UPDATE library.posts SET carousel_complete=true,expected_assets=1 WHERE shortcode=$1",
            ] {
                sqlx::query(change)
                    .bind(code)
                    .execute(&h.pool)
                    .await
                    .unwrap();
            }
        }
        let why = json!({"reason":"cancel_requested"});
        post(h, client, &first.claim, "release", why).await;
        let ended = status(h, client, &first.claim).await;
        sqlx::query("UPDATE library.jobs SET not_before=clock_timestamp() WHERE id=$1")
            .bind(ended.job_id)
            .execute(&h.pool)
            .await
            .unwrap();
        let (claim, ..) = h
            .claim_campaign(client, ended.campaign_id, "download_fixture")
            .await;
        h.discover(client, &claim, &[code]).await;
        let resumed = h.resume(client, &claim, code).await;
        assert_eq!(resumed["slides"][0]["state"], "redeclare", "{code}");
        assert_eq!(resumed["terminal_for_job"], false, "{code}");
        let mut body = lease(&claim);
        body["slides"] = json!([{"slide_index":1,"stable_key":format!("{code}:1"),"kind":"photo"}]);
        let token = Some(client.token.as_str());
        let path = format!(
            "/api/v1/jobs/{}/posts/{code}/seal",
            claim["job_id"].as_str().unwrap()
        );
        h.api("POST", &path, token, Some(Uuid::new_v4()), Some(body))
            .await
            .expect(StatusCode::CONFLICT);

        let second = Started {
            receipt: h.declare(client, &claim, code, &photo).await,
            claim,
            ..first
        };
        h.drain(worker).await;
        assert!(h.send(client, &second).await.uploaded, "{code}");
        h.drain(worker).await;
        h.end(client, worker, &second).await;
        assert_eq!(h.slide(code).await.status, "saved", "{code}");
        assert_eq!(h.copies(&photo), 1, "{code}");
    }
}

/// A server that starts again does not wait for what it held itself when it was cut off.
pub async fn work_that_was_cut_off_is_free_at_once(h: &Harness, client: &Client) {
    let names = WorkerRegistry::new(h.pool.clone(), "Cut worker".into(), "0".into());
    let id = names.register().await.unwrap();
    let photo = png([27, 0, 0, 255]);
    let mut worker = h.worker();
    worker.start().await.unwrap();
    let slide = h
        .start(client, "download_fixture", "CUTOFF", &photo, Human)
        .await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    let held = sqlx::query("UPDATE library.processing_tasks SET state='publishing',worker_id=$1,lease_expires_at=clock_timestamp()+interval '5 minutes' WHERE kind='publish' AND state='queued'")
        .bind(id)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(held.rows_affected(), 1);
    assert!(!worker.process_one().await.unwrap());

    let (presence, freed) = names.take_over(id).await.unwrap().unwrap();
    assert_eq!(freed, 1);
    // While it lives, nobody else of its name takes anything away from it.
    assert!(names.take_over(id).await.unwrap().is_none());
    drop(presence);
    let mut again = None;
    for _ in 0..50 {
        again = names.take_over(id).await.unwrap();
        if again.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(again.unwrap().1, 0);

    let mut worker = h.worker();
    worker.start().await.unwrap();
    h.drain(&mut worker).await;
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.slide("CUTOFF").await.status, "saved");
    assert_eq!(h.copies(&photo), 1);
}
