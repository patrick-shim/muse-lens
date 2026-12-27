//! Verified TLS acquisition and client report orchestration over private originals.
use crate::{
    api::ApiClient,
    bootstrap,
    browser::{discovery::mutation, settings::Settings},
    error::{ApiStage, Error, Kind, LocalOperation, RateLimitSource, Result},
    journal::{Journal, envelope},
    lease::{Lease, lease_body},
    person::PersonCheck,
    pipe::NativePipe,
    platform::{self, Directory, FileStamp, PrivateDirectory, Stamp},
    shown::{Photo, Step},
    strict_json,
    wake::{self, Instant, timeout_at},
};
use chrono::{DateTime, NaiveDateTime, Utc};
use futures_util::StreamExt;
use muselens_core::situations::News;
use muselens_core::{
    contracts::jobs::ClaimResponse,
    media::{
        AnalysisPolicy, AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, ProcessingReport,
        ReceiptAction, ReceiptState,
    },
};
use reqwest::{Client, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;
/// Bytes in a private file for the detector. The file and its directory go away with it.
pub(crate) struct PrivateOriginal {
    pub path: PathBuf,
    root: Directory,
    directory: Directory,
    directory_name: OsString,
    file: File,
    stamp: FileStamp,
}
pub struct Fetched {
    original: PrivateOriginal,
    pub bytes: Arc<Vec<u8>>,
    pub identity: ByteIdentity,
    pub mime: String,
    pub suffix: String,
    pub source_hash: String,
    pub host: String,
    pub source_path: String,
}
#[derive(serde::Serialize)]
struct NativeAnalysisRequest<'a> {
    path: &'a Path,
    declared_mime: &'a str,
    expected_sha256: &'a str,
    expected_byte_size: u64,
    policy: &'a AnalysisPolicy,
}
pub fn analysis_request(
    path: &Path,
    mime: &str,
    identity: &ByteIdentity,
    policy: &AnalysisPolicy,
) -> Result<Value> {
    platform::absolute(path)
        .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
    identity.validate().map_err(|error| {
        Error::from(error).at_local_operation(LocalOperation::OriginalValidation)
    })?;
    policy
        .validate_supported()
        .map_err(|error| Error::from(error).at_local_operation(LocalOperation::ImageAnalysis))?;
    if path.as_os_str().len() > 4096
        || !matches!(
            mime,
            "image/jpeg" | "image/png" | "image/webp" | "image/avif" | "image/heic" | "image/heif"
        )
    {
        return Err(
            Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation)
        );
    }
    serde_json::to_value(NativeAnalysisRequest {
        path,
        declared_mime: mime,
        expected_sha256: &identity.sha256,
        expected_byte_size: identity.byte_size,
        policy,
    })
    .map_err(|error| {
        crate::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis)
    })
}
pub(crate) async fn analyze_original(
    pipe: &NativePipe,
    path: &Path,
    mime: &str,
    identity: &ByteIdentity,
    policy: &AnalysisPolicy,
) -> Result<Value> {
    let request = analysis_request(path, mime, identity, policy)?;
    let value = loop {
        let asked = wake::mark();
        let value = pipe
            .request(0, "analyze_image", request.clone(), 600.0)
            .await
            .and_then(|native| strict_json::parse(native.as_bytes(), 1_048_576));
        // A check that the computer slept through says nothing. The next one starts anew.
        let failed = match &value {
            Ok(value) => value["analysis"]["had_error"] != false,
            Err(error) => error.kind == Kind::Analysis,
        };
        if !(failed && wake::since(asked)) {
            break value
                .map_err(|error| error.at_local_operation(LocalOperation::ImageAnalysis))?;
        }
    };
    if value.as_object().is_none_or(|fields| {
        fields.len() != 2 || !fields.contains_key("metadata") || !fields.contains_key("analysis")
    }) {
        return Err(Error::new(Kind::Protocol).at_local_operation(LocalOperation::ImageAnalysis));
    }
    if value["analysis"]["evidence"]["original_sha256"].as_str() != Some(identity.sha256.as_str())
        || value["analysis"]["evidence"]["original_byte_size"].as_u64() != Some(identity.byte_size)
    {
        return Err(
            Error::new(Kind::Protocol).at_local_operation(LocalOperation::OriginalValidation)
        );
    }
    Ok(value)
}
impl PrivateOriginal {
    pub fn create(root_path: &Path, bytes: &[u8]) -> Result<Self> {
        let refused =
            || Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation);
        let root = Directory::open(root_path, false)
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        root.private()
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        let directory_name = OsString::from(format!("instagram-agent-{}", Uuid::new_v4().simple()));
        let directory = root
            .child(&directory_name, true)
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        let path = root_path.join(&directory_name).join("media.part");
        let mut file = directory
            .create_file(OsStr::new("media.part"))
            .map_err(|_| refused())?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| refused())?;
        let stamp = FileStamp::of(&file).map_err(|_| refused())?;
        Ok(Self {
            path,
            root,
            directory,
            directory_name,
            file,
            stamp,
        })
    }
    /// Another private file beside this one.
    pub fn beside(&self, bytes: &[u8]) -> Result<Self> {
        let root = self.path.ancestors().nth(2).ok_or_else(|| {
            Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation)
        })?;
        Self::create(root, bytes)
    }
    pub fn verify(&self) -> Result<()> {
        (|| {
            self.root.private()?;
            self.directory.private()?;
            let visible = self
                .directory
                .open_file(OsStr::new("media.part"), false, true)?;
            if FileStamp::of(&self.file)? != self.stamp || FileStamp::of(&visible)? != self.stamp {
                return Err(Error::new(Kind::Validation));
            }
            Ok(())
        })()
        .map_err(|error: Error| error.at_local_operation(LocalOperation::OriginalValidation))
    }
}
impl Fetched {
    pub(crate) fn original(&self) -> &PrivateOriginal {
        &self.original
    }
    pub fn verify(&self) -> Result<()> {
        self.original.verify()
    }
    #[cfg(all(test, unix))]
    pub(crate) fn invented(root: &Path, bytes: &[u8]) -> Result<Self> {
        let (mime, suffix) = sniff(bytes).unwrap();
        Ok(Self {
            original: PrivateOriginal::create(root, bytes)?,
            bytes: Arc::new(bytes.to_vec()),
            identity: hash_bytes(bytes)?,
            mime: mime.to_owned(),
            suffix: suffix.to_owned(),
            source_hash: hex::encode(Sha256::digest(bytes)),
            host: "fixture.cdninstagram.com".to_owned(),
            source_path: "/invented".to_owned(),
        })
    }
}
impl Drop for PrivateOriginal {
    fn drop(&mut self) {
        if self.verify().is_ok() {
            let _ = self
                .directory
                .remove_file(OsStr::new("media.part"), &self.file);
            if self.directory.verify().is_ok() {
                let _ = self
                    .root
                    .remove_directory(&self.directory_name, &self.directory);
            }
        }
    }
}
pub fn hash_bytes(bytes: &[u8]) -> Result<ByteIdentity> {
    let identity = ByteIdentity {
        byte_size: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(bytes)),
        sha512: hex::encode(Sha512::digest(bytes)),
        blake3: blake3::hash(bytes).to_hex().to_string(),
    };
    identity.validate()?;
    Ok(identity)
}
fn cdn(raw: &str) -> Result<url::Url> {
    let url = url::Url::parse(raw).map_err(|_| {
        Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
    })?;
    let host = url.host_str().unwrap_or("");
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || !["cdninstagram.com", "fbcdn.net"]
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
    {
        return Err(Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload));
    }
    Ok(url)
}
fn sniff(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("image/jpeg", ".jpg"));
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("image/png", ".png"));
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", ".webp"));
    }
    if bytes.len() >= 16 && &bytes[4..8] == b"ftyp" {
        let length = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
        if length < 16 || length > bytes.len() {
            return None;
        }
        let mut brands = vec![&bytes[8..12]];
        brands.extend(bytes[16..length].chunks_exact(4));
        if brands.iter().any(|b| matches!(*b, b"avif" | b"avis")) {
            return Some(("image/avif", ".avif"));
        }
        if brands
            .iter()
            .any(|b| matches!(*b, b"heic" | b"heix" | b"hevc" | b"hevx"))
        {
            return Some(("image/heic", ".heic"));
        }
        if brands
            .iter()
            .any(|b| matches!(*b, b"mif1" | b"msf1" | b"heif"))
        {
            return Some(("image/heif", ".heif"));
        }
    }
    None
}
#[cfg(test)]
thread_local!(static TEST_ENDPOINT: std::cell::RefCell<Option<url::Url>> = const { std::cell::RefCell::new(None) });
/// Campaign-owned CDN transport; it never shares API credentials or browser state.
#[cfg(all(feature = "soak", not(debug_assertions)))]
compile_error!("an engine for tests/soak is never released");

