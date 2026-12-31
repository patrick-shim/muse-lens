//! Schema-three metadata journal. Every mutation key precedes its network exchange.
mod bindings;
mod file;
mod in_list;
mod lock;
mod retry;
use crate::{
    app::bootstrap,
    base::{
        error::{Error, Kind, Result},
        strict_json,
    },
    platform::{Directory, FileLock, FileStamp, NativeLock, PrivateDirectory, Stamp},
};
pub use bindings::*;
use chrono::{DateTime, Utc};
pub(crate) use file::parse_state;
use file::*;
pub use lock::*;
use muselens_core::contracts::{
    Validate,
    discovery::{
        PostDeferRequest, PostDeferRequestReason, PostDeferRequestStage, PostDeferResponse,
        PostDeferResponseState, PostSealRequest, PostSealResponse, PostSkipRequest,
        PostSkipResponse, PostSkipResponseState,
    },
    jobs::{ClaimResponse, ProcessingUpgradeRequest, ProcessingUpgradeResponse},
};
pub use retry::{RetryIdentity, retry_target};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use uuid::Uuid;

/// Every request that is written down before it is sent, as a stop or a power cut can take its
/// answer away. `campaign/answers.rs` knows the answer to each.
pub const REQUESTS: [&str; 18] = [
    "agent.heartbeat",
    "asset.analysis",
    "asset.preflight",
    "job.browser_seal",
    "job.claim",
    "job.discoveries",
    "job.events",
    "job.fail",
    "job.heartbeat",
    "job.processing_upgrade",
    "job.release",
    "post.defer",
    "post.inspect",
    "post.resume",
    "post.seal",
    "post.skip",
    "upload.content",
    "upload.initialize",
];

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActiveJob {
    pub job_id: Uuid,
    pub run_id: Uuid,
    pub lease_expires_at: String,
    pub resolution_intent: Option<String>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub campaign_id: Uuid,
    pub profile_username: Option<String>,
    pub exhausted: bool,
    pub job: Option<ActiveJob>,
    pub processing_model_manifest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing_upgrade: Option<ProcessingUpgradeResponse>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub request_id: Uuid,
    pub run_identity: Uuid,
    pub operation: String,
    pub request_sha256: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_binding: Option<ReceiptBinding>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub version: u8,
    pub campaign: Option<Campaign>,
    pub records: Vec<Record>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            version: 3,
            campaign: None,
            records: Vec::new(),
        }
    }
}
const LAST_RUN: &str = "last-run.json";
/// A run and what proves to the server that it is ours.
#[derive(Deserialize, Serialize)]
pub(crate) struct LastRun {
    pub job_id: Uuid,
    pub lease: Value,
}
pub struct Journal {
    path: PathBuf,
    mutex: Mutex<()>,
}
/// A line for each profile that the owner was asked about: how it stands, the campaign and the
/// name. Earlier versions wrote no such word, and before the owner had seen the question. Their
/// lines are no answer, and they take none of these for one.
const ASKED_WHOSE: &str = "asked-whose.txt";
/// The question is open. A run that goes on by itself does not answer it.
const ASKED: &str = "asked";
/// The owner said that it is the same person.
const SAME: &str = "same";
/// More than all runs that can be kept hold together. The oldest go first.
const MOST_ASKED: usize = 1000;
/// By its name, because that is what may have gone to somebody else. A profile that got another
/// name on the server is asked about anew.
fn whose(stands: &str, campaign: Uuid, profile: &str) -> String {
    format!("{stands} {campaign} {profile}")
}

