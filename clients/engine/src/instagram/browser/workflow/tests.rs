use super::*;
use crate::{
    server::api::Mutation,
    test_http::{Peer, Reply, claim},
};
use muselens_core::contracts::Validate;

#[test]
fn permanent_post_skips_exclude_temporary_session_and_ambiguous_failures() {
    for kind in [Kind::Media, Kind::Publication, Kind::Download] {
        assert!(permanent_skip(&Error::new(kind)).is_some());
    }
    for kind in [
        Kind::PipeTimeout,
        Kind::Navigation,
        Kind::EmptyDocument,
        Kind::Transport,
        Kind::Service,
        Kind::Login,
        Kind::Restriction,
        Kind::RateLimited,
        Kind::LeaseLost,
        Kind::Stopped,
        Kind::Validation,
        Kind::Analysis,
    ] {
        assert!(permanent_skip(&Error::new(kind)).is_none());
    }
    assert!(permanent_skip(&Error::new(Kind::Analysis).with_analysis_input_failure()).is_some());
    // One photo that the server refuses holds up its post, and neither the profile nor a
    // later run.
    for photo in [
        "asset.preflight",
        "asset.analysis",
        "upload.initialize",
        "upload.content",
    ] {
        let refused = Error::http(409, "conflict".into()).at_operation(photo);
        assert!(recoverable(&refused).is_some());
        assert!(permanent_skip(&refused).is_none());
    }
    // One that could not be stored waits for the next run. One that was set aside would hold the
    // job for ever, so its post is skipped.
    assert!(recoverable(&Error::photo_given_up()).is_some());
    assert!(permanent_skip(&Error::photo_given_up()).is_none());
    assert!(permanent_skip(&Error::photo_set_aside()).is_some());
    for other in ["job.claim", "post.seal", "job.discoveries"] {
        let refused = Error::http(409, "conflict".into()).at_operation(other);
        assert!(recoverable(&refused).is_none());
    }
    let lost = Error::http(409, "lease_lost".into()).at_operation("asset.preflight");
    assert!(recoverable(&lost).is_none());
}

#[test]
fn finite_scope_cutoff_is_inclusive_and_requires_original_scope() {
    let mut value = json!(claim(uuid::Uuid::new_v4()));
    value["scope"] = json!({"version":1,"published_at_or_before":"2026-11-08T00:00:00Z"});
    let mut job = ClaimResponse::decode(value).unwrap();
    assert!(!publication_after_cutoff(&job, "2026-11-07T23:59:59Z").unwrap());
    assert!(!publication_after_cutoff(&job, "2026-11-08T09:00:00+09:00").unwrap());
    assert!(publication_after_cutoff(&job, "2026-11-08T00:00:00.000001Z").unwrap());
    assert_eq!(
        publication_after_cutoff(&job, "unknown").unwrap_err().kind,
        Kind::Publication
    );
    job.scope = None;
    assert_eq!(
        publication_after_cutoff(&job, "2026-11-07T00:00:00Z")
            .unwrap_err()
            .kind,
        Kind::Protocol
    );
}

#[test]
fn worklist_entry_capability_requires_exact_nonterminal_resume_and_profile() {
    let mut job = claim(uuid::Uuid::new_v4());
    let settings = Settings::fixture();
    let mut resume = PostResumeResponse::decode(json!({
        "shortcode":"RegisteredPost", "post_id":1, "carousel_complete":false,
        "date_action":"process", "expected_assets":null, "terminal_for_job":false,
        "slides":[]
    }))
    .unwrap();
    assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_ok());
    assert!(WorklistPost::after_resume(&job, &settings, "DifferentPost", &resume).is_err());
    job.profile.username = "different_profile".into();
    assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_err());
    job.profile.username = settings.profile.clone();
    resume.terminal_for_job = true;
    assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_err());
}