pub struct Downloader {
    client: Client,
    trace: Option<Arc<NativePipe>>,
    #[cfg(test)]
    test_endpoint: Option<url::Url>,
}
impl Downloader {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none());
        #[cfg(feature = "soak")]
        let client = client
            .resolve(
                "scontent.cdninstagram.com",
                std::net::SocketAddr::from(([127, 0, 0, 1], 18443)),
            )
            // It is always the one of the test on this computer, with a key of its own.
            .danger_accept_invalid_certs(true);
        let client = client.build().map_err(|_| {
            Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload)
        })?;
        Ok(Self {
            client,
            trace: None,
            #[cfg(test)]
            test_endpoint: TEST_ENDPOINT.with_borrow(Clone::clone),
        })
    }
    pub fn with_trace(mut self, pipe: Arc<NativePipe>) -> Self {
        self.trace = Some(pipe);
        self
    }

    fn request(&self, destination: &url::Url) -> reqwest::RequestBuilder {
        #[cfg(test)]
        if let Some(endpoint) = &self.test_endpoint {
            let mut endpoint = endpoint.clone();
            endpoint.set_path(destination.path());
            endpoint.set_query(destination.query());
            return self.client.get(endpoint);
        }
        self.client.get(destination.clone())
    }

    #[cfg(all(test, unix))]
    fn loopback(address: std::net::SocketAddr) -> Self {
        Self::answered_by(address);
        let downloader = Self::new().unwrap();
        TEST_ENDPOINT.set(None);
        downloader
    }
    /// Every later downloader of this test asks a server on this computer.
    #[cfg(all(test, unix))]
    pub(crate) fn answered_by(address: std::net::SocketAddr) {
        assert!(address.ip().is_loopback());
        TEST_ENDPOINT.set(Some(url::Url::parse(&format!("http://{address}")).unwrap()));
    }

    pub async fn fetch(
        &self,
        url: &str,
        user_agent: &str,
        root: &Path,
        s: &Settings,
        lease: &Lease,
    ) -> Result<Fetched> {
        let started = Instant::now();
        if let Some(pipe) = &self.trace {
            pipe.trace(
                "download",
                "begin",
                "info",
                json!({}),
                json!({"operation":"download"}),
                None,
            );
        }
        let result = self.fetch_inner(url, user_agent, root, s, lease).await;
        if let Some(pipe) = &self.trace {
            let facts = match &result {
                Ok(value) => {
                    json!({"operation":"download","byte_size":value.identity.byte_size,"outcome":"ok"})
                }
                Err(error) => {
                    json!({"operation":"download","kind":crate::trace::kind(error.kind),"outcome":"failed"})
                }
            };
            pipe.trace(
                "download",
                if result.is_ok() { "end" } else { "fail" },
                if result.is_ok() { "info" } else { "warning" },
                json!({}),
                facts,
                Some(started.elapsed()),
            );
        }
        result
    }
    async fn fetch_inner(
        &self,
        url: &str,
        user_agent: &str,
        root: &Path,
        s: &Settings,
        lease: &Lease,
    ) -> Result<Fetched> {
        cdn(url)?;
        if user_agent.is_empty()
            || user_agent.len() > 4096
            || user_agent.chars().any(char::is_control)
            || s.max_bytes == 0
            || s.max_bytes > 50 * 1024 * 1024
        {
            return Err(
                Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
            );
        }
        bootstrap::private_directory(root, true)
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        let mut attempt = 0;
        let mut pauses = wake::Pauses::new();
        loop {
            lease.check().await?;
            let pause = s
                .action_pacing
                .announce(self.trace.as_deref(), crate::pacing::Action::Photo)
                .await?;
            lease.wait(pause.as_secs_f64()).await?;
            photo_allowed(s, lease).await?;
            let asked = wake::mark();
            match fetch_once(self, url, user_agent, root, s, lease).await {
                Ok(value) => return Ok(value),
                Err(error)
                    if !matches!(error.kind, Kind::Download | Kind::Transport | Kind::Service) =>
                {
                    return Err(error);
                }
                // An attempt that the computer slept through does not count.
                Err(error) if wake::explains(asked, &error) => lease.wait(pauses.next()).await?,
                Err(_) if attempt < s.download_retries => {
                    attempt += 1;
                    lease
                        .wait(s.backoff * f64::from(attempt) * s.action_pacing.factor())
                        .await?;
                }
                Err(error) => return Err(error),
            }
        }
    }
}
/// No photo is requested during a rest or another wait of the shared pace.
async fn photo_allowed(s: &Settings, lease: &Lease) -> Result<()> {
    let result = s
        .action_pacing
        .permit(crate::pacing::Action::Photo, &lease.browser_cancellation())
        .await;
    if result.is_err() {
        // The lease knows best why it ended.
        lease.check().await?;
    }
    result.map(|_| ())
}
// Keep only a UTC deadline that the desktop can represent, never the header text.
fn photo_retry_after(headers: &header::HeaderMap, received: DateTime<Utc>) -> Option<u64> {
    const MAX_DESKTOP_DATE_MS: u64 = 8_640_000_000_000_000;
    let mut values = headers.get_all(header::RETRY_AFTER).iter();
    let value = values.next()?.to_str().ok()?.trim();
    if values.next().is_some() || value.is_empty() || value.len() > 64 {
        return None;
    }
    let at = if value.bytes().all(|byte| byte.is_ascii_digit()) {
        let milliseconds = value.parse::<i64>().ok()?.checked_mul(1_000)?;
        received.timestamp_millis().checked_add(milliseconds)?
    } else {
        NaiveDateTime::parse_from_str(value, "%a, %d %b %Y %H:%M:%S GMT")
            .ok()?
            .and_utc()
            .timestamp_millis()
    };
    let at = u64::try_from(at).ok()?;
    (1..=MAX_DESKTOP_DATE_MS).contains(&at).then_some(at)
}

