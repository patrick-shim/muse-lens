use super::*;
use crate::{
    records::journal::{ActiveJob, Campaign},
    test_http::{Peer, Reply},
};
use std::{fs, os::unix::fs::PermissionsExt};
fn ready() -> Value {
    let m: Value = serde_json::from_str(crate::base::host_files::PROCESSING_MANIFEST).unwrap();
    json!({"provider":"onnx_cpu","model_manifest":m["model_manifest_sha256"],"detector_version":m["analyzer_version"],"decision_policy_version":m["decision_policy_version"],"preprocessing_manifest_sha256":m["preprocessing_manifest_sha256"],"models":m["model_artifacts"]["models"].as_object().unwrap().values().map(|v|v["model_id"].clone()).collect::<Vec<_>>()})
}
#[test]
fn chromium_capabilities_and_heartbeat_keep_processing_identity() {
    let runtime = Runtime {
        name: "Fixture Chromium".into(),
        readiness: serde_json::from_value(ready()).unwrap(),
        os_version: "fixture".into(),
    };
    let capabilities = runtime.capabilities();
    assert_eq!(capabilities["browser"], "chrome");
    assert_eq!(capabilities["client_processing_contracts"], json!([1]));
    assert_eq!(
        capabilities["content_hashes"],
        json!(["sha256", "sha512", "blake3"])
    );
    assert_eq!(capabilities["analysis_policy_contracts"], json!([2, 3]));
    assert_eq!(capabilities["resume_discovery_contracts"], json!([1]));
    assert_eq!(capabilities["covered_posts_contracts"], json!([1]));
    assert_eq!(capabilities["known_posts_contracts"], json!([1]));
    assert_eq!(capabilities["open_list_contracts"], json!([1]));
    assert_eq!(
        capabilities["analysis_providers"],
        json!([runtime.readiness.provider])
    );
    assert_eq!(
        capabilities["model_manifests"],
        json!([runtime.readiness.model_manifest])
    );
    assert_eq!(runtime.heartbeat()["capabilities"], capabilities);
    let mut accelerated = runtime.clone();
    accelerated.readiness.provider = "onnx_coreml".into();
    assert_eq!(
        accelerated.capabilities()["analysis_providers"],
        json!(["onnx_cpu", "onnx_coreml"])
    );
    let cpu_policy = muselens_core::photos::media::AnalysisPolicy::create_person_only(
        muselens_core::photos::media::PersonFilter {
            device: "cpu".into(),
            ..Default::default()
        },
    )
    .unwrap();
    muselens_core::photos::processing::validate_capabilities(
        &accelerated.capabilities(),
        &cpu_policy,
    )
    .unwrap();
}
#[test]
fn readiness_requires_actual_pinned_preprocessing_and_models() {
    let valid = ready();
    serde_json::from_value::<Readiness>(valid.clone())
        .unwrap()
        .validate()
        .unwrap();
    let mut invalid = valid.clone();
    invalid["preprocessing_manifest_sha256"] = json!("0".repeat(64));
    let mut duplicate_models = valid.clone();
    duplicate_models["models"]
        .as_array_mut()
        .unwrap()
        .push(valid["models"][0].clone());
    let mut foreign_provider = valid.clone();
    foreign_provider["provider"] = json!("https://private.invalid/?token=PRIVATE_TOKEN");
    for invalid in [invalid, duplicate_models, foreign_provider] {
        let error = serde_json::from_value::<Readiness>(invalid)
            .unwrap()
            .validate()
            .unwrap_err();
        assert_eq!(error.kind, Kind::Validation);
        assert_eq!(error.status, None);
        assert_eq!(error.code, None);
        assert!(!error.retryable() && !error.definite());
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation runtime_readiness failed.")
        );
        for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!output.contains("PRIVATE"));
            assert!(!output.contains("https://"));
        }
    }
    let mut invalid = valid;
    invalid["unexpected"] = json!(true);
    assert!(serde_json::from_value::<Readiness>(invalid).is_err());
}
fn checkpoint() -> State {
    State {
        version: 3,
        records: vec![],
        campaign: Some(Campaign {
            campaign_id: uuid::Uuid::new_v4(),
            profile_username: Some("fixture_profile".into()),
            exhausted: false,
            processing_model_manifest: "a".repeat(64),
            processing_upgrade: None,
            job: Some(ActiveJob {
                job_id: uuid::Uuid::new_v4(),
                run_id: uuid::Uuid::new_v4(),
                lease_expires_at: "2026-01-01T00:00:00Z".into(),
                resolution_intent: None,
            }),
        }),
    }
}
fn identity(state: &State) -> Identity {
    let campaign = state.campaign.as_ref().unwrap();
    Identity {
        campaign_id: campaign.campaign_id,
        job_id: campaign.job.as_ref().map(|job| job.job_id),
    }
}
fn job_path(state: &State) -> String {
    format!("/api/v1/jobs/{}/status", identity(state).job_id.unwrap())
}
fn status(state: &State, kind: &str) -> Value {
    let id = identity(state);
    json!({"job_id":id.job_id,"campaign_id":id.campaign_id,"state":kind,"terminal":(["failed","succeeded","cancelled"].contains(&kind)),"browser_sealed":false,"processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}})
}
/// What the answer to some requests has to say, which the record keeps.
fn binding(operation: &str) -> Option<crate::records::journal::ReceiptBinding> {
    use crate::records::journal::{
        AcquisitionSkipExpectation, PostSealExpectation, ReceiptBinding,
    };
    let shortcode = "CutOff".to_owned();
    match operation {
        "post.seal" => Some(ReceiptBinding::PostSeal(PostSealExpectation {
            post_id: 1,
            shortcode,
            expected_assets: 1,
        })),
        "post.skip" => Some(ReceiptBinding::AcquisitionSkip(
            AcquisitionSkipExpectation { shortcode },
        )),
        _ => None,
    }
}
#[test]
fn work_is_put_aside_and_taken_back_whatever_a_stop_cut_off() {
    use crate::records::journal::Record;
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().canonicalize().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let file = path.join("protocol-outbox.json");
    // Only an earlier version asked for an upgrade, and its work begins anew.
    let requests = crate::records::journal::REQUESTS
        .iter()
        .filter(|operation| **operation != "job.processing_upgrade");
    for (operation, claimed) in requests.flat_map(|operation| {
        let first = matches!(*operation, "agent.heartbeat" | "job.claim");
        [(operation, true), (operation, false)]
            .into_iter()
            .filter(move |(_, claimed)| *claimed || first)
    }) {
        let mut first = checkpoint();
        let campaign = first.campaign.as_mut().unwrap();
        let run = campaign.job.as_ref().unwrap().run_id;
        if !claimed {
            campaign.job = None;
        }
        first.records.push(Record {
            request_id: uuid::Uuid::new_v4(),
            run_identity: if matches!(*operation, "agent.heartbeat" | "job.claim") {
                campaign.campaign_id
            } else {
                run
            },
            operation: (*operation).into(),
            request_sha256: "b".repeat(64),
            created_at: "2026-01-01T00:00:00Z".into(),
            response_binding: binding(operation),
        });
        let expected = identity(&first);
        let original = serde_json::to_vec_pretty(&first).unwrap();
        bootstrap::atomic_private(&file, &original, true).unwrap();
        move_checkpoint(&owner, owner.snapshot().unwrap(), expected, false).unwrap();
        // Another profile takes the place, and is put aside too.
        let mut second = checkpoint();
        let campaign = second.campaign.as_mut().unwrap();
        campaign.profile_username = Some("another_profile".into());
        campaign.job = None;
        bootstrap::atomic_private(&file, &serde_json::to_vec(&second).unwrap(), true).unwrap();
        assert!(move_checkpoint(&owner, owner.snapshot().unwrap(), expected, true).is_err());
        move_checkpoint(&owner, owner.snapshot().unwrap(), identity(&second), false).unwrap();
        move_checkpoint(&owner, owner.snapshot().unwrap(), expected, true).unwrap();
        assert_eq!(fs::read(&file).unwrap(), original, "{operation}");
        let snapshot = owner.snapshot().unwrap();
        assert!(
            snapshot
                .saved
                .iter()
                .any(|state| identity(&second).matches(state))
        );
        owner.discard(&second).unwrap();
        owner.discard(&first).unwrap();
        assert!(owner.snapshot().unwrap().current.campaign.is_none());
    }
}
#[tokio::test]
async fn genuine_catalog_projection_preserves_saved_identity_and_disables_save_at_capacity() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    for (count, state, disposition, cooldown, folder) in [
        (1, "paused", "resumable", "blocked", None),
        (
            MAX_SAVED_RUNS,
            "queued",
            "resumable",
            "ready",
            Some("뷰티 사진"),
        ),
    ] {
        let mut current = checkpoint();
        current.campaign.as_mut().unwrap().processing_model_manifest =
            APPROVED_MODEL_MANIFEST.into();
        let saved = (0..count)
            .map(|_| {
                let mut state = checkpoint();
                state.campaign.as_mut().unwrap().job = None;
                state
            })
            .collect::<Vec<_>>();
        let local = Snapshot { current, saved };
        let agent = uuid::Uuid::new_v4();
        let mut choice = json!({"id":1,"username":"fixture_profile"});
        if let Some(folder) = folder {
            choice["folder"] = json!(folder);
        }
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"agent_id":agent,"profiles":[choice],"next_after_profile_id":null}),
                ),
                Reply::Json(200, status(&local.current, state)),
            ],
            agent,
        )
        .await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut line = String::new();
        // The app reads all the time. A list this long does not fit into the pipe of a Mac.
        let (summary, read) = tokio::join!(
            profiles_from_api(&peer.client, agent, &pipe, &local, |_| false),
            reader.read_line(&mut line)
        );
        assert_eq!(summary.unwrap()["profiles"], 1);
        read.unwrap();
        let frame: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame.as_object().unwrap().len(), 7);
        assert_eq!(frame["profiles"], json!([choice]));
        assert_eq!(frame["recovery"]["disposition"], disposition);
        assert_eq!(frame["cooldown_readiness"], cooldown);
        assert_eq!(frame["saved_runs"].as_array().unwrap().len(), count);
        assert_eq!(
            frame["saved_runs"][0]["campaign_id"],
            identity(&local.saved[0]).campaign_id.to_string()
        );
        assert_eq!(frame["can_save_current"], count < MAX_SAVED_RUNS);
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert!(requests[0].path.contains("/profiles?"));
        assert!(requests[0].authenticated && requests[0].profile_folders_requested);
        assert!(requests[1].path.ends_with("/status"));
        assert!(!requests[1].profile_folders_requested);
    }
}
/// The app refuses an answer that it does not expect, and then shows nothing at all. So
/// it is tested with everything that can be told here: desktop/tests/host/catalog.test.mjs
#[tokio::test]
async fn the_app_is_tested_with_what_is_told_here() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let agent = uuid::Uuid::new_v4();
    let run = |number: u128, name: Option<&str>, job: bool| {
        let mut state = checkpoint();
        let campaign = state.campaign.as_mut().unwrap();
        campaign.campaign_id = uuid::Uuid::from_u128(number);
        campaign.profile_username = name.map(Into::into);
        campaign.processing_model_manifest = APPROVED_MODEL_MANIFEST.into();
        match campaign.job.as_mut().filter(|_| job) {
            Some(job) => job.job_id = uuid::Uuid::from_u128(number + 1),
            None => campaign.job = None,
        }
        state
    };
    let mut lines = Vec::new();
    for (whose, name) in [("one", Some("fixture_profile")), ("all", None)] {
        for (kind, pending, parked) in [
            ("nothing", 0, false),
            ("no job yet", 0, false),
            ("queued", 0, false),
            ("queued", 1, false),
            ("queued", 0, true),
            ("leased", 0, false),
            ("running", 0, false),
            ("processing", 1, false),
            ("paused", 0, false),
            ("succeeded", 0, false),
            ("failed", 0, false),
            ("failed", 1, false),
            ("failed", 0, true),
            ("cancelled", 0, false),
            ("cancelled", 1, false),
            ("unknown", 0, false),
            ("away", 0, false),
        ] {
            let mut current = run(16, name, kind != "no job yet");
            if parked {
                let job = current.campaign.as_mut().unwrap().job.as_mut().unwrap();
                job.resolution_intent = Some("park_profile".into());
            }
            if kind == "nothing" {
                current = State::default();
            }
            let local = Snapshot {
                current,
                saved: vec![run(32, None, true), run(48, Some("another_profile"), true)],
            };
            let mut answers = std::collections::BTreeMap::new();
            for (index, state) in std::iter::once(&local.current)
                .chain(&local.saved)
                .enumerate()
                .filter(|(_, state)| state.campaign.as_ref().is_some_and(|c| c.job.is_some()))
            {
                let mut told = status(state, if index == 0 { kind } else { "queued" });
                if index == 0 {
                    told["processing"]["pending"] = json!(pending);
                    told["processing"]["total"] = json!(pending);
                }
                answers.insert(job_path(state), told);
            }
            let peer = Peer::answering(agent, move |request| match answers.get(&request.path) {
                Some(told) if told["state"] == "unknown" => Reply::Json(
                    503,
                    json!({"code":"service_unavailable","message":"Temporary fixture outage."}),
                ),
                Some(told) => Reply::Json(200, told.clone()),
                None => Reply::Json(
                    200,
                    json!({"agent_id":agent,"profiles":[{"id":1,"username":"another_profile"},{"id":7,"username":"fixture_profile","folder":"뷰티 사진"}],"next_after_profile_id":null}),
                ),
            })
            .await;
            let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
            native.set_nonblocking(true).unwrap();
            let output = rustix::io::dup(&engine).unwrap();
            let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let ok = kind != "away";
            if ok {
                profiles_from_api(&peer.client, agent, &pipe, &local, |_| true)
                    .await
                    .unwrap();
            } else {
                profiles_away(&pipe, &local, &Error::new(Kind::Transport))
                    .await
                    .unwrap();
            }
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let frame: Value = serde_json::from_str(&line).unwrap();
            let case = format!("{whose}, {kind}, pending {pending}, parked {parked}");
            lines.push(json!({"case": case, "ok": ok, "frame": frame}).to_string());
        }
    }
    let told = lines.join("\n") + "\n";
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("desktop")
        .join("tests")
        .join("fixtures")
        .join("engine-profiles.jsonl");
    if std::env::var_os("MUSELENS_WRITE_FIXTURES").is_some() {
        fs::write(&file, &told).unwrap();
    }
    assert!(
        fs::read_to_string(&file).unwrap() == told,
        "The engine tells something else now. Run this test with MUSELENS_WRITE_FIXTURES=1, then the tests of the app."
    );
}
/// The database of the server went back to an older backup, and knows neither job. One of
/// them still waits for an answer that can never come.
#[tokio::test]
async fn work_that_the_server_does_not_know_is_forgotten() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().canonicalize().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    drop(OwnedRuns::acquire(&path).unwrap());
    for waiting in [false, true] {
        let mut state = checkpoint();
        if waiting {
            let campaign = state.campaign.as_ref().unwrap();
            state.records.push(crate::records::journal::Record {
                request_id: uuid::Uuid::new_v4(),
                run_identity: campaign.job.as_ref().unwrap().run_id,
                operation: "job.release".into(),
                request_sha256: "a".repeat(64),
                created_at: "2026-01-01T00:00:00.000000Z".into(),
                response_binding: None,
            });
        }
        let bytes = serde_json::to_vec(&state).unwrap();
        bootstrap::atomic_private(&path.join("protocol-outbox.json"), &bytes, true).unwrap();
        let agent = uuid::Uuid::new_v4();
        let job = job_path(&state);
        let peer = Peer::answering(agent, move |request| {
            if request.path == job {
                Reply::Json(404, json!({"code":"not_found","message":"No such job."}))
            } else {
                Reply::Json(
                    200,
                    json!({"agent_id":agent,"profiles":[],"next_after_profile_id":null}),
                )
            }
        })
        .await;
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let local = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
        let mut lines = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap()).lines();
        let (listed, told) = tokio::join!(
            profiles_from_api(&peer.client, agent, &pipe, &local, |state| {
                OwnedRuns::acquire(&path)
                    .and_then(|owner| owner.discard(state))
                    .is_ok()
            }),
            async { lines.next_line().await.unwrap().unwrap() }
        );
        listed.unwrap();
        assert!(told.contains("work_unknown"), "{told}");
        let frame: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(frame["recovery"], Value::Null);
        let left = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
        assert!(left.current.campaign.is_none() && left.current.records.is_empty());
    }
}
/// Cancelled work leaves this computer, but not while a photo of it is on its way.
#[tokio::test]
async fn work_that_the_server_ended_is_forgotten() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().canonicalize().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let states = [checkpoint(), checkpoint(), checkpoint(), checkpoint()];
    {
        let owner = OwnedRuns::acquire(&path).unwrap();
        for state in states.iter().rev() {
            let bytes = serde_json::to_vec(state).unwrap();
            bootstrap::atomic_private(&path.join("protocol-outbox.json"), &bytes, true).unwrap();
            if state != &states[0] {
                owner.save(identity(state), state).unwrap();
            }
        }
    }
    let agent = uuid::Uuid::new_v4();
    let mut waiting = status(&states[2], "cancelled");
    waiting["processing"]["pending"] = json!(1);
    waiting["processing"]["total"] = json!(1);
    let mut answers = std::collections::BTreeMap::from([
        (job_path(&states[0]), status(&states[0], "cancelled")),
        (job_path(&states[1]), status(&states[1], "cancelled")),
        (job_path(&states[2]), waiting),
        (job_path(&states[3]), status(&states[3], "queued")),
    ]);
    let peer = Peer::answering(agent, move |request| {
        Reply::Json(
            200,
            answers
                .remove(&request.path)
                .unwrap_or(json!({"agent_id":agent,"profiles":[],"next_after_profile_id":null})),
        )
    })
    .await;
    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let local = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
    let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
    let mut line = String::new();
    let (listed, read) = tokio::join!(
        profiles_from_api(&peer.client, agent, &pipe, &local, |ended| {
            OwnedRuns::acquire(&path)
                .and_then(|owner| owner.discard(ended))
                .is_ok()
        }),
        reader.read_line(&mut line)
    );
    listed.unwrap();
    read.unwrap();
    let frame: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(frame["recovery"], Value::Null);
    let listed = |runs: &Value| {
        runs.as_array()
            .unwrap()
            .iter()
            .map(|run| run["campaign_id"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>()
    };
    let kept = states[2..]
        .iter()
        .map(|state| identity(state).campaign_id.to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(listed(&frame["saved_runs"]), kept);
    let left = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
    assert!(left.current.campaign.is_none());
    assert_eq!(left.saved.len(), 2);
}
