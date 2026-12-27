//! Actual executable, inherited pipes, bounded frames and clean child lifecycle.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
struct ChildPipe {
    child: Child,
    input: Option<ChildStdin>,
    frames: Receiver<Value>,
}
impl ChildPipe {
    fn spawn() -> Self {
        Self::spawn_with(&["fixture"])
    }
    fn spawn_with(arguments: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_muselens-engine"));
        #[cfg(windows)]
        command.env("MUSELENS_HOST_OS_VERSION", "10.0.19045");
        let mut child = command
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = child.stdout.take().unwrap();
        let (tx, frames) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut bytes = Vec::new();
                let n = reader.read_until(b'\n', &mut bytes).unwrap();
                if n == 0 {
                    return;
                }
                assert!(n <= 1_048_576);
                let value = serde_json::from_slice::<Value>(&bytes).unwrap();
                if tx.send(value).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            input,
            frames,
        }
    }
    fn send(&mut self, value: &Value) {
        let mut bytes = serde_json::to_vec(value).unwrap();
        bytes.push(b'\n');
        self.input.as_mut().unwrap().write_all(&bytes).unwrap();
    }
    fn next(&self) -> Value {
        self.frames
            .recv_timeout(Duration::from_secs(10))
            .expect("bounded child protocol response")
    }
    fn acknowledge_readiness(&mut self) {
        let request = self.next();
        assert_eq!(request["op"], "processing_readiness");
        assert_eq!(request["generation"], 0);
        self.send(&json!({"v":1,"type":"response","id":request["id"],"generation":0,"ok":true,"result":readiness().to_string()}));
        let processing = self.next();
        assert_eq!(processing["type"], "processing");
        assert_eq!(processing["snapshot"]["provider"], "onnx_cpu");
        let progress = self.next();
        assert_eq!(progress["type"], "progress");
        let snapshot: muselens_client_engine::progress::Snapshot =
            serde_json::from_value(progress["snapshot"].clone()).unwrap();
        snapshot.validate().unwrap();
        assert_eq!(snapshot.profile, "fixture_profile");
        assert_eq!(
            snapshot.phase,
            muselens_client_engine::progress::Phase::Preparing
        );
        assert_eq!(snapshot.scope_total, None);
    }
    fn finish(&mut self, expected: i32) {
        self.input.take();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(expected));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "child must terminate after its result"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            self.frames
                .recv_timeout(Duration::from_millis(500))
                .is_err()
        );
    }
}

fn private_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap().join("private");
    muselens_client_engine::bootstrap::private_directory(&root, true).unwrap();
    (directory, root)
}

#[test]
fn actual_child_offline_catalog_keeps_saved_checkpoints_visible_without_browser_or_fake_success() {
    use muselens_client_engine::{
        bootstrap::{self, Bootstrap, ControlPlane},
        journal::{Campaign, State},
        saved_runs::{Identity, OwnedRuns},
    };
    use std::fs;
    use uuid::Uuid;
    let (_fixture, path) = private_fixture();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let saved = State {
        version: 3,
        records: vec![],
        campaign: Some(Campaign {
            campaign_id: Uuid::new_v4(),
            profile_username: Some("saved_profile".into()),
            exhausted: false,
            job: None,
            processing_model_manifest: "a".repeat(64),
            processing_upgrade: None,
        }),
    };
    bootstrap::atomic_private(
        &path.join("protocol-outbox.json"),
        &serde_json::to_vec_pretty(&saved).unwrap(),
        false,
    )
    .unwrap();
    let saved_id = saved.campaign.as_ref().unwrap().campaign_id;
    owner
        .save(
            Identity {
                campaign_id: saved_id,
                job_id: None,
            },
            &saved,
        )
        .unwrap();
    let mut current = saved.clone();
    current.campaign.as_mut().unwrap().campaign_id = Uuid::new_v4();
    current.campaign.as_mut().unwrap().profile_username = Some("current_profile".into());
    let current_bytes = serde_json::to_vec_pretty(&current).unwrap();
    bootstrap::atomic_private(&path.join("protocol-outbox.json"), &current_bytes, false).unwrap();
    let bootstrap = Bootstrap {
        bootstrap_version: 1,
        control_plane: ControlPlane {
            api_url: "http://192.168.0.10:8081".into(),
            agent_id: Uuid::new_v4(),
            token_file: path.join("absent.token"),
        },
    };
    let bootstrap_path = path.join("bootstrap.toml");
    bootstrap::atomic_private(
        &bootstrap_path,
        toml::to_string(&bootstrap).unwrap().as_bytes(),
        false,
    )
    .unwrap();
    drop(owner);
    let mut child =
        ChildPipe::spawn_with(&["profiles", "--bootstrap", bootstrap_path.to_str().unwrap()]);
    child.send(&json!({"v":1,"type":"config"}));
    let frame = child.next();
    assert_eq!(frame["type"], "profiles");
    assert_eq!(frame.as_object().unwrap().len(), 7);
    assert_eq!(frame["profiles"], json!([]));
    assert_eq!(frame["can_save_current"], false);
    assert_eq!(frame["cooldown_readiness"], "blocked");
    assert_eq!(frame["recovery"]["disposition"], "needs_attention");
    assert_eq!(frame["saved_runs"].as_array().unwrap().len(), 1);
    assert_eq!(frame["saved_runs"][0]["campaign_id"], saved_id.to_string());
    assert_eq!(frame["saved_runs"][0]["disposition"], "needs_attention");
    let result = child.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    child.finish(1);
    assert_eq!(
        fs::read(path.join("protocol-outbox.json")).unwrap(),
        current_bytes
    );
    assert_eq!(
        OwnedRuns::read(&path)
            .unwrap()
            .snapshot()
            .unwrap()
            .saved
            .len(),
        1
    );
}

