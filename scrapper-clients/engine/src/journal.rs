//! Schema-three metadata journal. Every mutation key precedes its network exchange.
use crate::{
    bootstrap,
    error::{Error, Kind, Result},
    platform::{Directory, FileLock, FileStamp, NativeLock, PrivateDirectory, Stamp},
    recovery::RetryIdentity,
    strict_json,
};
use chrono::{DateTime, Utc};
use scrapper_core::contracts::{
    Validate,
    discovery::{
        PostDeferRequest, PostDeferRequestReason, PostDeferRequestStage, PostDeferResponse,
        PostDeferResponseState, PostSealRequest, PostSealResponse, PostSkipRequest,
        PostSkipResponse, PostSkipResponseState,
    },
    jobs::{ProcessingUpgradeRequest, ProcessingUpgradeResponse},
};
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

/// Nonsecret response identity, attached atomically to its mutation receipt.
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "operation", content = "expected", deny_unknown_fields)]
pub enum ReceiptBinding {
    #[serde(rename = "post.seal")]
    PostSeal(PostSealExpectation),
    #[serde(rename = "post.defer")]
    OwnershipSkip(OwnershipSkipExpectation),
    #[serde(rename = "post.skip")]
    AcquisitionSkip(AcquisitionSkipExpectation),
    #[serde(rename = "job.processing_upgrade")]
    ProcessingUpgrade(ProcessingUpgradeExpectation),
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OwnershipSkipExpectation {
    pub shortcode: String,
}

impl OwnershipSkipExpectation {
    fn validate(&self) -> Result<()> {
        if !(1..=64).contains(&self.shortcode.len())
            || !self
                .shortcode
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }

