use super::*;
use rustix::io::dup;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
fn duplex() -> (Arc<NativePipe>, tokio::net::UnixStream) {
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let output = dup(&engine).unwrap();
    let engine = NativePipe::from_descriptors(engine.into(), output).unwrap();
    (engine, tokio::net::UnixStream::from_std(native).unwrap())
}
async fn read(reader: &mut BufReader<tokio::net::UnixStream>) -> Value {
    let mut text = String::new();
    reader.read_line(&mut text).await.unwrap();
    serde_json::from_str(&text).unwrap()
}
async fn reply(reader: &mut BufReader<tokio::net::UnixStream>, frame: &Value, value: &str) {
    let bytes=serde_json::to_vec(&json!({"v":1,"type":"response","id":frame["id"],"generation":frame["generation"],"ok":true,"result":value})).unwrap();
    reader.get_mut().write_all(&bytes).await.unwrap();
    reader.get_mut().write_all(b"\n").await.unwrap();
}
#[tokio::test]
async fn download_configuration_and_browser_protocol_reject_removed_capabilities() {
    for removed_field in [false, true] {
        let (pipe, mut native) = duplex();
        let mut frame = json!({"v":1,"type":"config","agent_name":"download_fixture"});
        if removed_field {
            frame["post_likes"] = Value::Null;
        }
        let mut bytes = serde_json::to_vec(&frame).unwrap();
        bytes.push(b'\n');
        let (sent, result) = tokio::join!(native.write_all(&bytes), pipe.configuration());
        sent.unwrap();
        if removed_field {
            assert_eq!(result.err().unwrap().kind, Kind::Pipe);
        } else {
            let configuration = result.unwrap();
            assert_eq!(
                configuration.agent_name.as_deref(),
                Some("download_fixture")
            );
            assert!(configuration.enrollment_code.is_none());
        }
    }

    let (pipe, native) = duplex();
    let peer = tokio::spawn(async move {
        let mut reader = BufReader::new(native);
        let request = read(&mut reader).await;
        assert_eq!(request["op"], "begin");
        assert_eq!(request["args"]["profile"], "download_fixture");
        reply(&mut reader, &request, "ready").await;
        request
    });
    let generation = pipe.next_generation();
    assert_eq!(
        pipe.request(generation, "post_like_permission", json!({}), 0.1)
            .await
            .unwrap_err()
            .kind,
        Kind::Pipe
    );
    assert_eq!(pipe.next_id.load(Ordering::SeqCst), 0);
    assert_eq!(
        pipe.request(
            generation,
            "begin",
            json!({"profile":"download_fixture"}),
            1.0
        )
        .await
        .unwrap(),
        "ready"
    );
    assert_eq!(peer.await.unwrap()["id"], 1);
}
#[tokio::test]
async fn pinned_folder_survives_progress_updates_and_invalid_folder_is_omitted() {
    let (pipe, native) = duplex();
    let mut reader = BufReader::new(native);
    pipe.begin_progress("fixture_profile", Some("뷰티 사진"))
        .await
        .unwrap();
    let initial = read(&mut reader).await;
    assert_eq!(initial["snapshot"]["folder"], "뷰티 사진");
    pipe.progress(Update::Phase(crate::app::progress::Phase::Posts))
        .await
        .unwrap();
    let posts = read(&mut reader).await;
    assert_eq!(posts["snapshot"]["folder"], "뷰티 사진");

    for unavailable in [
        Some("/Volumes/private"),
        Some("  사진"),
        Some("e\u{301}"),
        None,
    ] {
        pipe.begin_progress("other_profile", unavailable)
            .await
            .unwrap();
        let reset = read(&mut reader).await;
        assert_eq!(reset["snapshot"]["profile"], "other_profile");
        assert!(reset["snapshot"].get("folder").is_none());
    }
}
#[tokio::test]
async fn only_outbound_profiles_admit_large_frames() {
    let (pipe, native) = duplex();
    let mut reader = BufReader::new(native);
    let folder = "가".repeat(85);
    assert_eq!(folder.len(), 255);
    let profiles: Vec<_> = (1..=10_000)
        .map(|i| json!({"id":i,"username":format!("fixture_profile_name__{i:08}"),"folder":folder}))
        .collect();
    let (sent, frame) = tokio::join!(
        pipe.profiles(
            json!(profiles),
            Value::Null,
            json!([]),
            false,
            CooldownReadiness::Blocked,
        ),
        async {
            let mut line = String::new();
            timeout_at(
                Instant::now() + Duration::from_secs(6),
                reader.read_line(&mut line),
            )
            .await
            .unwrap()
            .unwrap();
            line
        }
    );
    sent.unwrap();
    assert!(frame.len() > MAX_FRAME && frame.len() <= MAX_PROFILES_FRAME);
    let frame = serde_json::from_str::<Value>(&frame).unwrap();
    assert_eq!(frame["profiles"].as_array().unwrap().len(), 10_000);
    assert_eq!(frame["profiles"][9_999]["folder"], folder);

    let (pipe, _native) = duplex();
    let oversized = json!({"v":1,"type":"result","message":"a".repeat(MAX_FRAME)});
    assert_eq!(
        pipe.write_frame(&oversized, Instant::now() + Duration::from_secs(1))
            .await
            .unwrap_err()
            .kind,
        Kind::Pipe
    );
    let (pipe, _native) = duplex();
    let oversized = json!({"v":1,"type":"profiles","profiles":"a".repeat(MAX_PROFILES_FRAME)});
    assert_eq!(
        pipe.write_frame(&oversized, Instant::now() + Duration::from_secs(1))
            .await
            .unwrap_err()
            .kind,
        Kind::Pipe
    );
    let (pipe, mut native) = duplex();
    let input = "a".repeat(MAX_FRAME);
    let (sent, rejected) = tokio::join!(native.write_all(input.as_bytes()), pipe.configuration());
    sent.unwrap();
    assert_eq!(rejected.err().unwrap().kind, Kind::Pipe);
}
#[tokio::test]
async fn analysis_operational_failures_preserve_cancellation_and_protocol_guards() {
    for (op, code, corruption, expected) in [
        ("analyze_image", "processing_failed", 0, Kind::Analysis),
        ("analyze_image", "timeout", 0, Kind::Analysis),
        ("analyze_image", "command_timeout", 0, Kind::Analysis),
        ("analyze_image", "cancelled", 0, Kind::Stopped),
        ("processing_readiness", "processing_failed", 0, Kind::Pipe),
        ("analyze_image", "processing_failed", 1, Kind::Pipe),
        ("analyze_image", "processing_failed", 2, Kind::Pipe),
    ] {
        let (engine, native) = duplex();
        let peer = tokio::spawn(async move {
            let mut reader = BufReader::new(native);
            let request = read(&mut reader).await;
            let mut frame = json!({"v":1,"type":"response","id":request["id"],"generation":0,"ok":false,"code":code});
            if corruption == 1 {
                frame["id"] = json!(999);
            }
            if corruption == 2 {
                frame["unexpected"] = json!(true);
            }
            let mut bytes = serde_json::to_vec(&frame).unwrap();
            bytes.push(b'\n');
            reader.get_mut().write_all(&bytes).await.unwrap();
        });
        assert_eq!(
            engine
                .request(0, op, json!({}), 1.0)
                .await
                .unwrap_err()
                .kind,
            expected
        );
        if corruption != 0 {
            assert!(engine.broken.load(Ordering::SeqCst));
        }
        peer.await.unwrap();
    }
}
#[tokio::test]
async fn analysis_deadline_retains_late_response_fencing() {
    let (engine, native) = duplex();
    let peer = tokio::spawn(async move {
        let mut reader = BufReader::new(native);
        let first = read(&mut reader).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        reply(&mut reader, &first, "late-analysis").await;
        let next = read(&mut reader).await;
        reply(&mut reader, &next, "current-readiness").await;
    });
    assert_eq!(
        engine
            .request(0, "analyze_image", json!({}), 0.1)
            .await
            .unwrap_err()
            .kind,
        Kind::Analysis
    );
    assert_eq!(
        crate::instagram::browser::workflow::recoverable(&Error::new(Kind::Analysis)),
        Some(("analysis", "analysis_failed"))
    );
    assert_eq!(
        engine
            .request(0, "processing_readiness", json!({}), 1.0)
            .await
            .unwrap(),
        "current-readiness"
    );
    peer.await.unwrap();
}
#[tokio::test]
async fn trace_request_join_matches_the_real_primary_request_without_exporting_args() {
    let (primary, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let (diagnostic, trace_reader) = std::os::unix::net::UnixStream::pair().unwrap();
    trace_reader.set_nonblocking(true).unwrap();
    let sink = crate::base::trace::TraceSink::from_descriptor(diagnostic.into()).unwrap();
    let output = dup(&primary).unwrap();
    let pipe = NativePipe::over(
        transport::Transport::descriptors(primary.into(), output).unwrap(),
        Some(sink),
    );
    let identity = uuid::Uuid::new_v4();
    pipe.trace_context(
        json!({"campaign_id":identity,"job_id":identity,"run_id":identity,"profile":"fixture"}),
    );
    pipe.trace_post("FixtureOne", Some(3));
    let peer = tokio::spawn(async move {
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let request = read(&mut reader).await;
        assert_eq!(request["args"]["script"], "PRIVATE_SCRIPT_CANARY");
        reply(&mut reader, &request, "primary_result").await;
        request
    });
    assert_eq!(
        pipe.request(
            2,
            "evaluate",
            json!({"script":"PRIVATE_SCRIPT_CANARY"}),
            1.0
        )
        .await
        .unwrap(),
        "primary_result"
    );
    let request = peer.await.unwrap();
    let mut reader = BufReader::new(tokio::net::UnixStream::from_std(trace_reader).unwrap());
    let diagnostic = tokio::time::timeout(Duration::from_secs(1), read(&mut reader))
        .await
        .unwrap();
    assert_eq!(diagnostic["type"], "trace");
    assert_eq!(diagnostic["context"]["request_id"], request["id"]);
    assert_eq!(diagnostic["context"]["generation"], request["generation"]);
    assert_eq!(diagnostic["context"]["run_id"], identity.to_string());
    assert_eq!(diagnostic["context"]["shortcode"], "FixtureOne");
    assert_eq!(diagnostic["context"]["slide"], 3);
    assert_eq!(diagnostic["facts"]["operation"], "evaluate");
    assert_eq!(diagnostic["facts"]["phase"], "request");
    assert_eq!(diagnostic["facts"]["budget_ms"], 1000);
    let bytes = serde_json::to_string(&diagnostic).unwrap();
    assert!(
        !bytes.contains("PRIVATE")
            && !bytes.contains("script")
            && !bytes.contains("primary_result")
    );
}
/// The answer itself came well, so without a line of its own the log would say that all is well.
#[tokio::test]
async fn an_answer_that_cannot_be_read_is_told_with_its_field_and_request() {
    use crate::{
        records::journal::Journal,
        server::api::typed,
        test_http::{Peer, Reply},
    };
    use muselens_core::contracts::{agents::AgentHeartbeatResponse, jobs::JobFinalStatusResponse};
    let (primary, _native) = std::os::unix::net::UnixStream::pair().unwrap();
    let (diagnostic, trace_reader) = std::os::unix::net::UnixStream::pair().unwrap();
    trace_reader.set_nonblocking(true).unwrap();
    let output = dup(&primary).unwrap();
    let pipe = NativePipe::over(
        transport::Transport::descriptors(primary.into(), output).unwrap(),
        Some(crate::base::trace::TraceSink::from_descriptor(diagnostic.into()).unwrap()),
    );
    let bad = || Reply::Json(200, json!({"status":7,"state":"PRIVATE_CANARY"}));
    let peer = Peer::start(vec![bad(), bad()], uuid::Uuid::new_v4()).await;
    let api = peer.client.clone().with_trace(pipe);
    let job = uuid::Uuid::new_v4();
    let asked = api
        .read::<JobFinalStatusResponse>(&format!("/api/v1/jobs/{job}/status"), None)
        .await
        .err()
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    // The journal is kept only in a folder of its owner.
    let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    std::fs::set_permissions(root.path(), private).unwrap();
    let journal = Journal::open(root.path().canonicalize().unwrap().join("j.json")).unwrap();
    journal.begin(job, None, &"0".repeat(64)).unwrap();
    let body = json!({"run_id":job});
    let changed = api
        .mutation::<AgentHeartbeatResponse>(
            &crate::server::api::Mutation {
                journal: &journal,
                run: job,
                operation: "agent.heartbeat",
                receipt: &body,
                attempts: 1,
                backoff: 0.0,
                max_backoff: 0.0,
                guard: None,
                response_binding: None,
            },
            &format!("/api/v1/agents/{job}/heartbeat"),
            &body,
            false,
            typed,
        )
        .await
        .err()
        .unwrap();
    assert!(changed.is_unread(), "{changed}");
    let mut reader = BufReader::new(tokio::net::UnixStream::from_std(trace_reader).unwrap());
    let seen = peer.finish().await;
    for (error, operation, request) in [
        (asked, "job.status", &seen[0]),
        (changed, "agent.heartbeat", &seen[1]),
    ] {
        let number = &request.headers["x-request-id"];
        let line = loop {
            let line = tokio::time::timeout(Duration::from_secs(2), read(&mut reader))
                .await
                .unwrap();
            assert!(!line.to_string().contains("PRIVATE"));
            if line["event"] == "fail" {
                break line;
            }
        };
        assert_eq!(line["facts"]["operation"], operation);
        assert_eq!(line["facts"]["misfit"], error.misfit().unwrap());
        assert_eq!(line["context"]["mutation_id"], **number);
        assert!(error.is_unread());
        let told = error.diagnostic();
        assert!(told.contains(operation) && told.contains(error.misfit().unwrap()));
        assert!(told.contains(number.as_str()) && !told.contains("PRIVATE"));
    }
}
#[tokio::test]
async fn known_late_ack_cannot_satisfy_next_request() {
    let (engine, native) = duplex();
    let native = tokio::spawn(async move {
        let mut reader = BufReader::new(native);
        let first = read(&mut reader).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        reply(&mut reader, &first, "late").await;
        let next = read(&mut reader).await;
        reply(&mut reader, &next, "current").await;
    });
    assert_eq!(
        engine
            .request(1, "evaluate", json!({"script":"first"}), 0.1)
            .await
            .unwrap_err()
            .kind,
        Kind::PipeTimeout
    );
    assert_eq!(
        engine
            .request(1, "evaluate", json!({"script":"second"}), 1.0)
            .await
            .unwrap(),
        "current"
    );
    native.await.unwrap();
}
#[tokio::test]
async fn malformed_known_late_identity_is_refused() {
    let (engine, native) = duplex();
    let native = tokio::spawn(async move {
        let mut reader = BufReader::new(native);
        let first = read(&mut reader).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        let bytes = serde_json::to_vec(
            &json!({"v":0,"type":"invalid","id":first["id"],"generation":first["generation"]}),
        )
        .unwrap();
        reader.get_mut().write_all(&bytes).await.unwrap();
        reader.get_mut().write_all(b"\n").await.unwrap();
    });
    assert_eq!(
        engine
            .request(1, "evaluate", json!({"script":"first"}), 0.1)
            .await
            .unwrap_err()
            .kind,
        Kind::PipeTimeout
    );
    assert_eq!(
        engine
            .request(1, "evaluate", json!({"script":"second"}), 1.0)
            .await
            .unwrap_err()
            .kind,
        Kind::Pipe
    );
    native.await.unwrap();
}
#[tokio::test]
async fn partial_frame_timeout_poisoning_prevents_another_mutation() {
    let (engine, _native) = duplex();
    let error = engine
        .request(1, "evaluate", json!({"script":"x".repeat(800000)}), 0.1)
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Pipe);
    assert_eq!(
        engine
            .request(1, "close", json!({}), 0.1)
            .await
            .unwrap_err()
            .kind,
        Kind::Pipe
    );
}
#[tokio::test]
async fn diagnostics_refuse_secret_shaped_text() {
    let (engine, _native) = duplex();
    for text in [
        "download https://signed.example/?secret",
        "Authorization Bearer test",
        "cookie=private",
        "iga1.private",
    ] {
        assert!(engine.event(text, false).await.is_err());
    }
}