async fn fetch_once(
    downloader: &Downloader,
    url: &str,
    user_agent: &str,
    root: &Path,
    s: &Settings,
    lease: &Lease,
) -> Result<Fetched> {
    let mut destination = cdn(url)?;
    let mut end = Instant::now() + Duration::from_secs_f64(s.download);
    let mut redirects = 0u8;
    let response = loop {
        lease.check().await?;
        let response = timeout_at(
            end,
            downloader
                .request(&destination)
                .timeout(Duration::from_secs_f64(s.download))
                .header(header::USER_AGENT, user_agent)
                .header(header::REFERER, "https://www.instagram.com/")
                .header(header::ACCEPT_ENCODING, "identity")
                .send(),
        )
        .await
        .map_err(|_| Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload))?
        .map_err(|_| {
            Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload)
        })?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
                })?;
            let next = destination.join(location).map_err(|_| {
                Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
            })?;
            cdn(next.as_str())?;
            destination = next;
            redirects += 1;
            if redirects > 5 {
                return Err(
                    Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
                );
            }
            if Instant::now() >= end {
                return Err(
                    Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload)
                );
            }
            let asked = Instant::now();
            photo_allowed(s, lease).await?;
            end += asked.elapsed();
            continue;
        }
        break response;
    };
    let status = response.status().as_u16();
    if let Some(pipe) = &downloader.trace {
        pipe.trace(
            "download",
            "observe",
            "info",
            json!({}),
            json!({"http_status":status}),
            None,
        );
    }
    if status == 429 {
        let retry_after_at_ms = photo_retry_after(response.headers(), Utc::now());
        return Err(Error::new(Kind::RateLimited)
            .with_rate_limit_source(RateLimitSource::Photo { retry_after_at_ms })
            .at_local_operation(LocalOperation::PhotoDownload));
    }
    if matches!(status, 401 | 403) {
        return Err(Error::new(Kind::Restriction).at_local_operation(LocalOperation::PhotoDownload));
    }
    if !(200..300).contains(&status) {
        let kind = if matches!(status, 404 | 410) {
            Kind::Download
        } else {
            Kind::Service
        };
        return Err(Error::new(kind).at_local_operation(LocalOperation::PhotoDownload));
    }
    let declared = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !s.content_types.contains(&declared) {
        return Err(Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload));
    }
    let expected = response.content_length();
    if expected.is_some_and(|size| size == 0 || size > s.max_bytes as u64) {
        return Err(Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload));
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    loop {
        lease.check().await?;
        let chunk = timeout_at(end, stream.next()).await.map_err(|_| {
            Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload)
        })?;
        let Some(chunk) = chunk else { break };
        let chunk = chunk.map_err(|_| {
            Error::new(Kind::Transport).at_local_operation(LocalOperation::PhotoDownload)
        })?;
        if bytes.len() + chunk.len() > s.max_bytes {
            return Err(
                Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload)
            );
        }
        bytes.extend_from_slice(&chunk);
    }
    if expected.is_some_and(|size| size != bytes.len() as u64) {
        return Err(Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload));
    }
    let (mime, suffix) = sniff(&bytes).ok_or_else(|| {
        Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload)
    })?;
    if mime != declared
        && !([mime, declared.as_str()]
            .iter()
            .all(|m| matches!(*m, "image/heic" | "image/heif")))
    {
        return Err(Error::new(Kind::Download).at_local_operation(LocalOperation::PhotoDownload));
    }
    let hash_started = Instant::now();
    let identity = hash_bytes(&bytes)
        .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
    if let Some(pipe) = &downloader.trace {
        pipe.trace("hash","end","info",json!({}),json!({"operation":"calculate_hashes","hash_count":3,"hash_algorithms":"sha256_sha512_blake3","byte_size":bytes.len(),"outcome":"ok"}),Some(hash_started.elapsed()));
    }
    let original = PrivateOriginal::create(root, &bytes)?;
    Ok(Fetched {
        original,
        bytes: Arc::new(bytes),
        identity,
        mime: mime.to_owned(),
        suffix: suffix.to_owned(),
        source_hash: hex::encode(Sha256::digest(destination.as_str().as_bytes())),
        host: destination.host_str().unwrap_or("").to_owned(),
        source_path: destination.path().to_owned(),
    })
}
pub fn reclaim(root: &Path) -> Result<()> {
    let result = (|| {
        let root = Directory::open(root, true)?;
        root.private()?;
        let pattern =
            regex::Regex::new(r"^instagram-agent-[0-9a-f]{32}$").map_err(crate::error::protocol)?;
        for name in root.entries(10000)? {
            if !name.to_str().is_some_and(|s| pattern.is_match(s)) {
                continue;
            }
            let Ok(directory) = root.child(&name, false) else {
                continue;
            };
            if !directory.exact_private_directory()? {
                continue;
            }
            let Ok(entries) = directory.entries(1) else {
                continue;
            };
            if entries.first().is_some_and(|n| n != "media.part") {
                continue;
            }
            if let Some(file_name) = entries.first() {
                let Ok(file) = directory.open_file(file_name, false, true) else {
                    continue;
                };
                if !directory.binds(file_name, &file, true)? {
                    continue;
                }
                directory.remove_file(file_name, &file)?;
            }
            root.remove_directory(&name, &directory)?;
            root.verify()?;
        }
        Ok(())
    })();
    result.map_err(|error: Error| error.at_local_operation(LocalOperation::RecoveryScan))
}
fn receipt(
    value: Option<Value>,
    job: &ClaimResponse,
    identity: &ByteIdentity,
    prior: Option<&AssetReceiptSnapshot>,
) -> Result<AssetReceiptSnapshot> {
    let receipt: AssetReceiptSnapshot = serde_json::from_value(crate::api::required(value)?)
        .map_err(|_| Error::new(Kind::Protocol))?;
    receipt.validate()?;
    if receipt.job_id != job.job_id.to_string()
        || &receipt.byte_identity != identity
        || matches!(
            receipt.state,
            ReceiptState::DeferredError | ReceiptState::Quarantined
        )
        || prior
            .is_some_and(|p| p.asset_id != receipt.asset_id || p.receipt_id != receipt.receipt_id)
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(receipt)
}
pub struct PhotoProcessing<'a> {
    pub api: &'a ApiClient,
    pub job: &'a ClaimResponse,
    pub journal: &'a Journal,
    pub lease: &'a Lease,
    pub pipe: &'a NativePipe,
    pub settings: &'a Settings,
}
/// How long the steps of one photo took, for the logs. A step that was not needed has no time.
#[derive(Default)]
struct Took {
    registration: Duration,
    person: Option<Duration>,
    archive: Option<Duration>,
}
impl Took {
    /// The archive is looked at only after the person check, and only for a photo that is kept.
    fn line(&self, slide: u32) -> String {
        let mut line = format!(
            "Slide {slide}: time registration_ms={}",
            self.registration.as_millis()
        );
        for (name, step) in [("person_ms", self.person), ("archive_ms", self.archive)] {
            if let Some(step) = step {
                line.push_str(&format!(" {name}={}", step.as_millis()));
            }
        }
        line.push('.');
        line
    }
}
/// The look into the archive is mostly done soon, so the server is asked early at first.
fn asks_again_in(asked: u32, poll: f64) -> f64 {
    (0.125 * f64::from(1u32 << asked.min(3))).min(poll)
}
fn check_receipt_wait_deadline(now: Instant, deadline: Instant) -> Result<()> {
    if now >= deadline {
        return Err(
            Error::new(Kind::Protocol).at_local_operation(LocalOperation::ReceiptVerification)
        );
    }
    Ok(())
}
pub async fn process(
    context: PhotoProcessing<'_>,
    descriptor: &AssetDescriptor,
    fetched: &Fetched,
) -> Result<AssetReceiptSnapshot> {
    use crate::progress::{Phase, Update};
    let PhotoProcessing {
        api,
        job,
        journal,
        lease,
        pipe,
        settings: s,
    } = context;
    lease.check().await?;
    fetched.verify()?;
    pipe.event(
        &format!(
            "Slide {}: SHA-256, SHA-512 and BLAKE3 calculated for {} bytes.",
            descriptor.slide_index, fetched.identity.byte_size
        ),
        false,
    )
    .await?;
    let mut body = lease_body(job);
    body["contract_version"] = json!(1);
    body["descriptor"] = serde_json::to_value(descriptor).map_err(crate::error::protocol)?;
    body["byte_identity"] =
        serde_json::to_value(&fetched.identity).map_err(crate::error::protocol)?;
    let request = envelope(job.job_id, None, None, &body)?;
    pipe.event("Sending content preflight to the server.", false)
        .await?;
    let mut took = Took::default();
    let registering = Instant::now();
    let mut current = api
        .mutation(
            &mutation(journal, job, s, "asset.preflight", &request).guarded(lease),
            &format!("/api/v1/jobs/{}/assets/preflight", job.job_id),
            &body,
            false,
            |v| receipt(v, job, &fetched.identity, None),
        )
        .await?;
    took.registration = registering.elapsed();
    let mut verifying = Instant::now();
    let policy: AnalysisPolicy =
        serde_json::from_value(job.configuration.document["processing"].clone()).map_err(
            |error| crate::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis),
        )?;
    policy
        .validate_supported()
        .map_err(|error| Error::from(error).at_local_operation(LocalOperation::ImageAnalysis))?;
    let receipt_wait = Duration::from_secs_f64((s.download * 2.0).clamp(60.0, 600.0));
    let mut deadline = Instant::now() + receipt_wait;
    let mut asked = 0;
    loop {
        lease.check().await?;
        if matches!(
            current.action,
            ReceiptAction::Upload | ReceiptAction::Complete
        ) {
            if current.state != ReceiptState::Filtered {
                took.archive = Some(verifying.elapsed());
            }
            pipe.event(&took.line(descriptor.slide_index), false)
                .await?;
        }
        match current.action {
            ReceiptAction::Upload => return Ok(current),
            ReceiptAction::Complete => {
                pipe.trace("verification","end","info",json!({}),json!({"outcome":if current.state==ReceiptState::Filtered{"filtered"}else if current.state==ReceiptState::Retained && current.verified_file_version_id.is_some() && current.verification_origin.as_deref()==Some("archive_file"){"saved"}else{"unknown"}}),None);
                if current.state == ReceiptState::Retained
                    && current.verified_file_version_id.is_some()
                    && current.verification_origin.as_deref() == Some("archive_file")
                {
                    pipe.news(
                        News::PhotoKept,
                        Some(descriptor.slide_index as u64),
                        &format!(
                            "Slide {}: Saved. Server verified the retained archive file.",
                            descriptor.slide_index
                        ),
                        false,
                    )
                    .await?;
                } else if current.state == ReceiptState::Filtered {
                    pipe.news(
                        News::PhotoNoPerson,
                        Some(descriptor.slide_index as u64),
                        &format!(
                            "Slide {}: server confirmed filtering by the pinned policy.",
                            descriptor.slide_index
                        ),
                        false,
                    )
                    .await?;
                }
                let step = if current.state == ReceiptState::Filtered {
                    Step::NoPerson
                } else {
                    Step::Kept
                };
                pipe.show_photo(&Photo::of(descriptor, step)).await;
                return Ok(current);
            }
            ReceiptAction::Analyze => {
                let analysis_started = Instant::now();
                pipe.trace("analysis","begin","info",json!({}),json!({"operation":"analyze","disabled":false,"byte_size":fetched.identity.byte_size}),None);
                pipe.progress(Update::Phase(Phase::Analysis)).await?;
                pipe.event(
                    &format!(
                        "Slide {}: analyzing person presence locally with YOLO11n.",
                        descriptor.slide_index,
                    ),
                    false,
                )
                .await?;
                pipe.show_photo(&Photo::of(descriptor, Step::Person)).await;
                let value = PersonCheck {
                    pipe,
                    lease,
                    fetched,
                    policy: &policy,
                    backoff: s.backoff,
                    max_backoff: s.max_backoff,
                }
                .run()
                .await?;
                took.person = Some(analysis_started.elapsed());
                let report_id = Uuid::new_v5(
                    &Uuid::NAMESPACE_URL,
                    format!(
                        "instagram-report:{}:{}:{}",
                        current.receipt_id, fetched.identity.sha256, policy.policy_sha256
                    )
                    .as_bytes(),
                );
                let report:ProcessingReport=serde_json::from_value(json!({"report_id":report_id,"byte_identity":fetched.identity,"metadata":value["metadata"],"analysis":value["analysis"]})).map_err(|error| crate::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis))?;
                muselens_core::media::verify_report(&report, &policy, &fetched.identity).map_err(
                    |error| Error::from(error).at_local_operation(LocalOperation::ImageAnalysis),
                )?;
                if !compatible_mime(&report.metadata.mime_type, &fetched.mime) {
                    return Err(Error::new(Kind::Validation)
                        .at_local_operation(LocalOperation::ImageAnalysis));
                }
                let components = report.analysis.evidence["components"].as_array();
                let sure = components
                    .and_then(|components| components.first())
                    .and_then(|component| component["score"].as_f64());
                let seen = components
                    .and_then(|components| components.first())
                    .map_or(&serde_json::Value::Null, |component| {
                        &component["detections"][0]["bbox_xywh"]
                    });
                pipe.show_photo(
                    &Photo::of(descriptor, Step::Person)
                        .with_person(sure)
                        .with_outline(
                            seen,
                            report.metadata.width.into(),
                            report.metadata.height.into(),
                        ),
                )
                .await;
                let weak = components.map_or(0, |components| {
                    components
                        .iter()
                        .filter(|component| {
                            component["decision"] == "uncertain" && component["state"] == "ok"
                        })
                        .count()
                });
                let errors = components.map_or(0, |components| {
                    components
                        .iter()
                        .filter(|component| component["state"] == "error")
                        .count()
                });
                pipe.trace("analysis","end",if report.analysis.had_error{"warning"}else{"info"},json!({}),json!({"operation":"analyze","decision":match report.analysis.decision {muselens_core::media::AnalysisDecision::Human=>"human",muselens_core::media::AnalysisDecision::Uncertain=>"uncertain",muselens_core::media::AnalysisDecision::NoHuman=>"non_human"},"disabled":false,"had_error":report.analysis.had_error,"weak_count":weak,"error_count":errors,"integrity_verified":true}),Some(analysis_started.elapsed()));
                pipe.progress(Update::Analysis {
                    asset_id: current.asset_id,
                    decision: report.analysis.decision,
                    disabled: false,
                    had_error: report.analysis.had_error,
                })
                .await?;
                pipe.event(
                    &format!(
                        "Slide {}: analysis result={}{}.",
                        descriptor.slide_index,
                        report.analysis.decision.as_str(),
                        if report.analysis.had_error {
                            "; inference reported an error"
                        } else {
                            ""
                        }
                    ),
                    report.analysis.had_error,
                )
                .await?;
                pipe.processing(
                    &report.analysis.runtime_provider,
                    Some(policy.person_settings()?),
                )
                .await?;
                // The same rule as on the server. Policy 2 refuses uncertain photos.
                let Ok((retained, _)) =
                    muselens_core::media::retention_decision(&report.analysis, &policy)
                else {
                    return Err(Error::new(Kind::Analysis)
                        .with_analysis_input_failure()
                        .at_local_operation(LocalOperation::ImageAnalysis));
                };
                if retained {
                    // With the report the server looks for the same photo on the NAS. For one
                    // that is not saved it does not look.
                    pipe.show_photo(&Photo::of(descriptor, Step::Comparing))
                        .await;
                }
                let mut body = lease_body(job);
                body["contract_version"] = json!(1);
                body["receipt_id"] = json!(current.receipt_id);
                body["report"] = serde_json::to_value(&report).map_err(|error| {
                    crate::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis)
                })?;
                let request = envelope(job.job_id, None, Some(current.asset_id as i64), &body)?;
                verifying = Instant::now();
                asked = 0;
                let next = api
                    .mutation(
                        &mutation(journal, job, s, "asset.analysis", &request).guarded(lease),
                        &format!(
                            "/api/v1/jobs/{}/assets/{}/analysis",
                            job.job_id, current.asset_id
                        ),
                        &body,
                        false,
                        |v| {
                            let r = receipt(v, job, &fetched.identity, Some(&current))?;
                            if r.report_id.as_deref() != Some(&report.report_id) {
                                return Err(Error::new(Kind::Protocol));
                            }
                            Ok(r)
                        },
                    )
                    .await?;
                if next.action == ReceiptAction::Analyze {
                    return Err(Error::new(Kind::Protocol)
                        .at_operation("asset.analysis")
                        .at_stage(ApiStage::Acknowledgement));
                }
                current = next;
                // The time of the person check is not the time of the server.
                deadline = Instant::now() + receipt_wait;
            }
            ReceiptAction::Wait => {
                pipe.trace(
                    "verification",
                    "observe",
                    "info",
                    json!({}),
                    json!({"outcome":"pending","pending":1}),
                    None,
                );
                pipe.progress(Update::Phase(Phase::Verification)).await?;
                check_receipt_wait_deadline(Instant::now(), deadline)?;
                lease.wait(asks_again_in(asked, s.poll)).await?;
                asked += 1;
                let value = api
                    .request(
                        reqwest::Method::GET,
                        &format!(
                            "/api/v1/jobs/{}/asset-receipts/{}",
                            job.job_id, current.receipt_id
                        ),
                        None,
                        None,
                        false,
                    )
                    .await?;
                current = receipt(value, job, &fetched.identity, Some(&current))?;
            }
        }
    }
}
pub fn compatible_mime(left: &str, right: &str) -> bool {
    left == right
        || [left, right]
            .iter()
            .all(|mime| matches!(*mime, "image/heic" | "image/heif"))
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn the_server_is_asked_early_and_then_once_a_second() {
        let pauses: Vec<_> = (0..5).map(|asked| asks_again_in(asked, 5.0)).collect();
        assert_eq!(pauses, [0.125, 0.25, 0.5, 1.0, 1.0]);
        assert_eq!(asks_again_in(9, 0.025), 0.025);
    }
    #[test]
    fn times_name_only_the_steps_a_photo_went_through() {
        let mut took = Took {
            registration: Duration::from_millis(12),
            ..Took::default()
        };
        took.person = Some(Duration::from_millis(340));
        // Without a person nothing is looked up in the archive.
        assert_eq!(
            took.line(3),
            "Slide 3: time registration_ms=12 person_ms=340."
        );
        took.archive = Some(Duration::from_millis(1050));
        assert_eq!(
            took.line(3),
            "Slide 3: time registration_ms=12 person_ms=340 archive_ms=1050."
        );
    }
    #[test]
    fn photo_retry_after_accepts_numeric_and_http_date_but_rejects_ambiguity() {
        let received = DateTime::parse_from_rfc3339("2026-11-16T08:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let parse = |value: &'static str| {
            let mut headers = header::HeaderMap::new();
            headers.insert(header::RETRY_AFTER, header::HeaderValue::from_static(value));
            photo_retry_after(&headers, received)
        };
        let at = u64::try_from(received.timestamp_millis()).unwrap();
        assert_eq!(parse("600"), Some(at + 600_000));
        assert_eq!(parse("Mon, 16 Nov 2026 08:10:00 GMT"), Some(at + 600_000));
        assert_eq!(parse("Mon, 16 Nov 2026 07:50:00 GMT"), Some(at - 600_000));
        for invalid in [
            "-1",
            "+1",
            "1, 2",
            "Mon, 16 Nov 2026 08:10:00 PST",
            "999999999999999999999",
            "private value",
        ] {
            assert_eq!(parse(invalid), None);
        }
        let mut duplicate = header::HeaderMap::new();
        duplicate.append(header::RETRY_AFTER, header::HeaderValue::from_static("25"));
        duplicate.append(header::RETRY_AFTER, header::HeaderValue::from_static("30"));
        assert_eq!(photo_retry_after(&duplicate, received), None);
    }
    #[test]
    fn receipt_wait_deadline_preserves_protocol_class_and_local_context() {
        let deadline = Instant::now();
        assert!(check_receipt_wait_deadline(deadline, deadline + Duration::from_secs(1)).is_ok());
        for observed in [deadline, deadline + Duration::from_secs(1)] {
            let error = check_receipt_wait_deadline(observed, deadline).unwrap_err();
            assert_eq!(error.kind, Kind::Protocol);
            assert_eq!(error.status, None);
            assert_eq!(error.code, None);
            assert!(!error.retryable() && !error.definite());
            assert_eq!(
                error.diagnostic(),
                format!(
                    "Local operation receipt_verification failed. {}",
                    error.message()
                )
            );
            assert!(error.diagnostic().len() < 512);
        }
    }
    fn assert_local_refusal(error: &Error, operation: &str, private_values: &[&str]) {
        assert!(error.diagnostic().contains(operation));
        assert!(!error.retryable());
        assert!(!error.definite());
        assert_eq!(error.status, None);
        assert_eq!(error.code, None);
        for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            for private in private_values {
                assert!(!diagnostic.contains(private));
            }
        }
    }

    #[tokio::test]
    async fn photo_failures_keep_transient_connections_distinct_from_unavailable_originals() {
        use crate::{
            lease::Cancellation,
            test_http::{Peer, Reply, claim},
        };
        use std::os::unix::fs::PermissionsExt;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/private/tmp")
            .unwrap();
        let path = root.path().canonicalize().unwrap();
        let staging = path.join("staging");
        let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
        let job = claim(Uuid::new_v4());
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
        let api = Peer::start(
            vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let mut lease = Lease::start(
            api.client.clone(),
            job,
            journal,
            Cancellation::default(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        for (reply,expected) in [
            (Some(b"HTTP/1.1 404 Missing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Download),
            (Some(b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Service),
            (Some(b"HTTP/1.1 429 Limit\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::RateLimited),
            (Some(b"HTTP/1.1 403 Restricted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Restriction),
            (Some(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 4\r\nConnection: close\r\n\r\noops".as_slice()),Kind::Download),
            (None,Kind::Transport),
        ] {
            let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
            let downloader=Downloader::loopback(listener.local_addr().unwrap());
            let server=tokio::spawn(async move {
                let(stream,_)=listener.accept().await.unwrap();
                let mut read=BufReader::new(stream);
                loop { let mut line=String::new();read.read_line(&mut line).await.unwrap();if line=="\r\n" {break;} }
                if let Some(reply)=reply {read.get_mut().write_all(reply).await.unwrap();}
            });
            let mut settings=Settings::fixture();settings.download_retries=0;settings.download=1.0;
            let error=downloader.fetch("https://fixture.cdninstagram.com/photo","fixture-agent",&staging,&settings,&lease).await.err().unwrap();
            assert_eq!(error.kind,expected);
            assert_eq!(super::super::browser::workflow::permanent_skip(&error).is_some(),expected==Kind::Download);
            server.await.unwrap();
        }
        lease.stop().await.unwrap();
        assert_eq!(api.finish().await.len(), 1);
        assert!(fs::read_dir(staging).unwrap().next().is_none());
    }

    #[tokio::test]
    async fn request_pacing_applies_to_each_photo_attempt_outside_download_timeout() {
        use crate::{
            lease::Cancellation,
            test_http::{Peer, Reply, claim},
        };
        use std::os::unix::fs::PermissionsExt;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/private/tmp")
            .unwrap();
        let path = root.path().canonicalize().unwrap();
        let staging = path.join("staging");
        let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
        let job = claim(Uuid::new_v4());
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
        let api = Peer::start(
            vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let mut lease = Lease::start(
            api.client.clone(),
            job,
            journal,
            Cancellation::default(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let downloader = Downloader::loopback(listener.local_addr().unwrap());
        let times = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = times.clone();
        let started = Instant::now();
        let server = tokio::spawn(async move {
            for attempt in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                captured.lock().unwrap().push(Instant::now());
                let mut read = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    read.read_line(&mut line).await.unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                let reply = if attempt == 0 {
                    b"HTTP/1.1 503 Retry\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .as_slice()
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nConnection: close\r\n\r\n\xff\xd8\xffpace".as_slice()
                };
                read.get_mut().write_all(reply).await.unwrap();
            }
        });
        let mut settings = Settings::fixture();
        settings.action_pacing = crate::pacing::ActionPacing::fixed(Duration::from_millis(100));
        settings.download = 0.05;
        settings.download_retries = 1;
        let fetched = downloader
            .fetch(
                "https://fixture.cdninstagram.com/photo",
                "fixture-agent",
                &staging,
                &settings,
                &lease,
            )
            .await
            .unwrap();
        fetched.verify().unwrap();
        drop(fetched);
        server.await.unwrap();
        let times = times.lock().unwrap().clone();
        assert_eq!(times.len(), 2);
        assert!(times[0].saturating_duration_since(started) >= Duration::from_millis(100));
        assert!(times[1].saturating_duration_since(times[0]) >= Duration::from_millis(100));
        lease.stop().await.unwrap();
        assert_eq!(api.finish().await.len(), 1);
        assert!(fs::read_dir(staging).unwrap().next().is_none());
    }

    #[tokio::test]
    async fn no_photo_is_requested_during_a_wait_of_the_shared_pace() {
        use crate::{
            lease::Cancellation,
            test_http::{Peer, Reply, claim},
        };
        use std::os::unix::fs::PermissionsExt;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/private/tmp")
            .unwrap();
        let path = root.path().canonicalize().unwrap();
        let staging = path.join("staging");
        let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
        let job = claim(Uuid::new_v4());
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
        let api = Peer::start(
            vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let mut lease = Lease::start(
            api.client.clone(),
            job,
            journal,
            Cancellation::default(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let downloader = Downloader::loopback(listener.local_addr().unwrap());
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = requests.clone();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut read = BufReader::new(stream);
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                loop {
                    let mut line = String::new();
                    read.read_line(&mut line).await.unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                let reply = b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nConnection: close\r\n\r\n\xff\xd8\xffpace";
                read.get_mut().write_all(reply).await.unwrap();
            }
        });
        let fixture = crate::pace::tests::Fixture::new();
        let pace = fixture.hurried();
        let mut settings = Settings::fixture();
        settings.download_retries = 3;
        settings.action_pacing = crate::pacing::ActionPacing::shared(pace.clone(), false);
        let fetch = || {
            downloader.fetch(
                "https://fixture.cdninstagram.com/photo",
                "fixture-agent",
                &staging,
                &settings,
                &lease,
            )
        };
        fetch().await.unwrap();
        // Another photo of the same page needs no question.
        fetch().await.unwrap();
        assert_eq!(fixture.rules().asked.len(), 1);
        pace.rate_limited(None, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(fetch().await.err().unwrap().kind, Kind::PaceWait);
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 2);
        fixture.rules().later += 28_801;
        fetch().await.unwrap();
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 3);
        server.abort();
        lease.stop().await.unwrap();
        api.finish().await;
    }

    #[tokio::test]
    async fn campaign_downloader_reuses_connections_without_sharing_credentials_or_cookies() {
        use crate::{
            lease::Cancellation,
            test_http::{Peer, Reply, claim},
        };
        use std::os::unix::fs::PermissionsExt;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };

        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/private/tmp")
            .unwrap();
        let path = root.path().canonicalize().unwrap();
        let staging = path.join("staging");
        let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
        let job = claim(Uuid::new_v4());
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
        let api = Peer::start(
            vec![Reply::Json(
                200,
                json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let mut lease = Lease::start(
            api.client.clone(),
            job,
            journal,
            Cancellation::default(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            // The first two acquisitions must arrive on one socket. A distinct
            // campaign transport must establish its own socket for the third.
            for requests in [vec!["/first", "/second"], vec!["/isolated"]] {
                let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut reader = BufReader::new(stream);
                for path in requests {
                    let mut line = String::new();
                    tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
                    let mut headers = std::collections::BTreeMap::new();
                    loop {
                        line.clear();
                        tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
                            .await
                            .unwrap()
                            .unwrap();
                        assert!(!line.is_empty() && line.len() <= 16_384);
                        if line == "\r\n" {
                            break;
                        }
                        let (name, value) = line.split_once(':').unwrap();
                        assert!(
                            headers
                                .insert(name.to_ascii_lowercase(), value.trim().to_owned())
                                .is_none()
                        );
                    }
                    for absent in [
                        "authorization",
                        "proxy-authorization",
                        "cookie",
                        "idempotency-key",
                    ] {
                        assert!(!headers.contains_key(absent));
                    }
                    assert_eq!(headers["user-agent"], "isolated-cdn-fixture");
                    assert_eq!(headers["referer"], "https://www.instagram.com/");
                    assert_eq!(headers["accept-encoding"], "identity");
                    reader.get_mut().write_all(b"HTTP/1.1 200 Fixture\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nSet-Cookie: ignored=fixture; Path=/\r\nConnection: keep-alive\r\n\r\n\xff\xd8\xffpool").await.unwrap();
                }
            }
        });
        let downloader = Downloader::loopback(address);
        let isolated = Downloader::loopback(address);
        let settings = Settings::fixture();
        for (downloader, path) in [
            (&downloader, "first"),
            (&downloader, "second"),
            (&isolated, "isolated"),
        ] {
            let fetched = downloader
                .fetch(
                    &format!("https://fixture.cdninstagram.com/{path}"),
                    "isolated-cdn-fixture",
                    &staging,
                    &settings,
                    &lease,
                )
                .await
                .unwrap();
            fetched.verify().unwrap();
            assert_eq!(fetched.bytes.as_slice(), b"\xff\xd8\xffpool");
            assert_eq!(fetched.identity.byte_size, 7);
            assert_eq!(fetched.host, "fixture.cdninstagram.com");
            assert_eq!(fetched.source_path, format!("/{path}"));
            drop(fetched);
        }
        server.await.unwrap();
        lease.stop().await.unwrap();
        assert!(fs::read_dir(staging).unwrap().next().is_none());
        assert_eq!(api.finish().await.len(), 1);
    }

    #[test]
    fn analysis_input_uses_validated_existing_original_identity() {
        let identity = hash_bytes(b"original fixture").unwrap();
        let policy =
            AnalysisPolicy::create_person_only(muselens_core::media::PersonFilter::default())
                .unwrap();
        let path = Path::new("/private/tmp/owned-original/media.part");
        let request = analysis_request(path, "image/png", &identity, &policy).unwrap();
        assert_eq!(request.as_object().unwrap().len(), 5);
        assert_eq!(request["expected_sha256"], identity.sha256);
        assert_eq!(
            request["expected_byte_size"].as_u64(),
            Some(identity.byte_size)
        );
        assert!(!request["expected_byte_size"].is_f64());
        for (size, sha256) in [
            (0, identity.sha256.clone()),
            (
                muselens_core::media::MAX_IMAGE_BYTES + 1,
                identity.sha256.clone(),
            ),
            (identity.byte_size, "a".repeat(63)),
            (identity.byte_size, "A".repeat(64)),
        ] {
            let invalid = ByteIdentity {
                byte_size: size,
                sha256,
                ..identity.clone()
            };
            let error = analysis_request(path, "image/png", &invalid, &policy).unwrap_err();
            assert_eq!(error.kind, Kind::Protocol);
            assert_local_refusal(
                &error,
                "original_validation",
                &[path.to_str().unwrap(), &invalid.sha256],
            );
        }
        assert!(
            analysis_request(
                Path::new("/private/tmp/./media.part"),
                "image/png",
                &identity,
                &policy
            )
            .is_err()
        );
        assert!(analysis_request(path, "text/plain", &identity, &policy).is_err());
        let mut invalid_policy = policy.clone();
        invalid_policy.analyzer_version = "https://private.invalid/?token=fixture-secret".into();
        let error = analysis_request(path, "image/png", &identity, &invalid_policy).unwrap_err();
        assert_eq!(error.kind, Kind::Protocol);
        assert_local_refusal(
            &error,
            "image_analysis",
            &[
                path.to_str().unwrap(),
                &invalid_policy.analyzer_version,
                &identity.sha256,
            ],
        );
    }
    #[tokio::test]
    async fn native_reply_must_prove_the_exact_requested_original_bytes() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let identity = hash_bytes(b"immutable original fixture").unwrap();
        let policy =
            AnalysisPolicy::create_person_only(muselens_core::media::PersonFilter::default())
                .unwrap();
        let evidence =
            json!({"original_sha256": identity.sha256, "original_byte_size": identity.byte_size});
        let mut wrong_hash = evidence.clone();
        wrong_hash["original_sha256"] = json!("0".repeat(64));
        let mut wrong_size = evidence.clone();
        wrong_size["original_byte_size"] = json!(identity.byte_size + 1);
        let mut coerced_size = evidence.clone();
        coerced_size["original_byte_size"] = json!(identity.byte_size as f64);
        let mut missing = evidence.clone();
        missing.as_object_mut().unwrap().remove("original_sha256");
        let reply = |proof| json!({"metadata":{}, "analysis":{"evidence":proof}});
        let mut malformed = reply(evidence.clone());
        malformed["unexpected"] = json!("https://private.invalid/?token=fixture-secret");
        for (reply, operation) in [
            (reply(evidence), None),
            (reply(wrong_hash), Some("original_validation")),
            (reply(wrong_size), Some("original_validation")),
            (reply(coerced_size), Some("original_validation")),
            (reply(missing), Some("original_validation")),
            (malformed, Some("image_analysis")),
        ] {
            let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
            native.set_nonblocking(true).unwrap();
            let output = rustix::io::dup(&engine).unwrap();
            let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
            let expected = identity.clone();
            let native = tokio::spawn(async move {
                let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["op"], "analyze_image");
                assert_eq!(request["generation"], 0);
                assert_eq!(request["args"].as_object().unwrap().len(), 5);
                assert_eq!(request["args"]["expected_sha256"], expected.sha256);
                assert_eq!(
                    request["args"]["expected_byte_size"].as_u64(),
                    Some(expected.byte_size)
                );
                let reply = reply.to_string();
                let mut frame = serde_json::to_vec(&json!({
                    "v":1, "type":"response", "id":request["id"], "generation":0, "ok":true, "result":reply
                })).unwrap();
                frame.push(b'\n');
                reader.get_mut().write_all(&frame).await.unwrap();
            });
            let result = analyze_original(
                &pipe,
                Path::new("/private/tmp/owned-original/media.part"),
                "image/png",
                &identity,
                &policy,
            )
            .await;
            assert_eq!(result.is_ok(), operation.is_none());
            if let Some(operation) = operation {
                let error = result.err().unwrap();
                assert_eq!(error.kind, Kind::Protocol);
                assert_local_refusal(
                    &error,
                    operation,
                    &[
                        "/private/tmp/owned-original/media.part",
                        &identity.sha256,
                        "https://private.invalid/",
                        "fixture-secret",
                    ],
                );
            }
            native.await.unwrap();
        }
    }
    #[test]
    fn url_guards_do_not_allow_suffix_tricks() {
        assert!(cdn("https://a.cdninstagram.com/photo?a=secret").is_ok());
        for bad in [
            "http://cdninstagram.com/a",
            "https://cdninstagram.com.evil.test/a",
            "https://user@cdninstagram.com/a",
            "https://cdninstagram.com:81/a",
            "https://private.invalid/photo?token=fixture-secret",
        ] {
            let error = cdn(bad).unwrap_err();
            assert_eq!(error.kind, Kind::Validation);
            assert_local_refusal(&error, "photo_download", &[bad, "fixture-secret"]);
        }
    }
    #[test]
    fn ftyp_minor_version_is_not_a_brand() {
        let mut b = Vec::from(20u32.to_be_bytes());
        b.extend_from_slice(b"ftypmif1avifmif1");
        assert_eq!(sniff(&b), Some(("image/heif", ".heif")));
    }
    #[test]
    fn triple_identity_matches_known_bytes() {
        let i = hash_bytes(b"abc").unwrap();
        assert_eq!(
            i.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(i.byte_size, 3);
        assert_eq!(i.sha512.len(), 128);
        assert_eq!(i.blake3.len(), 64);
    }
}
#[cfg(all(test, unix))]
mod filesystem_tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[test]
    fn mime_family_equivalence_is_narrow() {
        assert!(compatible_mime("image/heif", "image/heic"));
        assert!(compatible_mime("image/heic", "image/heif"));
        assert!(!compatible_mime("image/avif", "image/heic"));
        assert!(!compatible_mime("image/png", "image/jpeg"));
    }
    #[test]
    fn reclamation_keeps_foreign_files_and_never_follows_symlink() {
        let parent = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        let root = parent.path().join("staging");
        bootstrap::private_directory(&root, true).unwrap();
        let outside = parent.path().join("outside");
        bootstrap::private_directory(&outside, true).unwrap();
        let foreign = outside.join("media.part");
        bootstrap::atomic_private(&foreign, b"retained-other-data", false).unwrap();
        symlink(
            &outside,
            root.join(format!("instagram-agent-{}", Uuid::new_v4().simple())),
        )
        .unwrap();
        let own = root.join(format!("instagram-agent-{}", Uuid::new_v4().simple()));
        bootstrap::private_directory(&own, true).unwrap();
        bootstrap::atomic_private(&own.join("media.part"), b"stale-transfer", false).unwrap();
        let obsolete_name = root.join("instagram-agent-deadbeef");
        bootstrap::private_directory(&obsolete_name, true).unwrap();
        bootstrap::atomic_private(
            &obsolete_name.join("media.part"),
            b"unrecognized-format",
            false,
        )
        .unwrap();
        let unknown = root.join("operator-note");
        std::fs::write(&unknown, b"preserve").unwrap();
        reclaim(&root).unwrap();
        let unsafe_root = parent.path().join("PRIVATE_STAGING_ALIAS");
        symlink(&outside, &unsafe_root).unwrap();
        let error = reclaim(&unsafe_root).unwrap_err();
        assert_eq!(error.kind, Kind::Bootstrap);
        assert!(
            error
                .diagnostic()
                .starts_with("Local operation recovery_scan failed.")
        );
        assert!(!error.retryable() && !error.definite());
        for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
            assert!(!output.contains("PRIVATE_STAGING_ALIAS"));
            assert!(!output.contains(parent.path().to_str().unwrap()));
        }
        assert_eq!(std::fs::read(foreign).unwrap(), b"retained-other-data");
        assert!(unknown.exists());
        assert!(!own.exists());
        assert_eq!(
            std::fs::read(obsolete_name.join("media.part")).unwrap(),
            b"unrecognized-format"
        );
        assert_eq!(
            std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}