impl Journal {
    /// The folder of the work, where other runs are kept beside this one.
    pub(crate) fn folder(&self) -> Option<&Path> {
        self.path.parent()
    }
    pub fn open(path: PathBuf) -> Result<Self> {
        bootstrap::private_directory(
            path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?,
            true,
        )?;
        let journal = Self {
            path,
            mutex: Mutex::new(()),
        };
        journal.state()?;
        Ok(journal)
    }
    pub fn existing(path: &Path) -> Result<State> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(_) => Err(Error::new(Kind::Bootstrap)),
            Ok(_) => {
                let lock = path.with_file_name(format!(
                    "{}.lock",
                    path.file_name()
                        .ok_or_else(|| Error::new(Kind::Bootstrap))?
                        .to_string_lossy()
                ));
                let _guard = StateLock::acquire(&lock, false, Duration::from_secs(5))?;
                load(path)
            }
        }
    }
    fn transaction<T>(
        &self,
        change: bool,
        operation: impl FnOnce(&mut State) -> Result<T>,
    ) -> Result<T> {
        let _thread = self.mutex.lock().map_err(|_| Error::new(Kind::Protocol))?;
        let lock = self.path.with_file_name(format!(
            "{}.lock",
            self.path
                .file_name()
                .ok_or_else(|| Error::new(Kind::Bootstrap))?
                .to_string_lossy()
        ));
        let _process = StateLock::acquire(&lock, true, Duration::from_secs(5))?;
        let mut state = load(&self.path)?;
        let result = operation(&mut state)?;
        if change {
            let bytes = muselens_core::base::canonical::to_string(&state)?.into_bytes();
            if bytes.len() > 1_048_576 {
                return Err(Error::new(Kind::Protocol));
            }
            bootstrap::atomic_private(&self.path, &bytes, true)?;
        }
        Ok(result)
    }
    /// Whether the owner still has to be asked whose profile it is, which is until they answer.
    /// The open question is kept, so that only an answer to it counts. It has a file of its own,
    /// as an earlier version reads no journal with more.
    pub(crate) fn asks_whose(&self, job: &ClaimResponse) -> Result<bool> {
        if self.told_whose(job) {
            return Ok(false);
        }
        let question = whose(ASKED, job.campaign_id, &job.profile.username);
        let mut lines = self.asked();
        if !lines.contains(&question) {
            lines.push(question);
            self.keep_asked(&lines)?;
        }
        Ok(true)
    }
    /// The owner's own word that it still is the same person. It answers only the open question
    /// about this profile during this campaign.
    pub(crate) fn answer_whose(&self, campaign: Uuid, profile: &str) -> Result<()> {
        let question = whose(ASKED, campaign, profile);
        let mut lines = self.asked();
        let Some(at) = lines.iter().position(|line| *line == question) else {
            return Ok(());
        };
        lines.remove(at);
        lines.push(whose(SAME, campaign, profile));
        self.keep_asked(&lines)
    }
    /// The owner was asked about this profile during this campaign, and said that it is the same.
    pub(crate) fn told_whose(&self, job: &ClaimResponse) -> bool {
        self.asked()
            .contains(&whose(SAME, job.campaign_id, &job.profile.username))
    }
    /// The owner was asked about this profile, in whatever campaign, and has not answered since.
    pub(crate) fn still_asks_whose(&self, profile: &str) -> bool {
        let asked = self.asked();
        let last = asked
            .iter()
            .rev()
            .filter_map(|line| line.split_once(' '))
            .find(|(_, of)| of.split_once(' ').is_some_and(|(_, name)| name == profile));
        last.is_some_and(|(stands, _)| stands == ASKED)
    }
    fn asked(&self) -> Vec<String> {
        let text = fs::read_to_string(self.path.with_file_name(ASKED_WHOSE)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
    fn keep_asked(&self, lines: &[String]) -> Result<()> {
        let kept = lines[lines.len().saturating_sub(MOST_ASKED)..].join("\n");
        let path = self.path.with_file_name(ASKED_WHOSE);
        bootstrap::atomic_private(&path, kept.as_bytes(), true)
    }
    /// The run that works now, so that the next start can end it if this one ends without a
    /// goodbye. It has a file of its own, as an earlier version reads no journal with more.
    pub(crate) fn keep_last_run(&self, run: &LastRun) -> Result<()> {
        let bytes = muselens_core::base::canonical::to_string(run)?.into_bytes();
        bootstrap::atomic_private(&self.path.with_file_name(LAST_RUN), &bytes, true)
    }
    pub(crate) fn last_run(&self) -> Result<Option<LastRun>> {
        let path = self.path.with_file_name(LAST_RUN);
        if !path.exists() {
            return Ok(None);
        }
        // Whoever cannot read it waits, as everybody did before there was this file.
        Ok(bootstrap::read_regular(&path, 4096, true)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()))
    }
    pub(crate) fn forget_last_run(&self) -> Result<()> {
        match fs::remove_file(self.path.with_file_name(LAST_RUN)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::new(Kind::Bootstrap))
            }
            _ => Ok(()),
        }
    }
    pub fn state(&self) -> Result<State> {
        self.transaction(false, |s| Ok(s.clone()))
    }
    /// The caller holds the run lock and has just verified this exact failed server job.
    /// Archive durability precedes the one atomic transition to a new, unclaimed campaign.
    pub fn prepare_retry(&self, expected: RetryIdentity, manifest: &str) -> Result<Uuid> {
        self.transaction(true, |state| {
            let profile = retry_target(state, expected)?.to_owned();
            if !hash(manifest) {
                return Err(Error::new(Kind::RetryRefused));
            }
            self.anew(state, Some(profile), manifest)
        })
    }
    /// The run of an earlier model is not gone on with. A new one takes its place, and the
    /// server ends what is left of the old one as soon as the new one asks for work: what was
    /// accepted stays, and only the posts that are not finished are looked at. What the old run
    /// still wanted to know of the server is kept in the archive and is of no use any more.
    pub fn begin_anew(&self, campaign: Uuid, manifest: &str) -> Result<Uuid> {
        self.transaction(true, |state| {
            let earlier = required(state, campaign)?;
            if !hash(manifest) {
                return Err(Error::new(Kind::Protocol));
            }
            let profile = earlier.profile_username.clone();
            self.anew(state, profile, manifest)
        })
    }
    fn anew(&self, state: &mut State, profile: Option<String>, manifest: &str) -> Result<Uuid> {
        let original = bootstrap::read_regular(&self.path, 1_048_576, true)?;
        if parse_state(&original)? != *state {
            return Err(Error::new(Kind::RetryRefused));
        }
        let archive_root = self
            .path
            .parent()
            .ok_or_else(|| Error::new(Kind::Bootstrap))?
            .join("retry-recovery");
        publish_archive(&archive_root, &original, Uuid::new_v4())?;
        let campaign_id = Uuid::new_v4();
        *state = State {
            version: 3,
            campaign: Some(Campaign {
                campaign_id,
                profile_username: profile,
                exhausted: false,
                job: None,
                processing_model_manifest: manifest.to_owned(),
                processing_upgrade: None,
            }),
            records: Vec::new(),
        };
        Ok(campaign_id)
    }
    pub fn begin(&self, id: Uuid, profile: Option<String>, manifest: &str) -> Result<Campaign> {
        self.transaction(true, |s| {
            if let Some(c) = &s.campaign {
                if c.campaign_id != id
                    || c.profile_username != profile
                    || c.processing_model_manifest != manifest
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(c.clone());
            }
            if !hash(manifest) {
                return Err(Error::new(Kind::Protocol));
            }
            let c = Campaign {
                campaign_id: id,
                profile_username: profile,
                exhausted: false,
                job: None,
                processing_model_manifest: manifest.to_owned(),
                processing_upgrade: None,
            };
            s.campaign = Some(c.clone());
            Ok(c)
        })
    }
    pub fn checkpoint(
        &self,
        campaign: Uuid,
        job: Uuid,
        run: Uuid,
        expiry: DateTime<Utc>,
    ) -> Result<()> {
        self.transaction(true, |s| {
            let c = required(s, campaign)?;
            if c.exhausted || c.job.as_ref().is_some_and(|j| j.job_id != job) {
                return Err(Error::new(Kind::Protocol));
            }
            c.job = Some(ActiveJob {
                job_id: job,
                run_id: run,
                lease_expires_at: expiry.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
                resolution_intent: None,
            });
            Ok(())
        })
    }
    /// The server is through with this job, so nothing that was asked during its runs matters any
    /// more. A record that stayed would keep the whole campaign from its end.
    pub fn clear_job(&self, campaign: Uuid, job: Uuid) -> Result<()> {
        self.transaction(true, |s| {
            let c = required(s, campaign)?;
            if c.job.as_ref().is_some_and(|j| j.job_id != job) {
                return Err(Error::new(Kind::Protocol));
            }
            c.job = None;
            s.records.retain(|record| record.run_identity == campaign);
            Ok(())
        })?;
        // It said goodbye.
        self.forget_last_run()
    }
    pub fn exhausted(&self, campaign: Uuid) -> Result<()> {
        self.transaction(true, |s| {
            let c = required(s, campaign)?;
            if c.job.is_some() {
                return Err(Error::new(Kind::Protocol));
            }
            c.exhausted = true;
            Ok(())
        })
    }
    pub fn finish(&self, campaign: Uuid) -> Result<()> {
        self.transaction(true, |s| {
            let c = required(s, campaign)?;
            if !c.exhausted || c.job.is_some() || !s.records.is_empty() {
                return Err(Error::new(Kind::Protocol));
            }
            s.campaign = None;
            Ok(())
        })
    }
    pub fn key(&self, run: Uuid, operation: &str, request: &Value) -> Result<Uuid> {
        self.bound_key(run, operation, request, None)
    }
    pub fn bound_key(
        &self,
        run: Uuid,
        operation: &str,
        request: &Value,
        response_binding: Option<&ReceiptBinding>,
    ) -> Result<Uuid> {
        if !REQUESTS.contains(&operation) {
            // Nobody could settle it after a stop, and the work would never go on again.
            return Err(Error::new(Kind::Protocol));
        }
        ReceiptBinding::validate_operation(operation, response_binding)?;
        let digest = digest(operation, request)?;
        self.transaction(true, |s| {
            let c = s
                .campaign
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let expected = if matches!(operation, "agent.heartbeat" | "job.claim") {
                c.campaign_id
            } else {
                c.job
                    .as_ref()
                    .ok_or_else(|| Error::new(Kind::Protocol))?
                    .run_id
            };
            if run != expected {
                return Err(Error::new(Kind::Protocol));
            }
            if let Some(ReceiptBinding::ProcessingUpgrade(upgrade)) = response_binding
                && (c.exhausted
                    || upgrade.request.campaign_id != c.campaign_id
                    || upgrade.request.previous_model_manifest_sha256
                        != c.processing_model_manifest
                    || c.job
                        .as_ref()
                        .is_none_or(|job| job.resolution_intent.is_some())
                    || s.records.iter().any(|record| {
                        record.operation != operation
                            || record.run_identity != run
                            || record.request_sha256 != digest
                            || record.response_binding.as_ref() != response_binding
                    }))
            {
                return Err(Error::new(Kind::Protocol));
            }
            if let Some(binding) = response_binding {
                binding.validate_request(
                    request,
                    c.job.as_ref().ok_or_else(|| Error::new(Kind::Protocol))?,
                )?;
            }
            if let Some(record) = s.records.iter().find(|r| {
                r.run_identity == run && r.operation == operation && r.request_sha256 == digest
            }) {
                if record.response_binding.as_ref() != response_binding {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(record.request_id);
            }
            if s.records.len() >= 1000 {
                return Err(Error::new(Kind::Protocol));
            }
            let id = Uuid::new_v4();
            s.records.push(Record {
                request_id: id,
                run_identity: run,
                operation: operation.to_owned(),
                request_sha256: digest,
                created_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
                response_binding: response_binding.cloned(),
            });
            Ok(id)
        })
    }
    pub fn commit_processing_upgrade(
        &self,
        expected: &ProcessingUpgradeExpectation,
        value: Value,
    ) -> Result<()> {
        let response = expected.response(value)?;
        let request_sha256 = digest("job.processing_upgrade", &expected.receipt()?)?;
        let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
        self.transaction(true, |state| {
            let campaign = state
                .campaign
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if campaign.campaign_id != expected.request.campaign_id || campaign.exhausted {
                return Err(Error::new(Kind::Protocol));
            }
            if campaign.processing_model_manifest == response.model_manifest_sha256
                && campaign.processing_upgrade.as_ref() == Some(&response)
                && state.records.is_empty()
            {
                return Ok(());
            }
            let job = campaign
                .job
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if job.job_id != expected.job_id
                || job.run_id != expected.request.previous_run_id
                || job.resolution_intent.is_some()
                || campaign.processing_model_manifest
                    != expected.request.previous_model_manifest_sha256
                || state.records.len() != 1
                || state.records[0].operation != "job.processing_upgrade"
                || state.records[0].run_identity != job.run_id
                || state.records[0].request_sha256 != request_sha256
                || state.records[0].response_binding.as_ref() != Some(&binding)
            {
                return Err(Error::new(Kind::Protocol));
            }
            let campaign = state
                .campaign
                .as_mut()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            campaign.processing_model_manifest = response.model_manifest_sha256.clone();
            campaign.processing_upgrade = Some(response.clone());
            state.records.clear();
            Ok(())
        })
    }
    pub fn complete(&self, id: Uuid) -> Result<()> {
        self.transaction(true, |s| {
            s.records.retain(|r| r.request_id != id);
            Ok(())
        })
    }
}
fn required(s: &mut State, id: Uuid) -> Result<&mut Campaign> {
    let c = s
        .campaign
        .as_mut()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if c.campaign_id != id {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(c)
}
pub fn digest(operation: &str, request: &Value) -> Result<String> {
    if !operation_valid(operation) || !request.is_object() {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(hex::encode(muselens_core::base::canonical::request_digest(
        operation, request,
    )?))
}
pub fn envelope(
    job: Uuid,
    shortcode: Option<&str>,
    asset: Option<i64>,
    body: &Value,
) -> Result<Value> {
    let mut request = body
        .as_object()
        .cloned()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    request.insert("job_id".to_owned(), json!(job));
    if let Some(s) = shortcode {
        request.insert("shortcode".to_owned(), json!(s));
    }
    if let Some(id) = asset {
        request.insert("asset_id".to_owned(), json!(id));
    }
    Ok(Value::Object(request))
}
#[cfg(all(test, unix))]
mod tests;