#[tokio::test]
async fn revalidation_reports_only_the_changed_fact_and_preserves_the_media_failure() {
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    for change in 0..2 {
        crate::waiting::wake::testing::count_turns();
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let messages = Arc::new(Mutex::new(Vec::new()));
        let captured = messages.clone();
        let task = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let request: Value = serde_json::from_str(&line).unwrap();
                if request["type"] == "event" {
                    captured
                        .lock()
                        .unwrap()
                        .push(request["message"].as_str().unwrap().to_owned());
                    continue;
                }
                let value = match request["op"].as_str().unwrap() {
                    "begin" => "ready".to_owned(),
                    "close" => "closed".to_owned(),
                    "evaluate" if request["args"]["script"] == *super::super::scripts::STATUS => json!({
                        "ready":"complete","origin":"https://www.instagram.com","path":"/p/PrivateCode/",
                        "state":"ok","reason":"","asksAlone":false,"hasMain":true,"hasArticle":true,"visibility":"visible",
                        "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,
                        "styleSheetCount":1,"resourceCount":4,"htmlLength":1000000
                    }).to_string(),
                    "evaluate" => json!({"kind":"photo","signature":json!({"v":2,"kind":"photo","strong":["/PRIVATE_ORIGINAL"],"fallback":[]}).to_string(),
                        "owners":["fixture_profile"],"next":false,"nextCount":0,"url":"https://cdn.example.test/PRIVATE_ORIGINAL"}).to_string(),
                    _ => panic!("Revalidation cannot navigate or click"),
                };
                let mut response = serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":value})).unwrap();
                response.push(b'\n');
                if reader.get_mut().write_all(&response).await.is_err() {
                    break;
                }
            }
        });
        let mut settings = Settings::fixture();
        settings.poll = 0.001;
        let mut browser = Browser::begin(
            pipe,
            settings,
            crate::waiting::cancellation::Cancellation::default(),
        )
        .await
        .unwrap();
        let expected = Media {
            kind: "photo".into(),
            signature: json!({"v":2,"kind":"photo","strong":[if change == 0 { "/PRIVATE_ORIGINAL" } else { "/DIFFERENT_ORIGINAL" }],"fallback":[]}).to_string(),
            next: change == 0,
            url: None,
            width: None,
            offer: Default::default(),
        };
        let error = revalidate(&mut browser, "PrivateCode", &expected)
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind, Kind::Media);
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation media_observation failed.")
        );
        assert_eq!(
            recoverable(&error),
            Some(("carousel", "carousel_incomplete"))
        );
        assert!(!error.retryable() && !error.definite());
        for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!output.contains("PrivateCode"));
            assert!(!output.contains("ORIGINAL"));
            assert!(!output.contains("https://"));
        }
        browser.close().await.unwrap();
        let events = messages.lock().unwrap();
        assert!(events.contains(&format!(
            "Post browser failure: carousel_revalidation; reason={}.",
            if change == 0 {
                "next_control_changed"
            } else {
                "identity_changed"
            }
        )));
        assert!(
            events
                .iter()
                .all(|message| !message.contains("PrivateCode") && !message.contains("ORIGINAL"))
        );
        drop(events);
        task.abort();
    }
}

#[tokio::test]
async fn an_answer_about_another_post_is_refused_and_leaves_no_record() {
    let directory = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    std::fs::set_permissions(
        directory.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let journal = Journal::open(directory.path().join("journal.json")).unwrap();
    let campaign = uuid::Uuid::new_v4();
    journal.begin(campaign, None, &"a".repeat(64)).unwrap();
    let job = claim(campaign);
    journal
        .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
        .unwrap();
    let wrong = json!({
        "shortcode":"AnotherPost", "post_id":1, "carousel_complete":false,
        "date_action":"process", "expected_assets":null, "slides":[], "terminal_for_job":false
    });
    PostResumeResponse::decode(wrong.clone()).unwrap();
    let peer = Peer::start(vec![Reply::Json(200, wrong)], uuid::Uuid::new_v4()).await;
    let body = lease_body(&job);
    let receipt = envelope(job.job_id, Some("ExpectedPost"), None, &body).unwrap();
    let mutation = Mutation {
        journal: &journal,
        run: job.run_id,
        operation: "post.resume",
        receipt: &receipt,
        attempts: 1,
        backoff: 0.0,
        max_backoff: 0.0,
        guard: None,
        response_binding: None,
    };
    let failed: Result<PostResumeResponse> = peer
        .client
        .mutation(
            &mutation,
            &format!("/api/v1/jobs/{}/posts/ExpectedPost/resume", job.job_id),
            &body,
            false,
            |value| bound_post(value, "ExpectedPost"),
        )
        .await;
    assert!(failed.err().unwrap().is_refused_post());
    // The post is passed over, and the run could not end with a record of it.
    assert!(journal.state().unwrap().records.is_empty());
    assert_eq!(peer.finish().await.len(), 1);
}
