//! Verified native processing identity and bootstrap-only read operations.
use crate::{
    app::{
        bootstrap::{self, Bootstrap},
        pipe::NativePipe,
    },
    base::{
        error::{Error, Kind, LocalOperation, Result},
        strict_json,
    },
    pace::permits::Pace,
    platform::{Current, Decoder, ImageDecoder, Platform},
    records::{
        journal::State,
        saved_runs::{Identity, MAX_SAVED_RUNS, OwnedRuns, Snapshot},
    },
    server::{
        api::ApiClient,
        recovery::{self, Over},
    },
    waiting::cancellation::Cancellation,
};
use futures_util::{StreamExt, stream};
use muselens_core::base::situations::News;
use muselens_core::{
    computers::connecting::{COMPUTER_NAME, MACHINE, machine_hash},
    contracts::{
        agents::{AgentConnectionStatusResponse, AgentProfilesResponse},
        updates::CAPABILITY,
    },
    photos::media::{ANALYZER_VERSION, APPROVED_MODEL_MANIFEST, DECISION_POLICY_VERSION},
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
            let manifest = strict_json::parse(
                crate::base::host_files::PROCESSING_MANIFEST.as_bytes(),
                65536,
            )?;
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
                || muselens_core::base::canonical::sha256(&manifest["preprocessing"])?
                    != preprocessing
                || muselens_core::base::canonical::sha256(&manifest["model_artifacts"])?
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
            if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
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
        let mut known = json!({"browser":BROWSER,"architecture":std::env::consts::ARCH,"os_version":self.os_version,"client_processing_contracts":[1],"analysis_policy_contracts":[2,3],"profile_scope_contracts":[1],"claim_conflict_reasons":true,"resume_discovery_contracts":[1],"ownership_skip_contracts":[1],"post_skip_contracts":[2,1],"covered_posts_contracts":[1],"known_posts_contracts":[1],"open_list_contracts":[1],"pace_contracts":[1],CAPABILITY:[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[self.readiness.model_manifest],"analysis_providers":providers});
        // The server knows this machine again when its system was installed anew.
        if let Some(machine) = Current::machine().and_then(|number| machine_hash(&number)) {
            known[MACHINE] = json!(machine);
        }
        if let Some(name) = crate::platform::host_name() {
            known[COMPUTER_NAME] = json!(name);
        }
        known
    }
    pub fn heartbeat(&self) -> Value {
        json!({"app_version":muselens_core::CLIENT_VERSION,"protocol_version":1,"capabilities":self.capabilities()})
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
    let runs = OwnedRuns::read(folder)?;
    tell_damaged(pipe, runs.set_damaged_aside()?).await?;
    let local = runs.snapshot()?;
    // The ended ones are forgotten below by an owner of their own.
    drop(runs);
    // While something else owns the runs, the ended ones stay for the next look.
    let forget = |ended: &State| {
        OwnedRuns::acquire(folder)
            .and_then(|owner| owner.discard(ended))
            .is_ok()
    };
    let result = match ApiClient::enrolled(&b) {
        Ok(client) => {
            let client = client.with_trace(pipe.clone());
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
/// Tells the owner of runs that could not be read any more and were set aside.
pub(crate) async fn tell_damaged(pipe: &NativePipe, files: usize) -> Result<()> {
    if files == 0 {
        return Ok(());
    }
    pipe.news(
        News::WorkDamaged,
        None,
        &format!(
            "{files} files of unfinished work could not be read. They were put away in retry-recovery, and the profiles are read again."
        ),
        true,
    )
    .await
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
        if let Some(over) = projection.over
            && forget(state)
        {
            if over == Over::Unknown {
                pipe.news(
                    News::WorkUnknown,
                    None,
                    "The server does not know this unfinished work any more. It was put away here, and the profile is read again.",
                    true,
                )
                .await?;
            }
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
        current.recovery.is_some() && saved.len() < MAX_SAVED_RUNS,
        current.cooldown_readiness,
    )
    .await?;
    Ok(BTreeMap::from([("profiles".to_owned(), count)]))
}

/// Explicit local move only; this mode never starts a campaign or model/browser.
pub fn move_run(path: &Path, expected: Identity, restore: bool) -> Result<BTreeMap<String, u64>> {
    let bootstrap = bootstrap::load(path)?;
    let owner = OwnedRuns::acquire(state_paths(&bootstrap)?)?;
    owner.set_damaged_aside()?;
    let snapshot = owner.snapshot()?;
    move_checkpoint(&owner, snapshot, expected, restore)
}
fn move_checkpoint(
    owner: &OwnedRuns,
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
mod tests;
