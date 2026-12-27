//! Verified native processing identity and bootstrap-only read operations.
use crate::{
    api::ApiClient,
    bootstrap::{self, Bootstrap},
    error::{Error, Kind, LocalOperation, Result},
    journal::State,
    lease::Cancellation,
    pace::Pace,
    pipe::NativePipe,
    platform::{Current, Decoder, ImageDecoder, Platform},
    recovery,
    saved_runs::{Identity, MAX_SAVED_RUNS, OwnedRuns, Snapshot},
    strict_json,
};
use futures_util::{StreamExt, stream};
use muselens_core::situations::News;
use muselens_core::{
    contracts::{
        agents::{AgentConnectionStatusResponse, AgentProfilesResponse},
        updates::CAPABILITY,
    },
    media::{ANALYZER_VERSION, APPROVED_MODEL_MANIFEST, DECISION_POLICY_VERSION},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
pub const BROWSER: &str = "chrome";
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Readiness {
    pub provider: String,
    pub model_manifest: String,
    pub detector_version: String,
    pub decision_policy_version: String,
    pub preprocessing_manifest_sha256: String,
    pub models: Vec<String>,
}
impl Readiness {
    fn validate(&self) -> Result<()> {
        let result = (|| {
            let manifest =
                strict_json::parse(crate::host_files::PROCESSING_MANIFEST.as_bytes(), 65536)?;
            let preprocessing = manifest["preprocessing_manifest_sha256"]
                .as_str()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let models = manifest["model_artifacts"]["models"]
                .as_object()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let expected = models
                .values()
                .map(|model| {
                    model["model_id"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| Error::new(Kind::Protocol))
                })
                .collect::<Result<BTreeSet<_>>>()?;
            if !Decoder::PROVIDERS.contains(&self.provider.as_str())
                || self.model_manifest != APPROVED_MODEL_MANIFEST
                || self.detector_version != ANALYZER_VERSION
                || self.decision_policy_version != DECISION_POLICY_VERSION
                || self.preprocessing_manifest_sha256 != preprocessing
                || muselens_core::canonical::sha256(&manifest["preprocessing"])? != preprocessing
                || muselens_core::canonical::sha256(&manifest["model_artifacts"])?
                    != self.model_manifest
                || expected.len() != 1
                || self.models.len() != 1
                || self.models.iter().cloned().collect::<BTreeSet<_>>() != expected
            {
                return Err(Error::new(Kind::Validation));
            }
            Ok(())
        })();
        result.map_err(|error: Error| error.at_local_operation(LocalOperation::RuntimeReadiness))
    }
}
#[derive(Clone)]
pub struct Runtime {
    pub name: String,
    pub readiness: Readiness,
    pub os_version: String,
}
impl Runtime {
    pub async fn detect(pipe: &NativePipe, name: Option<&str>) -> Result<Self> {
        let result = async {
            let reply = pipe
                .request(0, "processing_readiness", json!({}), 600.0)
                .await?;
            let readiness: Readiness =
                serde_json::from_value(strict_json::parse(reply.as_bytes(), 1_048_576)?)
                    .map_err(|_| Error::new(Kind::Protocol))?;
            readiness.validate()?;
            pipe.processing(&readiness.provider, None).await?;
            let name = name.unwrap_or("Instagram Chromium client").to_owned();
            if name.is_empty()
                || name.len() > 128
                || !name.as_bytes()[0].is_ascii_alphanumeric()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._ -".contains(&b))
            {
                return Err(Error::new(Kind::Protocol));
            }
            let os_version = Current::os_version().ok_or_else(|| Error::new(Kind::Protocol))?;
            Ok(Self {
                name,
                readiness,
                os_version,
            })
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::RuntimeReadiness))
    }
    pub fn capabilities(&self) -> Value {
        let mut providers = vec!["onnx_cpu"];
        if self.readiness.provider != "onnx_cpu" {
            providers.push(self.readiness.provider.as_str());
        }
        json!({"browser":BROWSER,"architecture":std::env::consts::ARCH,"os_version":self.os_version,"client_processing_contracts":[1],"analysis_policy_contracts":[2,3],"profile_scope_contracts":[1],"claim_conflict_reasons":true,"resume_discovery_contracts":[1],"ownership_skip_contracts":[1],"post_skip_contracts":[2,1],"covered_posts_contracts":[1],"pace_contracts":[1],CAPABILITY:[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[self.readiness.model_manifest],"analysis_providers":providers})
    }
    pub fn heartbeat(&self) -> Value {
        json!({"app_version":muselens_core::PRODUCT_VERSION,"protocol_version":1,"capabilities":self.capabilities()})
    }
}
pub async fn check(path: &Path, pipe: &NativePipe) -> Result<BTreeMap<String, u64>> {
    let b = bootstrap::load(path)?;
    let client = ApiClient::enrolled(&b)?;
    let status: AgentConnectionStatusResponse = client
        .read(
            &format!("/api/v1/agents/{}/status", b.control_plane.agent_id),
            None,
        )
        .await?;
    if status.agent_id != b.control_plane.agent_id {
        return Err(Error::new(Kind::Protocol));
    }
    pipe.news(
        News::Connected,
        None,
        "Authenticated Docker API connection is ready.",
        false,
    )
    .await?;
    Ok(BTreeMap::from([("checks".to_owned(), 1)]))
}
pub async fn profiles(path: &Path, pipe: &Arc<NativePipe>) -> Result<BTreeMap<String, u64>> {
    let b = bootstrap::load(path)?;
    let folder = state_paths(&b)?;
    let local = OwnedRuns::read(folder)?.snapshot()?;
    // While something else owns the runs, the ended ones stay for the next look.
    let forget = |ended: &State| {
        OwnedRuns::acquire(folder)
            .and_then(|owner| owner.discard(ended))
            .is_ok()
    };
    let result = match ApiClient::enrolled(&b) {
        Ok(client) => {
            profiles_from_api(&client, b.control_plane.agent_id, pipe, &local, forget).await
        }
        Err(error) => Err(error),
    };
    if result.is_ok()
        && let Ok(client) = ApiClient::enrolled(&b)
        && let Ok(pace) = Pace::open(&client, pipe.clone(), pace_file(&b)?)
    {
        // What happened by hand on Instagram should not wait for the next run. Nobody
        // signed in, or an older server, changes nothing about the list.
        let _ = pace.refresh(&Cancellation::default()).await;
    }
    if let Err(error) = &result {
        profiles_away(pipe, &local, error).await?;
    }
    result
}
/// What is known here while the server tells nothing.
async fn profiles_away(pipe: &NativePipe, local: &Snapshot, error: &Error) -> Result<()> {
    let current = recovery::unavailable(&local.current, recovery::transient_status_read(error));
    let saved = local
        .saved
        .iter()
        .filter_map(|state| recovery::unavailable(state, false).recovery)
        .collect::<Vec<_>>();
    pipe.profiles(
        json!([]),
        json!(current.recovery),
        json!(saved),
        false,
        current.cooldown_readiness,
    )
    .await
}
async fn profiles_from_api(
    client: &ApiClient,
    agent_id: uuid::Uuid,
    pipe: &NativePipe,
    local: &Snapshot,
    forget: impl Fn(&State) -> bool,
) -> Result<BTreeMap<String, u64>> {
    let mut choices = Vec::new();
    let mut seen = BTreeSet::new();
    let mut after = 0i64;
    loop {
        let page: AgentProfilesResponse = client
            .read(
                &format!(
                    "/api/v1/agents/{}/profiles?after_profile_id={after}&limit=100",
                    agent_id
                ),
                None,
            )
            .await?;
        if page.agent_id != agent_id || page.profiles.len() > 100 {
            return Err(Error::new(Kind::Protocol));
        }
        let count = page.profiles.len();
        for item in page.profiles {
            if item.id <= after || !seen.insert(item.username.clone()) || choices.len() >= 10000 {
                return Err(Error::new(Kind::Protocol));
            }
            after = item.id;
            choices.push(item);
        }
        match page.next_after_profile_id {
            None => break,
            Some(cursor) if count == 100 && cursor == after && choices.len() < 10000 => {}
            _ => return Err(Error::new(Kind::Protocol)),
        }
    }
    let mut states = vec![&local.current];
    states.extend(local.saved.iter());
    let mut projections = states
        .iter()
        .map(|state| recovery::unavailable(state, true))
        .collect::<Vec<_>>();
    let mut pending = stream::iter(states.into_iter().enumerate())
        .map(|(index, state)| async move { (index, recovery::selection(client, state).await) })
        .buffer_unordered(4);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while let Ok(Some((index, projection))) =
        tokio::time::timeout_at(deadline, pending.next()).await
    {
        projections[index] = projection?;
    }
    let states = std::iter::once(&local.current).chain(&local.saved);
    for (state, projection) in states.zip(&mut projections) {
        if projection.ended && forget(state) {
            *projection = recovery::unavailable(&State::default(), false);
        }
    }
    let current = projections.remove(0);
    let saved = projections
        .into_iter()
        .filter_map(|projection| projection.recovery)
        .collect::<Vec<_>>();
    let count = choices.len() as u64;
    pipe.profiles(
        json!(choices),
        json!(current.recovery),
        json!(saved),
        current.can_save_current && saved.len() < MAX_SAVED_RUNS,
        current.cooldown_readiness,
    )
    .await?;
    Ok(BTreeMap::from([("profiles".to_owned(), count)]))
}

/// Explicit local move only; this mode never starts a campaign or model/browser.
pub async fn move_run(
    path: &Path,
    expected: Identity,
    restore: bool,
) -> Result<BTreeMap<String, u64>> {
    let bootstrap = bootstrap::load(path)?;
    let owner = OwnedRuns::acquire(state_paths(&bootstrap)?)?;
    let snapshot = owner.snapshot()?;
    move_checkpoint(
        &owner,
        &ApiClient::enrolled(&bootstrap)?,
        snapshot,
        expected,
        restore,
    )
    .await
}
async fn move_checkpoint(
    owner: &OwnedRuns,
    api: &ApiClient,
    snapshot: Snapshot,
    expected: Identity,
    restore: bool,
) -> Result<BTreeMap<String, u64>> {
    let state = if restore {
        snapshot
            .saved
            .iter()
            .find(|state| expected.matches(state))
            .ok_or_else(|| Error::new(Kind::SavedRunRefused))?
    } else {
        &snapshot.current
    };
    recovery::authorize_transition(api, state, expected).await?;
    if restore {
        owner.restore(expected, state)?;
    } else {
        owner.save(expected, state)?;
    }
    Ok(BTreeMap::from([(
        "saved_runs".to_owned(),
        owner.snapshot()?.saved.len() as u64,
    )]))
}
pub fn pace_file(b: &Bootstrap) -> Result<PathBuf> {
    Ok(state_paths(b)?.join("pace.json"))
}
pub fn state_paths(b: &Bootstrap) -> Result<&Path> {
    b.control_plane
        .token_file
        .parent()
        .ok_or_else(|| Error::new(Kind::Bootstrap))
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        journal::{ActiveJob, Campaign},
        test_http::{Peer, Reply},
    };
    use std::{fs, os::unix::fs::PermissionsExt};
    fn ready() -> Value {
        let m: Value = serde_json::from_str(crate::host_files::PROCESSING_MANIFEST).unwrap();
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
        let cpu_policy = muselens_core::media::AnalysisPolicy::create_person_only(
            muselens_core::media::PersonFilter {
                device: "cpu".into(),
                ..Default::default()
            },
        )
        .unwrap();
        muselens_core::processing::validate_capabilities(&accelerated.capabilities(), &cpu_policy)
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
    #[tokio::test]
    async fn save_other_profile_then_restore_keeps_campaigns_and_uses_only_read_only_status() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().canonicalize().unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = checkpoint();
        let expected = identity(&first);
        let original = serde_json::to_vec_pretty(&first).unwrap();
        bootstrap::atomic_private(&path.join("protocol-outbox.json"), &original, false).unwrap();
        let peer = Peer::start(
            vec![
                Reply::Json(200, status(&first, "queued")),
                Reply::Json(200, status(&first, "paused")),
            ],
            uuid::Uuid::new_v4(),
        )
        .await;
        move_checkpoint(
            &owner,
            &peer.client,
            owner.snapshot().unwrap(),
            expected,
            false,
        )
        .await
        .unwrap();
        let mut second = checkpoint();
        let campaign = second.campaign.as_mut().unwrap();
        campaign.profile_username = Some("another_profile".into());
        campaign.job = None;
        bootstrap::atomic_private(
            &path.join("protocol-outbox.json"),
            &serde_json::to_vec(&second).unwrap(),
            false,
        )
        .unwrap();
        let quiet = Peer::start(vec![], uuid::Uuid::new_v4()).await;
        move_checkpoint(
            &owner,
            &quiet.client,
            owner.snapshot().unwrap(),
            identity(&second),
            false,
        )
        .await
        .unwrap();
        assert!(quiet.finish().await.is_empty());
        move_checkpoint(
            &owner,
            &peer.client,
            owner.snapshot().unwrap(),
            expected,
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            fs::read(path.join("protocol-outbox.json")).unwrap(),
            original
        );
        let snapshot = owner.snapshot().unwrap();
        assert_eq!(snapshot.saved.len(), 1);
        assert!(identity(&second).matches(&snapshot.saved[0]));
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert!(
            requests
                .iter()
                .all(|request| request.path.ends_with("/status")
                    && request.authenticated
                    && request.idempotency.is_none()
                    && request.body.is_null())
        );
    }
    #[tokio::test]
    async fn live_remote_lease_or_unavailable_status_preserves_the_current_checkpoint() {
        for response in [
            Reply::Json(200, status(&checkpoint(), "running")),
            Reply::Json(
                503,
                json!({"code":"service_unavailable","message":"Temporary fixture outage."}),
            ),
        ] {
            let fixture = tempfile::tempdir().unwrap();
            let path = fixture.path().canonicalize().unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            let owner = OwnedRuns::acquire(&path).unwrap();
            let current = checkpoint();
            let original = serde_json::to_vec(&current).unwrap();
            bootstrap::atomic_private(&path.join("protocol-outbox.json"), &original, false)
                .unwrap();
            let response = match response {
                Reply::Json(200, _) => Reply::Json(200, status(&current, "running")),
                other => other,
            };
            let peer = Peer::start(vec![response], uuid::Uuid::new_v4()).await;
            assert!(
                move_checkpoint(
                    &owner,
                    &peer.client,
                    owner.snapshot().unwrap(),
                    identity(&current),
                    false
                )
                .await
                .is_err()
            );
            assert_eq!(
                fs::read(path.join("protocol-outbox.json")).unwrap(),
                original
            );
            assert!(owner.snapshot().unwrap().saved.is_empty());
            assert_eq!(peer.finish().await.len(), 1);
        }
    }
    #[tokio::test]
    async fn genuine_catalog_projection_preserves_saved_identity_and_disables_save_at_capacity() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        for (count, state, disposition, cooldown, folder) in [
            (1, "paused", "needs_attention", "blocked", None),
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
            .join("../desktop/tests/fixtures/engine-profiles.jsonl");
        if std::env::var_os("MUSELENS_WRITE_FIXTURES").is_some() {
            fs::write(&file, &told).unwrap();
        }
        assert!(
            fs::read_to_string(&file).unwrap() == told,
            "The engine tells something else now. Run this test with MUSELENS_WRITE_FIXTURES=1, then the tests of the app."
        );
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
                bootstrap::atomic_private(&path.join("protocol-outbox.json"), &bytes, true)
                    .unwrap();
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
                answers.remove(&request.path).unwrap_or(
                    json!({"agent_id":agent,"profiles":[],"next_after_profile_id":null}),
                ),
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
}