#[test]
fn actual_child_save_and_restore_are_final_only_and_preserve_the_unclaimed_campaign() {
    use muselens_client_engine::{
        bootstrap::{self, Bootstrap, ControlPlane},
        journal::{Campaign, State},
        saved_runs::OwnedRuns,
    };
    use std::fs;
    use uuid::Uuid;
    let (_fixture, path) = private_fixture();
    let owner = OwnedRuns::acquire(&path).unwrap();
    let campaign = Uuid::new_v4();
    let state = State {
        version: 3,
        records: vec![],
        campaign: Some(Campaign {
            campaign_id: campaign,
            profile_username: Some("fixture_profile".into()),
            exhausted: false,
            job: None,
            processing_model_manifest: "a".repeat(64),
            processing_upgrade: None,
        }),
    };
    let bytes = serde_json::to_vec_pretty(&state).unwrap();
    bootstrap::atomic_private(&path.join("protocol-outbox.json"), &bytes, false).unwrap();
    let agent = Uuid::new_v4();
    let token = path.join("agent.token");
    bootstrap::write_token(&token, &format!("iga1.{agent}.{}", "f".repeat(48))).unwrap();
    let bootstrap = Bootstrap {
        bootstrap_version: 1,
        control_plane: ControlPlane {
            api_url: "http://192.168.0.10:8081".into(),
            agent_id: agent,
            token_file: token,
        },
    };
    let bootstrap_path = path.join("bootstrap.toml");
    bootstrap::atomic_private(
        &bootstrap_path,
        toml::to_string(&bootstrap).unwrap().as_bytes(),
        false,
    )
    .unwrap();
    drop(owner);
    for mode in ["save-run", "restore-run"] {
        let campaign = campaign.to_string();
        let mut child = ChildPipe::spawn_with(&[
            mode,
            "--bootstrap",
            bootstrap_path.to_str().unwrap(),
            "--expected-campaign-id",
            &campaign,
        ]);
        child.send(&json!({"v":1,"type":"config"}));
        let result = child.next();
        assert_eq!(result["type"], "result");
        assert_eq!(result["ok"], true);
        child.finish(0);
        let snapshot = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
        if mode == "save-run" {
            assert!(snapshot.current.campaign.is_none());
            assert_eq!(snapshot.saved.len(), 1);
        } else {
            assert_eq!(
                snapshot.current.campaign.unwrap().campaign_id.to_string(),
                campaign
            );
            assert!(snapshot.saved.is_empty());
        }
    }
    assert_eq!(fs::read(path.join("protocol-outbox.json")).unwrap(), bytes);
}
fn readiness() -> Value {
    let manifest: Value =
        serde_json::from_str(muselens_client_engine::host_files::PROCESSING_MANIFEST).unwrap();
    let models: Vec<_> = manifest["model_artifacts"]["models"]
        .as_object()
        .unwrap()
        .values()
        .map(|model| model["model_id"].clone())
        .collect();
    json!({
        "provider":"onnx_cpu", "model_manifest":manifest["model_manifest_sha256"],
        "detector_version":manifest["analyzer_version"],
        "decision_policy_version":manifest["decision_policy_version"],
        "preprocessing_manifest_sha256":manifest["preprocessing_manifest_sha256"], "models":models
    })
}
impl Drop for ChildPipe {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
#[test]
fn fixture_exercises_real_serial_sessions_and_eof() {
    let mut p = ChildPipe::spawn();
    p.send(&json!({"v":1,"type":"config"}));
    let mut previous = 0;
    let mut generations = Vec::new();
    let mut progress_frames = 0;
    loop {
        let frame = p.next();
        if frame["type"] == "result" {
            assert_eq!(frame["ok"], true);
            assert_eq!(frame["summary"]["checks"], 6);
            break;
        }
        if frame["type"] == "processing" {
            assert_eq!(frame["snapshot"]["provider"], "onnx_cpu");
            continue;
        }
        if frame["type"] == "progress" {
            assert_eq!(frame.as_object().unwrap().len(), 3);
            let snapshot: muselens_client_engine::progress::Snapshot =
                serde_json::from_value(frame["snapshot"].clone()).unwrap();
            snapshot.validate().unwrap();
            assert_eq!(snapshot.profile, "fixture_profile");
            assert_eq!(snapshot.profile_total, None);
            assert_eq!(snapshot.scope_total, None);
            progress_frames += 1;
            continue;
        }
        assert_eq!(frame["type"], "request");
        assert_eq!(frame["id"].as_u64(), Some(previous + 1));
        previous += 1;
        let generation = frame["generation"].as_u64().unwrap();
        let result = match frame["op"].as_str().unwrap() {
            "processing_readiness" => {
                assert_eq!(generation, 0);
                readiness().to_string()
            }
            "begin" => {
                assert!(generation > 0);
                generations.push(generation);
                "ready".to_owned()
            }
            "close" => "closed".to_owned(),
            "evaluate" => {
                let script = frame["args"]["script"].as_str().unwrap();
                if script == "String(6*7)" {
                    "42".to_owned()
                } else if script.contains("typeof window.fixtureRender") {
                    "unavailable".to_owned()
                } else {
                    "restored".to_owned()
                }
            }
            _ => panic!("unexpected fixture operation"),
        };
        p.send(&json!({"v":1,"type":"response","id":previous,"generation":generation,"ok":true,"result":result}));
    }
    assert_eq!(generations, vec![1, 2]);
    assert_eq!(previous, 8);
    assert_eq!(progress_frames, 1);
    p.finish(0);
}
#[test]
fn stale_session_cannot_acknowledge_begin() {
    let mut p = ChildPipe::spawn();
    p.send(&json!({"v":1,"type":"config"}));
    p.acknowledge_readiness();
    let request = p.next();
    assert_eq!(request["op"], "begin");
    p.send(&json!({"v":1,"type":"response","id":request["id"],"generation":0,"ok":true,"result":"ready"}));
    let result = p.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    p.finish(1);
}
#[test]
fn duplicate_configuration_is_rejected_without_browser_commands() {
    let mut p = ChildPipe::spawn();
    p.input
        .as_mut()
        .unwrap()
        .write_all(b"{\"v\":1,\"type\":\"config\",\"v\":1}\n")
        .unwrap();
    let result = p.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    p.finish(1);
}
#[test]
fn premature_input_eof_is_failure() {
    let mut p = ChildPipe::spawn();
    p.send(&json!({"v":1,"type":"config"}));
    p.acknowledge_readiness();
    assert_eq!(p.next()["op"], "begin");
    p.input.take();
    let result = p.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    p.finish(1);
}
#[test]
#[cfg(windows)]
fn stop_frame_cancels_without_being_consumed_as_the_configuration_or_ack() {
    let mut child = ChildPipe::spawn();
    child.send(&json!({"v":1,"type":"stop"}));
    child.send(&json!({"v":1,"type":"config"}));
    child.acknowledge_readiness();
    let result = child.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    child.finish(130);
}
#[test]
fn unverified_processing_manifest_fails_before_browser_or_server_work() {
    let mut p = ChildPipe::spawn();
    p.send(&json!({"v":1,"type":"config"}));
    let request = p.next();
    assert_eq!(request["op"], "processing_readiness");
    assert_eq!(request["generation"], 0);
    let mut invalid = readiness();
    invalid["preprocessing_manifest_sha256"] = json!("0".repeat(64));
    p.send(&json!({"v":1,"type":"response","id":request["id"],"generation":0,"ok":true,"result":invalid.to_string()}));
    let result = p.next();
    assert_eq!(result["type"], "result");
    assert_eq!(result["ok"], false);
    p.finish(1);
}
