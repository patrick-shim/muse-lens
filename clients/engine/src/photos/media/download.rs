//! Taking the bytes of a photo from Instagram.
use super::*;

#[cfg(all(feature = "soak", not(debug_assertions)))]
compile_error!("an engine for tests/soak is never released");

pub(super) fn cdn(raw: &str) -> Result<url::Url> {
    let url = url::Url::parse(raw).map_err(|_| {
        Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
    })?;
    let host = url.host_str().unwrap_or("");
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || !address::PHOTO_HOSTS
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
    {
        return Err(Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload));
    }
    Ok(url)
}
pub(super) fn sniff(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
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
pub struct Downloader {
    pub(super) client: Client,
    pub(super) trace: Option<Arc<NativePipe>>,
    #[cfg(test)]
    test_endpoint: Option<url::Url>,
}
/// Another one, given while building, lets two of these tests run beside each other.
#[cfg(feature = "soak")]
pub fn soak_port() -> u16 {
    option_env!("MUSELENS_SOAK_SITE_PORT")
        .and_then(|port| port.parse().ok())
        .unwrap_or(18443)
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
                std::net::SocketAddr::from(([127, 0, 0, 1], soak_port())),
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

    pub(super) fn request(&self, destination: &url::Url) -> reqwest::RequestBuilder {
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
    pub(super) fn loopback(address: std::net::SocketAddr) -> Self {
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
                    json!({"operation":"download","kind":crate::base::trace::kind(error.kind),"outcome":"failed"})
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
                .announce(self.trace.as_deref(), crate::pace::pacing::Action::Photo)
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
        .permit(
            crate::pace::pacing::Action::Photo,
            &lease.browser_cancellation(),
        )
        .await;
    if result.is_err() {
        // The lease knows best why it ended.
        lease.check().await?;
    }
    result.map(|_| ())
}
// Keep only a UTC deadline that the desktop can represent, never the header text.
pub(super) fn photo_retry_after(
    headers: &header::HeaderMap,
    received: DateTime<Utc>,
) -> Option<u64> {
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
impl Error {
    /// The address of a photo says itself until when it is good, and that time is over. A page that
    /// is opened again has another one. Should that be refused too, this is what any refusal is.
    pub(crate) fn expired_photo_address() -> Self {
        let mut error =
            Self::new(Kind::Restriction).at_local_operation(LocalOperation::PhotoDownload);
        error.code = Some("photo_address_expired".to_owned());
        error
    }
    pub(crate) fn is_expired_photo_address(&self) -> bool {
        self.kind == Kind::Restriction && self.code.as_deref() == Some("photo_address_expired")
    }
}
/// Instagram writes the last second of an address into it, as `oe`.
pub(super) fn address_expired(address: &url::Url, now: DateTime<Utc>) -> bool {
    let last = address.query_pairs().find(|(name, _)| name == "oe");
    last.and_then(|(_, second)| i64::from_str_radix(&second, 16).ok())
        .is_some_and(|second| second < now.timestamp())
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
                .header(header::REFERER, format!("{ORIGIN}/"))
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
    if matches!(status, 403 | 404 | 410) && address_expired(&destination, wake::now()) {
        return Err(Error::expired_photo_address());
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