    fn request(&self, receipt: &Value, job: Uuid) -> Result<PostDeferRequest> {
        self.validate()?;
        if receipt["job_id"] != job.to_string() || receipt["shortcode"] != self.shortcode {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = receipt
            .as_object()
            .cloned()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        body.remove("job_id");
        body.remove("shortcode");
        let request = PostDeferRequest::decode(Value::Object(body))?;
        if request.stage != PostDeferRequestStage::Ownership
            || request.reason != PostDeferRequestReason::OwnershipUnverified
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(request)
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionSkipExpectation {
    pub shortcode: String,
}
impl AcquisitionSkipExpectation {
    fn validate(&self) -> Result<()> {
        OwnershipSkipExpectation {
            shortcode: self.shortcode.clone(),
        }
        .validate()
    }
    fn request(&self, receipt: &Value, job: Uuid) -> Result<PostSkipRequest> {
        self.validate()?;
        if receipt["job_id"] != job.to_string() || receipt["shortcode"] != self.shortcode {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = receipt
            .as_object()
            .cloned()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        body.remove("job_id");
        body.remove("shortcode");
        Ok(PostSkipRequest::decode(Value::Object(body))?)
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProcessingUpgradeExpectation {
    pub job_id: Uuid,
    pub request: ProcessingUpgradeRequest,
}
impl ProcessingUpgradeExpectation {
    fn validate(&self) -> Result<()> {
        self.request.validate()?;
        if self.job_id.is_nil()
            || self.request.previous_model_manifest_sha256 == self.request.model_manifest_sha256
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn body(&self) -> Result<Value> {
        self.validate()?;
        serde_json::to_value(&self.request).map_err(crate::error::protocol)
    }
    pub fn receipt(&self) -> Result<Value> {
        envelope(self.job_id, None, None, &self.body()?)
    }
    pub fn response(&self, value: Value) -> Result<ProcessingUpgradeResponse> {
        self.validate()?;
        let response = ProcessingUpgradeResponse::decode(value)?;
        response.policy.validate_supported()?;
        if response.campaign_id != self.request.campaign_id
            || response.job_id != self.job_id
            || response.previous_run_id != self.request.previous_run_id
            || response.previous_model_manifest_sha256
                != self.request.previous_model_manifest_sha256
            || response.model_manifest_sha256 != self.request.model_manifest_sha256
            || response.policy.model_manifest_sha256 != response.model_manifest_sha256
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(response)
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PostSealExpectation {
    pub post_id: i64,
    pub shortcode: String,
    pub expected_assets: i64,
}
impl PostSealExpectation {
    fn validate(&self) -> Result<()> {
        PostSealResponse::decode(serde_json::to_value(self).map_err(crate::error::protocol)?)?;
        Ok(())
    }
    pub fn validate_response(&self, value: &Value) -> Result<()> {
        self.validate()?;
        let response = PostSealResponse::decode(value.clone())?;
        if response.post_id != self.post_id
            || response.shortcode != self.shortcode
            || response.expected_assets != self.expected_assets
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
}
impl ReceiptBinding {
    pub fn validate_dispatch(&self, path: &str, body: &Value, receipt: &Value) -> Result<()> {
        let expected = match self {
            Self::PostSeal(expected) => expected,
            Self::OwnershipSkip(expected) => {
                let job = receipt["job_id"]
                    .as_str()
                    .and_then(|value| Uuid::parse_str(value).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
                expected.request(receipt, job)?;
                PostDeferRequest::decode(body.clone())?;
                if path != format!("/api/v1/jobs/{job}/posts/{}/defer", expected.shortcode)
                    || envelope(job, Some(&expected.shortcode), None, body)? != *receipt
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::AcquisitionSkip(expected) => {
                let job = receipt["job_id"]
                    .as_str()
                    .and_then(|value| Uuid::parse_str(value).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
                expected.request(receipt, job)?;
                PostSkipRequest::decode(body.clone())?;
                if path != format!("/api/v1/jobs/{job}/posts/{}/skip", expected.shortcode)
                    || envelope(job, Some(&expected.shortcode), None, body)? != *receipt
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::ProcessingUpgrade(expected) => {
                if path != format!("/api/v1/jobs/{}/processing-upgrade", expected.job_id)
                    || body != &expected.body()?
                    || receipt != &expected.receipt()?
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
        };
        expected.validate()?;
        // Route identity belongs only to the envelope. Reject forbidden wire
        // fields before envelope construction can overwrite or discard them.
        PostSealRequest::decode(body.clone())?;
        let job = receipt["job_id"]
            .as_str()
            .and_then(|value| Uuid::parse_str(value).ok())
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let actual = envelope(job, Some(&expected.shortcode), None, body)?;
        if path != format!("/api/v1/jobs/{job}/posts/{}/seal", expected.shortcode)
            || digest("post.seal", &actual)? != digest("post.seal", receipt)?
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    fn validate_operation(operation: &str, binding: Option<&Self>) -> Result<()> {
        match (operation, binding) {
            ("post.seal", Some(Self::PostSeal(expected))) => expected.validate(),
            ("post.defer", Some(Self::OwnershipSkip(expected))) => expected.validate(),
            ("post.skip", Some(Self::AcquisitionSkip(expected))) => expected.validate(),
            ("job.processing_upgrade", Some(Self::ProcessingUpgrade(expected))) => {
                expected.validate()
            }
            ("post.seal" | "post.skip" | "job.processing_upgrade", None) | (_, Some(_)) => {
                Err(Error::new(Kind::Protocol))
            }
            (_, None) => Ok(()),
        }
    }
    fn validate_request(&self, request: &Value, job: &ActiveJob) -> Result<()> {
        let expected = match self {
            Self::PostSeal(expected) => expected,
            Self::OwnershipSkip(expected) => {
                if expected.request(request, job.job_id)?.run_id != job.run_id {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::AcquisitionSkip(expected) => {
                if expected.request(request, job.job_id)?.run_id != job.run_id {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::ProcessingUpgrade(expected) => {
                expected.validate()?;
                if expected.job_id != job.job_id
                    || expected.request.previous_run_id != job.run_id
                    || request != &expected.receipt()?
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
        };
        if request["job_id"] != job.job_id.to_string()
            || request["run_id"] != job.run_id.to_string()
            || request["shortcode"] != expected.shortcode
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = request.clone();
        let object = body
            .as_object_mut()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        object.remove("job_id");
        object.remove("shortcode");
        let body = PostSealRequest::decode(body)?;
        if body.slides.len() as i64 != expected.expected_assets
            || body.slides.iter().enumerate().any(|(offset, slide)| {
                slide.slide_index != offset as i64 + 1
                    || slide.stable_key
                        != format!("instagram:{}:{:04}", expected.shortcode, offset + 1)
            })
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn validate_response(&self, value: &Value) -> Result<()> {
        match self {
            Self::PostSeal(expected) => expected.validate_response(value),
            Self::OwnershipSkip(expected) => {
                expected.validate()?;
                let response = PostDeferResponse::decode(value.clone())?;
                if response.shortcode != expected.shortcode
                    || response.state != PostDeferResponseState::OwnershipSkipped
                {
                    return Err(Error::new(Kind::Protocol));
                }
                Ok(())
            }
            Self::AcquisitionSkip(expected) => {
                expected.validate()?;
                let response = PostSkipResponse::decode(value.clone())?;
                if response.shortcode != expected.shortcode
                    || response.state != PostSkipResponseState::AcquisitionSkipped
                {
                    return Err(Error::new(Kind::Protocol));
                }
                Ok(())
            }
            Self::ProcessingUpgrade(expected) => expected.response(value.clone()).map(|_| ()),
        }
    }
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
pub struct StateLock {
    _lock: NativeLock,
    directory: Directory,
}
impl StateLock {
    pub fn acquire(path: &Path, create: bool, wait: Duration) -> Result<Self> {
        let directory = Directory::open(
            path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?,
            false,
        )?;
        directory.private()?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::new(Kind::Bootstrap))?;
        let file = directory.open_file(name, create, true)?;
        let lock = NativeLock::acquire(file, wait)?;
        directory.verify_file(name, lock.file(), true)?;
        Ok(Self {
            _lock: lock,
            directory,
        })
    }
}
impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = self.directory.verify();
    }
}
pub struct Journal {
    path: PathBuf,
    mutex: Mutex<()>,
}
impl Journal {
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
            let bytes = scrapper_core::canonical::to_string(&state)?.into_bytes();
            if bytes.len() > 1_048_576 {
                return Err(Error::new(Kind::Protocol));
            }
            bootstrap::atomic_private(&self.path, &bytes, true)?;
        }
        Ok(result)
    }
    pub fn state(&self) -> Result<State> {
        self.transaction(false, |s| Ok(s.clone()))
    }
    /// The caller holds the run lock and has just verified this exact failed server job.
    /// Archive durability precedes the one atomic transition to a new, unclaimed campaign.
    pub fn prepare_retry(&self, expected: RetryIdentity, manifest: &str) -> Result<Uuid> {
        self.transaction(true, |state| {
            let profile = crate::recovery::retry_target(state, expected)?.to_owned();
            if !hash(manifest) {
                return Err(Error::new(Kind::RetryRefused));
            }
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
                    profile_username: Some(profile),
                    exhausted: false,
                    job: None,
                    processing_model_manifest: manifest.to_owned(),
                    processing_upgrade: None,
                }),
                records: Vec::new(),
            };
            Ok(campaign_id)
        })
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
    pub fn clear_job(&self, campaign: Uuid, job: Uuid) -> Result<()> {
        self.transaction(true, |s| {
            let c = required(s, campaign)?;
            if c.job.as_ref().is_some_and(|j| j.job_id != job) {
                return Err(Error::new(Kind::Protocol));
            }
            c.job = None;
            Ok(())
        })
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
fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn load(path: &Path) -> Result<State> {
    if let Err(e) = fs::symlink_metadata(path)
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return Ok(State::default());
    }
    parse_state(&bootstrap::read_regular(path, 1_048_576, true)?)
}
pub(crate) fn parse_state(bytes: &[u8]) -> Result<State> {
    let value = strict_json::parse(bytes, 1_048_576)?;
    let s: State = serde_json::from_value(value.clone()).map_err(|_| Error::new(Kind::Protocol))?;
    if s.version != 3 || s.records.len() > 1000 || (!s.records.is_empty() && s.campaign.is_none()) {
        return Err(Error::new(Kind::Protocol));
    }
    if let Some(c) = &s.campaign {
        if value["campaign"]["campaign_id"] != c.campaign_id.to_string()
            || !hash(&c.processing_model_manifest)
            || (c.exhausted && c.job.is_some())
            || c.profile_username.as_ref().is_some_and(|p| {
                scrapper_core::profiles::normalize_username(p).ok().as_ref() != Some(p)
            })
        {
            return Err(Error::new(Kind::Protocol));
        }
        if let Some(upgrade) = &c.processing_upgrade {
            upgrade.validate()?;
            upgrade.policy.validate()?;
            if upgrade.campaign_id != c.campaign_id
                || upgrade.model_manifest_sha256 != c.processing_model_manifest
                || upgrade.policy.model_manifest_sha256 != upgrade.model_manifest_sha256
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        if let Some(j) = &c.job
            && (value["campaign"]["job"]["job_id"] != j.job_id.to_string()
                || value["campaign"]["job"]["run_id"] != j.run_id.to_string()
                || !j.lease_expires_at.ends_with('Z')
                || DateTime::parse_from_rfc3339(&j.lease_expires_at).is_err()
                || j.resolution_intent
                    .as_deref()
                    .is_some_and(|i| i != "park_profile"))
        {
            return Err(Error::new(Kind::Protocol));
        }
    }
    let mut ids = BTreeSet::new();
    let mut digests = BTreeSet::new();
    for (index, r) in s.records.iter().enumerate() {
        ReceiptBinding::validate_operation(&r.operation, r.response_binding.as_ref())?;
        if !matches!(
            r.operation.as_str(),
            "post.seal" | "post.defer" | "post.skip" | "job.processing_upgrade"
        ) && value["records"][index].get("response_binding").is_some()
        {
            return Err(Error::new(Kind::Protocol));
        }
        if let Some(ReceiptBinding::ProcessingUpgrade(expected)) = &r.response_binding {
            let campaign = s
                .campaign
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let job = campaign
                .job
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if s.records.len() != 1
                || expected.request.campaign_id != campaign.campaign_id
                || expected.request.previous_model_manifest_sha256
                    != campaign.processing_model_manifest
                || expected.job_id != job.job_id
                || expected.request.previous_run_id != job.run_id
                || r.run_identity != job.run_id
                || r.request_sha256 != digest("job.processing_upgrade", &expected.receipt()?)?
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        if value["records"][index]["request_id"] != r.request_id.to_string()
            || value["records"][index]["run_identity"] != r.run_identity.to_string()
            || !operation_valid(&r.operation)
            || !hash(&r.request_sha256)
            || r.created_at.len() > 64
            || DateTime::parse_from_rfc3339(&r.created_at).is_err()
            || !ids.insert(r.request_id)
            || !digests.insert((
                r.run_identity,
                r.operation.clone(),
                r.request_sha256.clone(),
            ))
        {
            return Err(Error::new(Kind::Protocol));
        }
    }
    Ok(s)
}
/// A partial archive is retained as evidence and never reused or overwritten.
fn publish_archive(root: &Path, bytes: &[u8], identity: Uuid) -> Result<PathBuf> {
    let parent = Directory::open(
        root.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?,
        false,
    )?;
    parent.private()?;
    let directory = Directory::open(root, true)?;
    directory.private()?;
    parent.sync()?;
    let name = format!("failed-{identity}.json");
    let name = std::ffi::OsStr::new(&name);
    let mut file = directory.create_file(name)?;
    file.write_all(bytes).map_err(crate::error::filesystem)?;
    file.sync_all().map_err(crate::error::filesystem)?;
    file.seek(SeekFrom::Start(0))
        .map_err(crate::error::filesystem)?;
    let mut observed = Vec::new();
    Read::by_ref(&mut file)
        .take(1_048_577)
        .read_to_end(&mut observed)
        .map_err(crate::error::filesystem)?;
    if observed != bytes || FileStamp::of(&file)?.length() != bytes.len() as u64 {
        return Err(Error::new(Kind::Bootstrap));
    }
    directory.verify_file(name, &file, true)?;
    directory.sync()?;
    parent.verify()?;
    Ok(root.join(name))
}
fn operation_valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
}
pub fn digest(operation: &str, request: &Value) -> Result<String> {
    if !operation_valid(operation) || !request.is_object() {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(hex::encode(scrapper_core::canonical::request_digest(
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
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn membership_ignore_unknown_ack_preserves_exact_receipt_without_membership_promotion() {
        let (root, journal, job, _, _) = post_seal_fixture();
        let binding = ReceiptBinding::AcquisitionSkip(AcquisitionSkipExpectation {
            shortcode: "Registered".into(),
        });
        let mut body = crate::lease::lease_body(&job);
        body["stage"] = json!("membership");
        body["reason"] = json!("membership_unverified");
        body["attempts"] = json!(1);
        let request = envelope(job.job_id, Some("Registered"), None, &body).unwrap();
        let key = journal
            .bound_key(job.run_id, "post.skip", &request, Some(&binding))
            .unwrap();
        drop(journal);
        let reopened =
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
        let records = reopened.state().unwrap().records;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id, key);
        assert!(records[0].response_binding == Some(binding.clone()));
        assert!(
            binding
                .validate_response(
                    &json!({"post_id":1,"shortcode":"Other","state":"acquisition_skipped"})
                )
                .is_err()
        );
        assert_eq!(reopened.state().unwrap().records.len(), 1);
        binding
            .validate_response(
                &json!({"post_id":1,"shortcode":"Registered","state":"acquisition_skipped"}),
            )
            .unwrap();
        reopened.complete(key).unwrap();
        assert!(reopened.state().unwrap().records.is_empty());
    }

    #[test]
    fn acquisition_skip_recovery_preserves_exact_identity_and_unknown_acknowledgments() {
        let (root, journal, job, _, _) = post_seal_fixture();
        let binding = ReceiptBinding::AcquisitionSkip(AcquisitionSkipExpectation {
            shortcode: "FailedPost".into(),
        });
        let mut body = crate::lease::lease_body(&job);
        body["stage"] = json!("carousel");
        body["reason"] = json!("carousel_incomplete");
        body["attempts"] = json!(1);
        let request = envelope(job.job_id, Some("FailedPost"), None, &body).unwrap();
        let path = format!("/api/v1/jobs/{}/posts/FailedPost/skip", job.job_id);
        binding.validate_dispatch(&path, &body, &request).unwrap();
        let key = journal
            .bound_key(job.run_id, "post.skip", &request, Some(&binding))
            .unwrap();
        drop(journal);
        let reopened =
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
        let records = reopened.state().unwrap().records;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id, key);
        assert!(records[0].response_binding == Some(binding.clone()));
        let response = json!({"post_id":1,"shortcode":"FailedPost","state":"acquisition_skipped"});
        binding.validate_response(&response).unwrap();
        for invalid in [
            json!({"post_id":1,"shortcode":"AnotherPost","state":"acquisition_skipped"}),
            json!({"post_id":1,"shortcode":"FailedPost","state":"deferred_error"}),
        ] {
            assert!(binding.validate_response(&invalid).is_err());
        }
        assert!(
            binding
                .validate_dispatch(&path.replace("FailedPost", "Other"), &body, &request)
                .is_err()
        );
        body["attempts"] = json!(0);
        assert!(binding.validate_dispatch(&path, &body, &request).is_err());
        assert_eq!(reopened.state().unwrap().records.len(), 1);
        reopened.complete(key).unwrap();
        assert!(reopened.state().unwrap().records.is_empty());
    }

    #[test]
    fn ownership_skip_acknowledgment_binds_the_exact_defer() {
        let job = ActiveJob {
            job_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            lease_expires_at: String::new(),
            resolution_intent: None,
        };
        let binding = ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
            shortcode: "Known".to_owned(),
        });
        let mut body = json!({
            "run_id":job.run_id, "lease_token":"01234567890123456789012345678901",
            "fence_generation":1, "stage":"ownership", "reason":"ownership_unverified"
        });
        let path = format!("/api/v1/jobs/{}/posts/Known/defer", job.job_id);
        let request = envelope(job.job_id, Some("Known"), None, &body).unwrap();
        binding.validate_dispatch(&path, &body, &request).unwrap();
        binding.validate_request(&request, &job).unwrap();
        assert!(
            binding
                .validate_dispatch(&path.replace("Known", "Other"), &body, &request)
                .is_err()
        );
        body["reason"] = json!("navigation_failed");
        assert!(binding.validate_dispatch(&path, &body, &request).is_err());
        let mut response = json!({"post_id":1,"shortcode":"Known","state":"ownership_skipped"});
        binding.validate_response(&response).unwrap();
        response["state"] = json!("deferred_error");
        assert!(binding.validate_response(&response).is_err());
        response["state"] = json!("ownership_skipped");
        response["shortcode"] = json!("Other");
        assert!(binding.validate_response(&response).is_err());
    }

    fn post_seal_fixture() -> (
        tempfile::TempDir,
        Journal,
        scrapper_core::contracts::jobs::ClaimResponse,
        Value,
        ReceiptBinding,
    ) {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal =
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap();
        let job = crate::test_http::claim(Uuid::new_v4());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
            )
            .unwrap();
        journal
            .checkpoint(
                job.campaign_id,
                job.job_id,
                job.run_id,
                job.lease_expires_at.utc(),
            )
            .unwrap();
        let mut body = crate::lease::lease_body(&job);
        body["slides"] =
            json!([{"slide_index":1,"stable_key":"instagram:ExpectedPost:0001","kind":"photo"}]);
        let request = envelope(job.job_id, Some("ExpectedPost"), None, &body).unwrap();
        let binding = ReceiptBinding::PostSeal(PostSealExpectation {
            post_id: 91,
            shortcode: "ExpectedPost".into(),
            expected_assets: 1,
        });
        (root, journal, job, request, binding)
    }

    #[test]
    fn post_seal_context_is_atomic_private_metadata_and_existing_keys_require_exact_context() {
        let (_root, journal, job, request, binding) = post_seal_fixture();
        let original = std::fs::read(&journal.path).unwrap();
        assert!(journal.key(job.run_id, "post.seal", &request).is_err());
        assert_eq!(std::fs::read(&journal.path).unwrap(), original);
        let key = journal
            .bound_key(job.run_id, "post.seal", &request, Some(&binding))
            .unwrap();
        assert_eq!(
            journal
                .bound_key(job.run_id, "post.seal", &request, Some(&binding))
                .unwrap(),
            key
        );
        let original = std::fs::read(&journal.path).unwrap();
        let conflicting = ReceiptBinding::PostSeal(PostSealExpectation {
            post_id: 92,
            shortcode: "ExpectedPost".into(),
            expected_assets: 1,
        });
        assert!(
            journal
                .bound_key(job.run_id, "post.seal", &request, Some(&conflicting))
                .is_err()
        );
        assert_eq!(std::fs::read(&journal.path).unwrap(), original);
        let encoded = String::from_utf8(original).unwrap();
        assert!(
            !encoded.contains(&job.lease_token)
                && !encoded.contains("slides")
                && !encoded.contains("lease_token")
        );
        let state = parse_state(encoded.as_bytes()).unwrap();
        assert!(state.records[0].response_binding.as_ref() == Some(&binding));
        assert_eq!(
            state.records[0].request_sha256,
            digest("post.seal", &request).unwrap()
        );
        assert_eq!(state.records[0].run_identity, job.run_id);
    }

    #[test]
    fn post_seal_context_must_match_canonical_envelope_contiguous_slides_and_current_job() {
        let (_root, journal, job, request, binding) = post_seal_fixture();
        let original = std::fs::read(&journal.path).unwrap();
        for case in 0..8 {
            let mut changed = request.clone();
            match case {
                0 => changed["job_id"] = json!(Uuid::new_v4()),
                1 => changed["run_id"] = json!(Uuid::new_v4()),
                2 => changed["shortcode"] = json!("AnotherPost"),
                3 => changed["slides"] = json!([]),
                4 => changed["slides"][0]["stable_key"] = json!("instagram:AnotherPost:0001"),
                5 => changed["slides"][0]["slide_index"] = json!(2),
                6 => changed["slides"][0]["kind"] = json!("unknown"),
                _ => changed["unexpected"] = json!(true),
            }
            assert!(
                journal
                    .bound_key(job.run_id, "post.seal", &changed, Some(&binding))
                    .is_err()
            );
            assert_eq!(std::fs::read(&journal.path).unwrap(), original);
        }
        for expected in [
            PostSealExpectation {
                post_id: 0,
                shortcode: "ExpectedPost".into(),
                expected_assets: 1,
            },
            PostSealExpectation {
                post_id: 91,
                shortcode: "ExpectedPost".into(),
                expected_assets: 2,
            },
            PostSealExpectation {
                post_id: 91,
                shortcode: "bad/route".into(),
                expected_assets: 1,
            },
        ] {
            assert!(
                journal
                    .bound_key(
                        job.run_id,
                        "post.seal",
                        &request,
                        Some(&ReceiptBinding::PostSeal(expected))
                    )
                    .is_err()
            );
            assert_eq!(std::fs::read(&journal.path).unwrap(), original);
        }
        assert!(
            journal
                .bound_key(job.run_id, "post.resume", &request, Some(&binding))
                .is_err()
        );
    }

    #[test]
    fn post_seal_reader_requires_closed_valid_context_without_changing_other_record_shapes() {
        let (_root, journal, job, request, binding) = post_seal_fixture();
        journal
            .bound_key(job.run_id, "post.seal", &request, Some(&binding))
            .unwrap();
        let original = serde_json::to_value(journal.state().unwrap()).unwrap();
        for case in 0..7 {
            let mut value = original.clone();
            match case {
                0 => {
                    value["records"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("response_binding");
                }
                1 => value["records"][0]["response_binding"] = Value::Null,
                2 => value["records"][0]["response_binding"]["expected"]["post_id"] = json!(0),
                3 => value["records"][0]["response_binding"]["expected"]["extra"] = json!(true),
                4 => value["records"][0]["response_binding"]["extra"] = json!(true),
                5 => {
                    value["records"][0]["response_binding"]["expected"]["expected_assets"] =
                        json!(0)
                }
                _ => value["records"][0]["operation"] = json!("post.resume"),
            }
            assert!(parse_state(&serde_json::to_vec(&value).unwrap()).is_err());
        }
        let record = &journal.state().unwrap().records[0];
        journal.complete(record.request_id).unwrap();
        journal.key(job.run_id, "post.resume", &request).unwrap();
        let encoded = serde_json::to_value(journal.state().unwrap()).unwrap();
        assert_eq!(encoded["records"][0].as_object().unwrap().len(), 5);
        assert!(encoded["records"][0].get("response_binding").is_none());
        assert!(parse_state(&serde_json::to_vec(&encoded).unwrap()).is_ok());
    }
    #[test]
    fn keys_and_checkpoint_survive_restart() {
        let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let p = dir.path().join("journal.json");
        let j = Journal::open(p.clone()).unwrap();
        let c = Uuid::new_v4();
        j.begin(c, None, &"a".repeat(64)).unwrap();
        let b = json!({"x":1});
        let key = j.key(c, "job.claim", &b).unwrap();
        drop(j);
        let j = Journal::open(p).unwrap();
        assert_eq!(key, j.key(c, "job.claim", &b).unwrap());
        assert!(j.finish(c).is_err());
        j.complete(key).unwrap();
        j.exhausted(c).unwrap();
        j.finish(c).unwrap();
        assert!(j.state().unwrap().campaign.is_none());
    }
    #[test]
    fn read_only_absent_creates_nothing() {
        let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        let p = dir.path().join("absent.json");
        assert!(Journal::existing(&p).unwrap().campaign.is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    fn failed_checkpoint() -> (tempfile::TempDir, Journal, RetryIdentity) {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let journal = Journal::open(root.path().join("journal.json")).unwrap();
        let expected = RetryIdentity {
            campaign_id: Uuid::new_v4(),
            job_id: Uuid::new_v4(),
        };
        journal
            .begin(
                expected.campaign_id,
                Some("fixture_profile".into()),
                &"a".repeat(64),
            )
            .unwrap();
        journal
            .checkpoint(
                expected.campaign_id,
                expected.job_id,
                Uuid::new_v4(),
                Utc::now() - chrono::Duration::seconds(60),
            )
            .unwrap();
        (root, journal, expected)
    }
    fn processing_upgrade_checkpoint() -> (
        tempfile::TempDir,
        Journal,
        ProcessingUpgradeExpectation,
        Value,
    ) {
        let (root, journal, identity) = failed_checkpoint();
        journal
            .transaction(true, |state| {
                state.campaign.as_mut().unwrap().processing_model_manifest =
                    scrapper_core::media::HISTORICAL_MODEL_MANIFEST.into();
                Ok(())
            })
            .unwrap();
        let campaign = journal.state().unwrap().campaign.unwrap();
        let job = campaign.job.unwrap();
        let policy = scrapper_core::media::AnalysisPolicy::create_person_only(
            scrapper_core::media::PersonFilter::default(),
        )
        .unwrap();
        let expected = ProcessingUpgradeExpectation {
            job_id: job.job_id,
            request: ProcessingUpgradeRequest {
                campaign_id: identity.campaign_id,
                previous_run_id: job.run_id,
                previous_model_manifest_sha256: campaign.processing_model_manifest,
                model_manifest_sha256: policy.model_manifest_sha256.clone(),
                capabilities: json!({"client_processing_contracts":[1],"analysis_policy_contracts":[2],
                "content_hashes":["sha256","sha512","blake3"],"model_manifests":[policy.model_manifest_sha256],
                "analysis_providers":["onnx_cpu"]}),
            },
        };
        let response = json!({"campaign_id":identity.campaign_id,"job_id":job.job_id,"previous_run_id":job.run_id,
            "previous_configuration_sha256":"a".repeat(64),"configuration_sha256":"b".repeat(64),
            "previous_policy_sha256":"c".repeat(64),"policy":policy,
            "previous_model_manifest_sha256":expected.request.previous_model_manifest_sha256,
            "model_manifest_sha256":expected.request.model_manifest_sha256,"configuration_revision_id":2,"upgraded_job_count":1});
        (root, journal, expected, response)
    }
    #[test]
    fn processing_upgrade_ack_atomically_preserves_campaign_job_and_replays_after_restart() {
        let (_root, journal, expected, response) = processing_upgrade_checkpoint();
        let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
        let receipt = expected.receipt().unwrap();
        let key = journal
            .bound_key(
                expected.request.previous_run_id,
                "job.processing_upgrade",
                &receipt,
                Some(&binding),
            )
            .unwrap();
        let reopened = Journal::open(journal.path.clone()).unwrap();
        assert_eq!(
            reopened
                .bound_key(
                    expected.request.previous_run_id,
                    "job.processing_upgrade",
                    &receipt,
                    Some(&binding)
                )
                .unwrap(),
            key
        );
        assert_eq!(
            reopened
                .state()
                .unwrap()
                .campaign
                .unwrap()
                .processing_model_manifest,
            expected.request.previous_model_manifest_sha256
        );
        reopened
            .commit_processing_upgrade(&expected, response.clone())
            .unwrap();
        let after = Journal::existing(&journal.path).unwrap();
        let campaign = after.campaign.unwrap();
        assert_eq!(campaign.campaign_id, expected.request.campaign_id);
        assert_eq!(campaign.job.as_ref().unwrap().job_id, expected.job_id);
        assert_eq!(
            campaign.job.as_ref().unwrap().run_id,
            expected.request.previous_run_id
        );
        assert_eq!(
            campaign.processing_model_manifest,
            expected.request.model_manifest_sha256
        );
        assert_eq!(
            serde_json::to_value(campaign.processing_upgrade.unwrap()).unwrap(),
            response
        );
        assert!(after.records.is_empty());
        reopened
            .commit_processing_upgrade(&expected, response)
            .unwrap();
        assert!(reopened.state().unwrap().records.is_empty());
    }
    #[test]
    fn processing_upgrade_refuses_unbound_or_foreign_ack_without_changing_recovery() {
        let (_root, journal, expected, response) = processing_upgrade_checkpoint();
        assert!(
            journal
                .commit_processing_upgrade(&expected, response.clone())
                .is_err()
        );
        let binding = ReceiptBinding::ProcessingUpgrade(expected.clone());
        journal
            .bound_key(
                expected.request.previous_run_id,
                "job.processing_upgrade",
                &expected.receipt().unwrap(),
                Some(&binding),
            )
            .unwrap();
        let before = fs::read(&journal.path).unwrap();
        for field in ["campaign_id", "job_id", "previous_run_id"] {
            let mut foreign = response.clone();
            foreign[field] = json!(Uuid::new_v4());
            assert!(
                journal
                    .commit_processing_upgrade(&expected, foreign)
                    .is_err()
            );
            assert_eq!(fs::read(&journal.path).unwrap(), before);
        }
        let mut wrong_policy = response;
        wrong_policy["policy"]["person_filter"]["confidence_threshold"] = json!(0.9);
        assert!(
            journal
                .commit_processing_upgrade(&expected, wrong_policy)
                .is_err()
        );
        assert_eq!(fs::read(&journal.path).unwrap(), before);
        let mut changed = expected.body().unwrap();
        changed["capabilities"]["analysis_providers"] = json!(["onnx_cuda"]);
        assert!(
            binding
                .validate_dispatch(
                    &format!("/api/v1/jobs/{}/processing-upgrade", expected.job_id),
                    &changed,
                    &expected.receipt().unwrap()
                )
                .is_err()
        );
    }
    #[test]
    fn retry_archives_exact_old_bytes_then_publishes_resumable_new_target() {
        let (root, journal, expected) = failed_checkpoint();
        let original = fs::read(&journal.path).unwrap();
        let next = journal.prepare_retry(expected, &"b".repeat(64)).unwrap();
        assert_ne!(next, expected.campaign_id);
        let state = journal.state().unwrap();
        let campaign = state.campaign.unwrap();
        assert_eq!(campaign.campaign_id, next);
        assert_eq!(
            campaign.profile_username.as_deref(),
            Some("fixture_profile")
        );
        assert_eq!(campaign.processing_model_manifest, "b".repeat(64));
        assert!(campaign.job.is_none() && !campaign.exhausted && state.records.is_empty());
        let archives = fs::read_dir(root.path().join("retry-recovery"))
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(
            bootstrap::read_regular(&archives[0].path(), 1_048_576, true).unwrap(),
            original
        );
        assert_eq!(archives[0].metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(archives[0].metadata().unwrap().nlink(), 1);
        let reopened = Journal::open(journal.path.clone()).unwrap();
        assert_eq!(
            reopened.state().unwrap().campaign.unwrap().campaign_id,
            next
        );
        assert!(reopened.prepare_retry(expected, &"b".repeat(64)).is_err());
    }
    #[test]
    fn stale_confirmation_receipts_and_parking_intent_never_reset_recovery() {
        let (root, journal, expected) = failed_checkpoint();
        let original = fs::read(&journal.path).unwrap();
        assert!(
            journal
                .prepare_retry(
                    RetryIdentity {
                        job_id: Uuid::new_v4(),
                        ..expected
                    },
                    &"a".repeat(64)
                )
                .is_err()
        );
        assert_eq!(fs::read(&journal.path).unwrap(), original);
        assert!(!root.path().join("retry-recovery").exists());
        let run = journal
            .state()
            .unwrap()
            .campaign
            .unwrap()
            .job
            .unwrap()
            .run_id;
        let receipt = journal
            .key(run, "post.resume", &json!({"fixture":true}))
            .unwrap();
        let pending = fs::read(&journal.path).unwrap();
        assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
        assert_eq!(fs::read(&journal.path).unwrap(), pending);
        journal.complete(receipt).unwrap();
        journal
            .transaction(true, |state| {
                state
                    .campaign
                    .as_mut()
                    .unwrap()
                    .job
                    .as_mut()
                    .unwrap()
                    .resolution_intent = Some("park_profile".into());
                Ok(())
            })
            .unwrap();
        let parked = fs::read(&journal.path).unwrap();
        assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
        assert_eq!(fs::read(&journal.path).unwrap(), parked);
    }
    #[test]
    fn completed_archive_before_crash_can_be_retried_without_overwrite() {
        let (root, journal, expected) = failed_checkpoint();
        let original = fs::read(&journal.path).unwrap();
        let archive_root = root.path().join("retry-recovery");
        let identity = Uuid::new_v4();
        let first = publish_archive(&archive_root, &original, identity).unwrap();
        assert!(publish_archive(&archive_root, b"must never overwrite", identity).is_err());
        assert_eq!(fs::read(&first).unwrap(), original);
        assert_eq!(fs::read(&journal.path).unwrap(), original);
        drop(journal);
        let resumed = Journal::open(root.path().join("journal.json")).unwrap();
        resumed.prepare_retry(expected, &"a".repeat(64)).unwrap();
        assert_eq!(fs::read(&first).unwrap(), original);
        assert_eq!(fs::read_dir(&archive_root).unwrap().count(), 2);
    }
    #[test]
    fn partial_archive_is_preserved_and_a_fresh_exclusive_archive_is_used() {
        use std::os::unix::fs::PermissionsExt;
        let (root, journal, expected) = failed_checkpoint();
        let archive_root = root.path().join("retry-recovery");
        fs::create_dir(&archive_root).unwrap();
        fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o700)).unwrap();
        let partial = archive_root.join(format!("failed-{}.json", Uuid::new_v4()));
        fs::write(&partial, b"interrupted private archive").unwrap();
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o600)).unwrap();
        let original = fs::read(&journal.path).unwrap();
        journal.prepare_retry(expected, &"a".repeat(64)).unwrap();
        assert_eq!(fs::read(&partial).unwrap(), b"interrupted private archive");
        let complete = fs::read_dir(archive_root)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .find(|entry| entry.path() != partial)
            .unwrap();
        assert_eq!(fs::read(complete.path()).unwrap(), original);
    }
    #[test]
    fn unsafe_or_unwritable_archive_root_preserves_the_active_checkpoint() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (root, journal, expected) = failed_checkpoint();
        let original = fs::read(&journal.path).unwrap();
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o700)).unwrap();
        let archive_root = root.path().join("retry-recovery");
        symlink(&outside, &archive_root).unwrap();
        assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
        assert_eq!(fs::read(&journal.path).unwrap(), original);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_file(&archive_root).unwrap();
        fs::create_dir(&archive_root).unwrap();
        fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o500)).unwrap();
        assert!(journal.prepare_retry(expected, &"a".repeat(64)).is_err());
        assert_eq!(fs::read(&journal.path).unwrap(), original);
        fs::set_permissions(&archive_root, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
