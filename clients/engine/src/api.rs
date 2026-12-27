//! Authenticated contract HTTP. No redirects, proxy discovery or hidden mutation retry.
use crate::{
    bootstrap::{self, Bootstrap},
    error::{ApiStage, Error, Kind, Result},
    journal::{Journal, PostSealExpectation, ReceiptBinding, Record},
    strict_json, wake,
};
use futures_util::StreamExt;
use muselens_core::contracts::Validate;
use reqwest::{Client, Method, header};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;
#[derive(Clone)]
pub struct ApiClient {
    client: Client,
    trace: Option<Arc<crate::pipe::NativePipe>>,
    pub agent_id: Option<Uuid>,
    token: Option<String>,
    server: String,
}
pub struct Mutation<'a> {
    pub journal: &'a Journal,
    pub run: Uuid,
    pub operation: &'a str,
    pub receipt: &'a Value,
    pub attempts: u32,
    pub backoff: f64,
    pub max_backoff: f64,
    pub guard: Option<MutationGuard<'a>>,
    pub response_binding: Option<ReceiptBinding>,
}
pub enum MutationGuard<'a> {
    Lease(&'a crate::lease::Lease),
    Fence(&'a crate::lease::Cancellation),
}
/// Attempts that a sleep of the computer cost do not count. Only a request that can be
/// called off waits longer for them.
struct AfterSleep {
    pauses: wake::Pauses,
    waited: f64,
}
impl AfterSleep {
    /// Without a lease that ends, the caller decides about longer waits.
    const PATIENCE: f64 = 60.0;
    fn new() -> Self {
        Self {
            pauses: wake::Pauses::new(),
            waited: 0.0,
        }
    }
    fn pause(&mut self, sent: wake::Mark, error: &Error, policy: &Mutation) -> Option<f64> {
        let leased = matches!(policy.guard, Some(MutationGuard::Lease(_)));
        if policy.guard.is_none()
            || !matches!(error.kind, Kind::Transport | Kind::Service)
            || !wake::explains(sent, error)
            || (!leased && self.waited >= Self::PATIENCE)
        {
            return None;
        }
        let pause = self.pauses.next();
        self.waited += pause;
        Some(pause)
    }
}
impl<'a> Mutation<'a> {
    fn validate(&self) -> Result<()> {
        if !(1..=11).contains(&self.attempts)
            || !self.backoff.is_finite()
            || !self.max_backoff.is_finite()
            || self.backoff < 0.0
            || self.max_backoff < self.backoff
            || self.max_backoff > 86400.0
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn guarded(mut self, lease: &'a crate::lease::Lease) -> Self {
        self.guard = Some(MutationGuard::Lease(lease));
        self
    }
    pub fn expect_post_seal(mut self, expected: PostSealExpectation) -> Self {
        self.response_binding = Some(ReceiptBinding::PostSeal(expected));
        self
    }
    pub fn fenced(mut self, fence: &'a crate::lease::Cancellation) -> Self {
        self.guard = Some(MutationGuard::Fence(fence));
        self
    }
    async fn check(&self) -> Result<()> {
        match self.guard {
            Some(MutationGuard::Lease(lease)) => lease.check().await,
            Some(MutationGuard::Fence(fence)) => fence.check(),
            None => Ok(()),
        }
    }
    async fn wait(&self, seconds: f64) -> Result<()> {
        match self.guard {
            Some(MutationGuard::Lease(lease)) => lease.wait(seconds).await,
            Some(MutationGuard::Fence(fence)) => fence.wait(seconds).await,
            None => {
                tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
                Ok(())
            }
        }
    }
}
impl ApiClient {
    pub fn enrolled(b: &Bootstrap) -> Result<Self> {
        Self::new(
            &b.control_plane.api_url,
            Some(b.control_plane.agent_id),
            Some(bootstrap::token(b)?),
        )
    }
    /// Names an Instagram account in the files of this app without its number.
    pub(crate) fn login_mark(&self, login: &str) -> Result<String> {
        let token = self
            .token
            .as_ref()
            .ok_or_else(|| Error::new(Kind::Authentication))?;
        Ok(muselens_core::security::derive_login_name(
            token.as_bytes(),
            login,
        ))
    }
    pub fn enrollment(server: &str) -> Result<Self> {
        Self::new(server, None, None)
    }
    fn new(server: &str, agent_id: Option<Uuid>, token: Option<String>) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::new(Kind::Transport))?;
        Ok(Self {
            client,
            trace: None,
            agent_id,
            token,
            server: server.to_owned(),
        })
    }
    pub fn with_trace(mut self, pipe: Arc<crate::pipe::NativePipe>) -> Self {
        self.trace = Some(pipe);
        self
    }
    fn trace(&self, event: &str, context: Value, facts: Value, duration: Option<Duration>) {
        if let Some(pipe) = &self.trace {
            pipe.trace(
                "server",
                event,
                if event == "fail" { "warning" } else { "info" },
                context,
                facts,
                duration,
            );
        }
    }
    #[cfg(test)]
    pub(crate) fn loopback(address: std::net::SocketAddr, agent: Uuid) -> Self {
        assert!(address.ip().is_loopback());
        Self::new(
            &format!("http://{address}"),
            Some(agent),
            Some(format!("iga1.{agent}.{}", "f".repeat(48))),
        )
        .unwrap()
    }
    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.server)
    }
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<Uuid>,
        allow_empty: bool,
    ) -> Result<Option<Value>> {
        validate_path(path)?;
        let readonly = method == Method::GET
            || path == "/api/v1/idempotency/reconcile"
            || read_only_worklist(path);
        if !readonly && key.is_none() {
            return Err(Error::new(Kind::Protocol));
        }
        if readonly && key.is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        let profile_catalog = method == Method::GET && body.is_none();
        let mut request = self
            .client
            .request(method, self.url(path))
            .header(header::ACCEPT, "application/json")
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "muselens-native-client/1");
        if let (Some(agent), Some(token)) = (self.agent_id, &self.token) {
            request = request
                .header("X-Agent-ID", agent.to_string())
                .bearer_auth(token);
            if profile_catalog && profile_catalog_agent(path) == Some(agent) {
                request = request.header("X-MuseLens-Profile-Folders", "1");
            }
        }
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key.to_string());
        }
        if let Some(body) = body {
            let encoded = muselens_core::canonical::to_string(body)?;
            if encoded.len() > 1_048_576 {
                return Err(Error::new(Kind::Protocol));
            }
            request = request
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .body(encoded);
        }
        let context = key.map_or_else(|| json!({}), |key| json!({"mutation_id":key}));
        let operation = trace_operation(path, body);
        let started = std::time::Instant::now();
        self.trace(
            "begin",
            context.clone(),
            json!({"operation":operation,"phase":"request"}),
            None,
        );
        let sent = wake::mark();
        let response = match request.send().await {
            Ok(response) => {
                wake::answered(sent);
                response
            }
            Err(_) => {
                self.trace("fail",context,json!({"operation":operation,"phase":"response","kind":"processing","outcome":"failed"}),Some(started.elapsed()));
                return Err(Error::new(Kind::Transport).at_stage(ApiStage::Transport));
            }
        };
        let status = response.status().as_u16();
        let result = decode_response(response, allow_empty)
            .await
            .map_err(|error| error.at_http_response(status));
        self.trace(if result.is_ok(){"end"}else{"fail"},context,json!({"operation":operation,"phase":"response","http_status":status,"outcome":if result.is_ok(){"ok"}else{"rejected"}}),Some(started.elapsed()));
        result
    }
    /// One request with the key of this computer, answered as the server said it. A body
    /// that is no JSON object, as from a proxy, is null.
    pub(crate) async fn relay(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        const LARGEST: usize = 1_048_576;
        let (status, _, bytes) = self.plain(method, path, body, LARGEST).await?;
        let body = strict_json::parse(&bytes, LARGEST)
            .ok()
            .filter(Value::is_object);
        Ok((status, body.unwrap_or(Value::Null)))
    }
    /// A photo of the archive as the server hands it out, whole and unchanged on the way.
    pub(crate) async fn photo(&self, path: &str) -> Result<(u16, Vec<u8>)> {
        use sha2::{Digest, Sha256};
        let largest = muselens_core::media::MAX_IMAGE_BYTES as usize;
        let (status, headers, bytes) = self.plain(Method::GET, path, None, largest).await?;
        let expected = headers.get("X-Content-SHA256");
        if status == 200
            && expected.is_none_or(|expected| {
                expected.as_bytes() != hex::encode(Sha256::digest(&bytes)).as_bytes()
            })
        {
            return Err(Error::new(Kind::Transport));
        }
        Ok((status, bytes))
    }
    async fn plain(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        largest: usize,
    ) -> Result<(u16, header::HeaderMap, Vec<u8>)> {
        let unreachable = |_| Error::new(Kind::Transport);
        let token = self
            .token
            .as_ref()
            .ok_or_else(|| Error::new(Kind::Authentication))?;
        let mut request = self
            .client
            .request(method, self.url(path))
            .header(header::ACCEPT, "application/json, application/octet-stream")
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "muselens-native-client/1")
            .bearer_auth(token);
        if let Some(body) = body {
            request = request
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .body(muselens_core::canonical::to_string(body)?);
        }
        let mut response = request.send().await.map_err(unreachable)?;
        let headers = std::mem::take(response.headers_mut());
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            bytes.extend_from_slice(&chunk.map_err(unreachable)?);
            if bytes.len() > largest {
                return Err(Error::new(Kind::Transport));
            }
        }
        Ok((status, headers, bytes))
    }
    /// Append the rest of a file of `size` bytes, of which `have` are here already.
    pub(crate) async fn download(
        &self,
        path: &str,
        have: u64,
        size: u64,
        output: &mut (impl std::io::Write + Send),
    ) -> Result<()> {
        // The whole file may take long. What must not happen is silence.
        const SILENCE: Duration = Duration::from_secs(60);
        const WHOLE: Duration = Duration::from_secs(6 * 3600);
        let lost = |_| Error::new(Kind::Transport).at_stage(ApiStage::Transport);
        validate_path(path)?;
        let (Some(agent), Some(token)) = (self.agent_id, &self.token) else {
            return Err(Error::new(Kind::Authentication));
        };
        let mut request = self
            .client
            .get(self.url(path))
            .timeout(WHOLE)
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "muselens-native-client/1")
            .header("X-Agent-ID", agent.to_string())
            .bearer_auth(token);
        if have > 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let response = tokio::time::timeout(SILENCE, request.send())
            .await
            .map_err(|_| Error::new(Kind::Transport))?
            .map_err(lost)?;
        let status = response.status().as_u16();
        let range = response.headers().get(header::CONTENT_RANGE);
        let wanted = format!("bytes {have}-{}/{size}", size - 1);
        if status >= 400 {
            decode_response(response, false).await?;
            return Err(Error::new(Kind::Protocol));
        }
        // Only the part that was asked for fits behind what is here.
        if status != if have > 0 { 206 } else { 200 }
            || have > 0 && range.is_none_or(|range| range.as_bytes() != wanted.as_bytes())
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut left = size - have;
        let mut stream = response.bytes_stream();
        while left > 0 {
            let part = tokio::time::timeout(SILENCE, stream.next())
                .await
                .map_err(|_| Error::new(Kind::Transport))?
                .ok_or_else(|| Error::new(Kind::Transport))?
                .map_err(lost)?;
            left = left
                .checked_sub(part.len() as u64)
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            output.write_all(&part).map_err(crate::error::filesystem)?;
        }
        Ok(())
    }
    pub async fn read<T: Validate>(&self, path: &str, body: Option<&Value>) -> Result<T> {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let value = self
            .request(method, path, body, None, false)
            .await?
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        T::decode(value).map_err(Into::into)
    }
    pub async fn mutation<T>(
        &self,
        policy: &Mutation<'_>,
        path: &str,
        body: &Value,
        allow_empty: bool,
        accept: impl Fn(Option<Value>) -> Result<T>,
    ) -> Result<T> {
        self.mutation_inner(policy, path, body, allow_empty, accept)
            .await
            .map_err(|error| error.at_operation(policy.operation))
    }
    async fn mutation_inner<T>(
        &self,
        policy: &Mutation<'_>,
        path: &str,
        body: &Value,
        allow_empty: bool,
        accept: impl Fn(Option<Value>) -> Result<T>,
    ) -> Result<T> {
        policy
            .validate()
            .map_err(|error| error.at_stage(ApiStage::Preparation))?;
        policy.check().await?;
        if let Some(binding) = &policy.response_binding {
            if allow_empty {
                return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Preparation));
            }
            binding
                .validate_dispatch(path, body, policy.receipt)
                .map_err(|error| error.at_stage(ApiStage::Preparation))?;
        }
        let key = policy
            .journal
            .bound_key(
                policy.run,
                policy.operation,
                policy.receipt,
                policy.response_binding.as_ref(),
            )
            .map_err(|error| error.at_stage(ApiStage::Recovery))?;
        self.trace("begin",json!({"mutation_id":key}),json!({"operation":trace_operation(path,Some(body)),"phase":"request","outcome":"pending"}),None);
        let mut attempt = 0;
        let mut slept = AfterSleep::new();
        loop {
            policy.check().await?;
            let sent = wake::mark();
            match self
                .request(Method::POST, path, Some(body), Some(key), allow_empty)
                .await
            {
                Ok(value) => {
                    if let Some(binding) = &policy.response_binding {
                        binding
                            .validate_response(value.as_ref().ok_or_else(|| {
                                Error::new(Kind::Protocol).at_stage(ApiStage::Acknowledgement)
                            })?)
                            .map_err(|error| error.at_stage(ApiStage::Acknowledgement))?;
                    }
                    let accepted =
                        accept(value).map_err(|error| error.at_stage(ApiStage::Acknowledgement))?;
                    policy
                        .journal
                        .complete(key)
                        .map_err(|error| error.at_stage(ApiStage::Recovery))?;
                    self.trace(
                        "end",
                        json!({"mutation_id":key}),
                        json!({"operation":trace_operation(path,Some(body)),"outcome":"accepted"}),
                        None,
                    );
                    return Ok(accepted);
                }
                Err(error) => {
                    if !error.retryable() {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    if let Some(pause) = slept.pause(sent, &error, policy) {
                        policy.wait(pause).await?;
                        continue;
                    }
                    if attempt + 1 >= policy.attempts {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    let delay = wake::retry_after(policy.backoff, policy.max_backoff, attempt);
                    self.trace("retry",json!({"mutation_id":key}),json!({"operation":trace_operation(path,Some(body)),"attempt":attempt+1,"kind":crate::trace::kind(error.kind),"unknown_ack":!error.definite()}),None);
                    policy.wait(delay).await?;
                    attempt += 1;
                }
            }
        }
    }
    pub async fn upload(
        &self,
        policy: &Mutation<'_>,
        upload: Uuid,
        job: &muselens_core::contracts::jobs::ClaimResponse,
        payload: Arc<Vec<u8>>,
        mime: &str,
        identity: &muselens_core::media::ByteIdentity,
    ) -> Result<Value> {
        self.upload_inner(policy, upload, job, payload, mime, identity)
            .await
            .map_err(|error| error.at_operation(policy.operation))
    }
    async fn upload_inner(
        &self,
        policy: &Mutation<'_>,
        upload: Uuid,
        job: &muselens_core::contracts::jobs::ClaimResponse,
        payload: Arc<Vec<u8>>,
        mime: &str,
        identity: &muselens_core::media::ByteIdentity,
    ) -> Result<Value> {
        policy.validate()?;
        if policy.response_binding.is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        policy.check().await?;
        identity.validate()?;
        if identity.byte_size != payload.len() as u64
            || &crate::media::hash_bytes(&payload)? != identity
        {
            return Err(Error::new(Kind::Validation));
        }
        let key = policy.journal.bound_key(
            policy.run,
            policy.operation,
            policy.receipt,
            policy.response_binding.as_ref(),
        )?;
        let agent = self
            .agent_id
            .ok_or_else(|| Error::new(Kind::Authentication))?;
        let token = self
            .token
            .as_ref()
            .ok_or_else(|| Error::new(Kind::Authentication))?;
        let mut attempt = 0;
        let mut slept = AfterSleep::new();
        loop {
            policy.check().await?;
            let sent = wake::mark();
            let started = std::time::Instant::now();
            self.trace(
                "begin",
                json!({"mutation_id":key}),
                json!({"operation":"upload.content","attempt":attempt,"byte_size":payload.len()}),
                None,
            );
            let response = self
                .client
                .put(self.url(&format!("/api/v1/uploads/{upload}/content")))
                .header("X-Agent-ID", agent.to_string())
                .bearer_auth(token)
                .header("Idempotency-Key", key.to_string())
                .header("X-Job-ID", job.job_id.to_string())
                .header("X-Run-ID", job.run_id.to_string())
                .header("X-Lease-Token", &job.lease_token)
                .header("X-Fence-Generation", job.fence_generation.to_string())
                .header("X-Content-SHA256", &identity.sha256)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CONTENT_LENGTH, payload.len())
                .header(header::ACCEPT, "application/json")
                .header(header::ACCEPT_ENCODING, "identity")
                .body(payload.as_ref().clone())
                .send()
                .await;
            let status = response
                .as_ref()
                .ok()
                .map(|response| response.status().as_u16());
            let result = match response {
                Ok(response) => {
                    wake::answered(sent);
                    let status = response.status().as_u16();
                    decode_response(response, false)
                        .await
                        .map_err(|error| error.at_http_response(status))
                }
                Err(_) => Err(Error::new(Kind::Transport).at_stage(ApiStage::Transport)),
            };
            let mut facts = json!({"operation":"upload.content","phase":"response","attempt":attempt,"outcome":if result.is_ok(){"pending"}else{"failed"}});
            if let Some(status) = status {
                facts["http_status"] = json!(status);
            }
            self.trace(
                if result.is_ok() { "end" } else { "fail" },
                json!({"mutation_id":key}),
                facts,
                Some(started.elapsed()),
            );
            match result {
                Ok(Some(value)) => {
                    let accepted = muselens_core::contracts::media::UploadContentResponse::decode(
                        value.clone(),
                    )
                    .map_err(|error| Error::from(error).at_stage(ApiStage::Acknowledgement))?;
                    if accepted.upload_id != upload
                        || accepted.byte_size != payload.len() as i64
                        || accepted.sha256 != identity.sha256
                        || accepted.sha512 != identity.sha512
                        || accepted.blake3 != identity.blake3
                    {
                        return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Acknowledgement));
                    }
                    policy
                        .journal
                        .complete(key)
                        .map_err(|error| error.at_stage(ApiStage::Recovery))?;
                    return Ok(value);
                }
                Ok(None) => {
                    return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Acknowledgement));
                }
                Err(error) => {
                    if !error.retryable() {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    if let Some(pause) = slept.pause(sent, &error, policy) {
                        policy.wait(pause).await?;
                        continue;
                    }
                    if attempt + 1 == policy.attempts {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    policy
                        .wait(wake::retry_after(
                            policy.backoff,
                            policy.max_backoff,
                            attempt,
                        ))
                        .await?;
                    attempt += 1;
                }
            }
        }
    }
    pub async fn reconcile(
        &self,
        record: &Record,
    ) -> Result<muselens_core::contracts::agents::IdempotencyReconcileResponse> {
        self.trace(
            "begin",
            json!({"mutation_id":record.request_id}),
            json!({"operation":"verify","phase":"reconcile"}),
            None,
        );
        let result=self.read("/api/v1/idempotency/reconcile",Some(&json!({"request_id":record.request_id,"operation":record.operation,"request_sha256":record.request_sha256}))).await;
        self.trace(
            if result.is_ok() { "end" } else { "fail" },
            json!({"mutation_id":record.request_id}),
            json!({"operation":"verify","phase":"reconcile","reconciled":result.is_ok()}),
            None,
        );
        result
    }
}
fn trace_operation(path: &str, body: Option<&Value>) -> &'static str {
    match path
        .split('?')
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("")
    {
        "claim" => "job.claim",
        "worklist" => "job.worklist",
        "status" => "job.status",
        "heartbeat" if path.contains("/agents/") => "agent.heartbeat",
        "heartbeat" => "job.heartbeat",
        "browser-seal" => "job.browser_seal",
        "complete" => "job.complete",
        "release" => "job.release",
        "fail" => "job.fail",
        "discoveries" => {
            if body.is_some_and(|body| body["scan"]["final_batch"] == true) {
                "discovery.close"
            } else {
                "discovery.batch"
            }
        }
        "inspect" => "post.inspect",
        "resume" => "post.resume",
        "seal" => "post.seal",
        "defer" => "post.defer",
        "skip" => "post.skip",
        "preflight" => "asset.preflight",
        "analysis" => "asset.analysis",
        "uploads" => "upload.init",
        _ => "verify",
    }
}
fn read_only_worklist(path: &str) -> bool {
    let Some(id) = path
        .strip_prefix("/api/v1/jobs/")
        .and_then(|s| s.strip_suffix("/worklist"))
    else {
        return false;
    };
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}
fn profile_catalog_agent(path: &str) -> Option<Uuid> {
    let route = path.split('?').next()?;
    let id = route
        .strip_prefix("/api/v1/agents/")?
        .strip_suffix("/profiles")?;
    Uuid::parse_str(id).ok()
}
fn validate_path(path: &str) -> Result<()> {
    let (route, query) = path
        .split_once('?')
        .map_or((path, None), |(a, b)| (a, Some(b)));
    let suffix = route
        .strip_prefix("/api/v1/")
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if suffix.split('/').any(|segment| {
        segment.is_empty()
            || matches!(segment, "." | "..")
            || !segment
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._~-".contains(&c))
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    if let Some(query) = query {
        if profile_catalog_agent(route).is_none() {
            return Err(Error::new(Kind::Protocol));
        }
        let mut keys = std::collections::BTreeSet::new();
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if !keys.insert(key)
                || !matches!(key, "after_profile_id" | "limit")
                || value.is_empty()
                || (value.len() > 1 && value.starts_with('0'))
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(Error::new(Kind::Protocol));
            }
            let number = value.parse::<i64>().map_err(crate::error::protocol)?;
            if number < 0 || (key == "limit" && !(1..=100).contains(&number)) {
                return Err(Error::new(Kind::Protocol));
            }
        }
    }
    Ok(())
}
async fn decode_response(response: reqwest::Response, allow_empty: bool) -> Result<Option<Value>> {
    let status = response.status().as_u16();
    let mime = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Error::new(Kind::Transport))?;
        if bytes.len() + chunk.len() > 1_048_576 {
            return Err(Error::new(Kind::Protocol));
        }
        bytes.extend_from_slice(&chunk);
    }
    if !(200..300).contains(&status) {
        // Error bodies are a contract too. A proxy HTML body, truncated JSON or
        // extra/missing fields must never turn an ambiguous commit into refusal.
        let code = error_code(&mime, &bytes)?;
        return Err(Error::http(status, code));
    }
    if status == 204 {
        return if allow_empty && bytes.is_empty() {
            Ok(None)
        } else {
            Err(Error::new(Kind::Protocol))
        };
    }
    if !matches!(
        mime.as_str(),
        "application/json" | "application/problem+json"
    ) {
        return Err(Error::new(Kind::Protocol));
    }
    let value = strict_json::parse(&bytes, 1_048_576)?;
    if !value.is_object() {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(Some(value))
}
fn error_code(mime: &str, bytes: &[u8]) -> Result<String> {
    if !matches!(mime, "application/json" | "application/problem+json") {
        return Err(Error::new(Kind::Protocol));
    }
    let value = strict_json::parse(bytes, 1_048_576)?;
    let object = value
        .as_object()
        .filter(|object| object.len() == 2)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let code = object
        .get("code")
        .and_then(Value::as_str)
        .filter(|code| {
            !code.is_empty()
                && code.len() <= 64
                && code.as_bytes()[0].is_ascii_lowercase()
                && code
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    object
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| {
            !message.is_empty() && message.len() <= 512 && !message.chars().any(char::is_control)
        })
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    // The server message is validated but deliberately never retained or logged.
    Ok(code.to_owned())
}
pub fn required(value: Option<Value>) -> Result<Value> {
    value.ok_or_else(|| Error::new(Kind::Protocol))
}
pub fn typed<T: Validate>(value: Option<Value>) -> Result<T> {
    T::decode(required(value)?).map_err(Into::into)
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        journal::Journal,
        test_http::{Peer, Reply},
    };
    fn journal() -> (tempfile::TempDir, Journal, Uuid) {
        let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Journal::open(dir.path().join("journal.json")).unwrap();
        let campaign = Uuid::new_v4();
        journal.begin(campaign, None, &"a".repeat(64)).unwrap();
        (dir, journal, campaign)
    }
    fn success() -> Value {
        json!({"server_time":"2026-10-25T00:00:00Z","protocol_version":1,"agent_status":"online"})
    }
    fn policy<'a>(
        journal: &'a Journal,
        run: Uuid,
        receipt: &'a Value,
        attempts: u32,
    ) -> Mutation<'a> {
        Mutation {
            journal,
            run,
            operation: "agent.heartbeat",
            receipt,
            attempts,
            backoff: 0.0,
            max_backoff: 0.0,
            guard: None,
            response_binding: None,
        }
    }
    #[tokio::test]
    async fn preflight_rejection_keeps_safe_classification_and_excludes_server_text() {
        for (reply, definite) in [
            (
                Reply::Json(
                    409,
                    json!({"code":"conflict","message":"PRIVATE_BODY https://private.invalid/?token=fixture"}),
                ),
                true,
            ),
            (
                Reply::Json(
                    409,
                    json!({"code":"private_token_fixture_value","message":"PRIVATE_BODY"}),
                ),
                false,
            ),
            (
                Reply::Raw(
                    409,
                    "application/json",
                    b"{\"code\":\"conflict\",\"message\":\"PRIVATE_BODY\",\"message\":\"repeated\"}",
                ),
                false,
            ),
            (
                Reply::Raw(502, "text/html", b"<html>PRIVATE_BODY</html>"),
                false,
            ),
        ] {
            let (_directory, journal, campaign) = journal();
            let job = crate::test_http::claim(campaign);
            journal
                .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
                .unwrap();
            let body = json!({"fixture":true});
            let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
            let mut mutation = policy(&journal, job.run_id, &body, 1);
            mutation.operation = "asset.preflight";
            let error = peer
                .client
                .mutation(
                    &mutation,
                    &format!("/api/v1/jobs/{}/assets/preflight", job.job_id),
                    &body,
                    false,
                    required,
                )
                .await
                .unwrap_err();
            assert_eq!(error.definite(), definite);
            if definite {
                assert_eq!(error.kind, Kind::Conflict);
                assert_eq!(error.status, Some(409));
                assert_eq!(error.code.as_deref(), Some("conflict"));
                assert!(error.diagnostic().starts_with(
                    "Server rejected asset.preflight (HTTP 409, conflict)."
                ));
            } else {
                assert_eq!(error.kind, Kind::Protocol);
                assert_eq!(error.status, None);
                assert_eq!(error.code, None);
                assert!(error.diagnostic().starts_with(
                    "asset.preflight failed while validating the API response."
                ));
            }
            for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
                assert!(!diagnostic.contains("PRIVATE_BODY"));
                assert!(!diagnostic.contains("private_token"));
                assert!(!diagnostic.contains("https://"));
            }
            assert_eq!(journal.state().unwrap().records.len(), usize::from(!definite));
            assert_eq!(peer.finish().await.len(), 1);
        }
    }

    #[tokio::test]
    async fn malformed_acknowledgement_is_distinct_from_a_server_rejection() {
        let (_directory, journal, run) = journal();
        let body = json!({"fixture":true});
        let peer = Peer::start(
            vec![Reply::Json(200, json!({"PRIVATE_BODY":true}))],
            Uuid::new_v4(),
        )
        .await;
        let result: Result<muselens_core::contracts::agents::AgentHeartbeatResponse> = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 1),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                typed,
            )
            .await;
        let error = result.err().unwrap();
        assert_eq!(error.kind, Kind::Protocol);
        assert_eq!(error.status, None);
        assert!(!error.definite());
        assert!(
            error
                .diagnostic()
                .starts_with("agent.heartbeat failed while validating the server acknowledgement.")
        );
        assert!(!error.diagnostic().contains("PRIVATE_BODY"));
        assert_eq!(journal.state().unwrap().records.len(), 1);
        assert_eq!(peer.finish().await.len(), 1);
    }

    #[tokio::test]
    async fn post_seal_dispatch_requires_the_exact_wire_envelope_before_receipt_or_network() {
        use std::{
            os::unix::fs::PermissionsExt,
            sync::atomic::{AtomicUsize, Ordering},
        };
        use tokio::io::AsyncWriteExt;
        for case in 0..10 {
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
            let original = journal.state().unwrap();
            let mut body = crate::lease::lease_body(&job);
            body["slides"] = json!([{"slide_index":1,"stable_key":"instagram:ExpectedPost:0001","kind":"photo"}]);
            let mut receipt =
                crate::journal::envelope(job.job_id, Some("ExpectedPost"), None, &body).unwrap();
            let mut path = format!("/api/v1/jobs/{}/posts/ExpectedPost/seal", job.job_id);
            match case {
                0 => path = format!("/api/v1/jobs/{}/posts/AnotherPost/seal", job.job_id),
                1 => body["run_id"] = json!(Uuid::new_v4()),
                2 => body["slides"] = json!([]),
                3 => receipt["shortcode"] = json!("AnotherPost"),
                8 => body["job_id"] = json!(job.job_id),
                9 => body["shortcode"] = json!("ExpectedPost"),
                _ => {}
            }
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = ApiClient::loopback(listener.local_addr().unwrap(), Uuid::new_v4());
            let dispatched = Arc::new(AtomicUsize::new(0));
            let observed = dispatched.clone();
            let peer = tokio::spawn(async move {
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    observed.fetch_add(1, Ordering::SeqCst);
                    let response =
                        b"{\"post_id\":91,\"shortcode\":\"ExpectedPost\",\"expected_assets\":1}";
                    let header = format!(
                        "HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        response.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(response).await;
                }
            });
            let mut policy = Mutation {
                journal: &journal,
                run: job.run_id,
                operation: if case == 6 {
                    "post.resume"
                } else {
                    "post.seal"
                },
                receipt: &receipt,
                attempts: 1,
                backoff: 0.0,
                max_backoff: 0.0,
                guard: None,
                response_binding: None,
            };
            if case != 5 {
                policy = policy.expect_post_seal(PostSealExpectation {
                    post_id: 91,
                    shortcode: "ExpectedPost".into(),
                    expected_assets: 1,
                });
            }
            let error = if case == 7 {
                let payload = Arc::new(b"fixture original".to_vec());
                let identity = crate::media::hash_bytes(&payload).unwrap();
                client
                    .upload(
                        &policy,
                        Uuid::new_v4(),
                        &job,
                        payload,
                        "image/jpeg",
                        &identity,
                    )
                    .await
                    .unwrap_err()
            } else {
                client
                    .mutation(
                        &policy,
                        &path,
                        &body,
                        case == 4,
                        typed::<muselens_core::contracts::discovery::PostSealResponse>,
                    )
                    .await
                    .err()
                    .unwrap()
            };
            peer.abort();
            let _ = peer.await;
            assert_eq!(error.kind, Kind::Protocol);
            assert_eq!(dispatched.load(Ordering::SeqCst), 0);
            assert!(journal.state().unwrap() == original);
        }
    }
    #[tokio::test]
    async fn ambiguous_retry_uses_same_uuid_and_body() {
        let (_dir, journal, run) = journal();
        let peer = Peer::start(
            vec![Reply::Disconnect, Reply::Json(200, success())],
            Uuid::new_v4(),
        )
        .await;
        let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
        let result: muselens_core::contracts::agents::AgentHeartbeatResponse = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 2),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                typed,
            )
            .await
            .unwrap();
        assert_eq!(result.protocol_version, 1);
        assert!(journal.state().unwrap().records.is_empty());
        let records = peer.finish().await;
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].idempotency, records[1].idempotency);
        assert!(records[0].body == records[1].body);
        assert!(
            records
                .iter()
                .all(|r| r.authenticated && r.path.ends_with("/heartbeat"))
        );
    }
    #[tokio::test]
    async fn exhausted_ambiguity_retains_metadata_for_readonly_reconciliation() {
        let (_dir, journal, run) = journal();
        let peer = Peer::start(vec![Reply::Disconnect], Uuid::new_v4()).await;
        let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
        let error = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 1),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                required,
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Transport);
        peer.finish().await;
        let record = journal.state().unwrap().records.remove(0);
        let peer=Peer::start(vec![Reply::Json(200,json!({"found":false,"request_id":record.request_id,"operation":record.operation,"request_sha256":record.request_sha256,"response_body":null,"response_status":null}))],Uuid::new_v4()).await;
        let reconciled = peer.client.reconcile(&record).await.unwrap();
        assert!(!reconciled.found);
        let requests = peer.finish().await;
        assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
        assert!(requests[0].idempotency.is_none());
        assert_eq!(journal.state().unwrap().records.len(), 1);
    }
    #[tokio::test]
    async fn malformed_success_keeps_receipt_but_definite_rejection_closes_it() {
        let (_dir, journal, run) = journal();
        let peer = Peer::start(
            vec![
                Reply::Json(200, json!({"unexpected":true})),
                Reply::Json(
                    409,
                    json!({"code":"browser_busy","message":"Browser is busy."}),
                ),
            ],
            Uuid::new_v4(),
        )
        .await;
        let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
        let failed: Result<muselens_core::contracts::agents::AgentHeartbeatResponse> = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 1),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                typed,
            )
            .await;
        assert!(failed.is_err());
        assert_eq!(journal.state().unwrap().records.len(), 1);
        let failed = peer
            .client
            .mutation(
                &policy(&journal, run, &body, 1),
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                required,
            )
            .await
            .unwrap_err();
        assert_eq!(failed.kind, Kind::Busy);
        assert!(journal.state().unwrap().records.is_empty());
        peer.finish().await;
    }
    #[tokio::test]
    async fn server_and_proxy_errors_preserve_committed_mutation_reconciliation() {
        use crate::error::RateLimitSource;
        for (reply, expected_kind) in [
            (
                Reply::Json(
                    503,
                    json!({"code":"service_unavailable","message":"Temporarily unavailable."}),
                ),
                None,
            ),
            (
                Reply::Json(429, json!({"code":"rate_limited","message":"Try later."})),
                Some(Kind::Service),
            ),
            (
                Reply::Raw(429, "text/html", b"<html>rate limit</html>"),
                Some(Kind::Protocol),
            ),
            (Reply::Raw(502, "text/html", b"<html>proxy error</html>"), None),
            (
                Reply::Raw(409, "application/json", b"{\"code\":\"conflict\"}"),
                None,
            ),
            (
                Reply::Raw(
                    500,
                    "application/json",
                    b"{\"code\":\"internal_error\",\"message\":\"Failed.\",\"message\":\"Repeated.\"}",
                ),
                None,
            ),
        ] {
            let (_directory, journal, run) = journal();
            let body = json!({"app_version":"fixture","protocol_version":1,"capabilities":{}});
            let peer = Peer::start(vec![reply], Uuid::new_v4()).await;
            let error = peer
                .client
                .mutation(
                    &policy(&journal, run, &body, 1),
                    "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                    &body,
                    false,
                    required,
                )
                .await
                .unwrap_err();
            assert!(!error.definite());
            assert_eq!(
                error.rate_limit_source(),
                expected_kind.map(|_| RateLimitSource::Server)
            );
            if let Some(kind) = expected_kind {
                assert_eq!(error.kind, kind);
            }
            let requests = peer.finish().await;
            let record = journal.state().unwrap().records.remove(0);
            assert_eq!(
                requests[0].idempotency.as_deref(),
                Some(record.request_id.to_string()).as_deref()
            );
            // The owned peer models a committed mutation followed by a proxy or
            // server error. The next exchange is a lookup, never a fresh write.
            let peer = Peer::start(vec![Reply::Json(200,json!({
                "found":true,"request_id":record.request_id,"operation":record.operation,
                "request_sha256":record.request_sha256,"response_body":success(),"response_status":200
            }))],Uuid::new_v4()).await;
            let reconciled = peer.client.reconcile(&record).await.unwrap();
            assert!(reconciled.found);
            assert_eq!(reconciled.response_body, Some(success()));
            let requests = peer.finish().await;
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].path, "/api/v1/idempotency/reconcile");
            assert!(requests[0].idempotency.is_none());
            assert_eq!(journal.state().unwrap().records.len(), 1);
        }
    }
    #[tokio::test]
    async fn upload_acknowledgement_binds_each_hash_before_clearing_receipt() {
        for field in ["sha256", "sha512", "blake3"] {
            let (_directory, journal, campaign) = journal();
            let claim = crate::test_http::claim(campaign);
            journal
                .checkpoint(
                    campaign,
                    claim.job_id,
                    claim.run_id,
                    claim.lease_expires_at.utc(),
                )
                .unwrap();
            let upload = Uuid::new_v4();
            let payload = Arc::new(b"unchanged fixture bytes".to_vec());
            let identity = crate::media::hash_bytes(&payload).unwrap();
            let response = json!({
                "upload_id": upload, "byte_size": payload.len(), "state": "staged",
                "sha256": identity.sha256, "sha512": identity.sha512, "blake3": identity.blake3
            });
            let mut wrong = response.clone();
            wrong[field] = json!("0".repeat(if field == "sha512" { 128 } else { 64 }));
            let peer = Peer::start(
                vec![Reply::Json(200, wrong), Reply::Json(200, response)],
                Uuid::new_v4(),
            )
            .await;
            let receipt =
                json!({"job_id": claim.job_id, "upload_id": upload, "sha256": identity.sha256});
            let mutation = Mutation {
                journal: &journal,
                run: claim.run_id,
                operation: "upload.content",
                receipt: &receipt,
                attempts: 1,
                backoff: 0.0,
                max_backoff: 0.0,
                guard: None,
                response_binding: None,
            };
            let failed = peer
                .client
                .upload(
                    &mutation,
                    upload,
                    &claim,
                    payload.clone(),
                    "image/jpeg",
                    &identity,
                )
                .await
                .unwrap_err();
            assert_eq!(failed.kind, Kind::Protocol);
            assert_eq!(journal.state().unwrap().records.len(), 1);
            peer.client
                .upload(&mutation, upload, &claim, payload, "image/jpeg", &identity)
                .await
                .unwrap();
            assert!(journal.state().unwrap().records.is_empty());
            let requests = peer.finish().await;
            assert_eq!(requests.len(), 2);
            assert_eq!(requests[0].idempotency, requests[1].idempotency);
        }
    }
    #[test]
    fn error_contract_requires_exact_bounded_safe_shape() {
        for bytes in [
            b"{\"code\":\"conflict\"}".as_slice(),
            b"{\"code\":\"conflict\",\"message\":2}",
            b"{\"code\":\"conflict\",\"message\":\"\"}",
            b"{\"code\":\"conflict\",\"message\":\"a\\nb\"}",
            b"{\"code\":\"conflict\",\"message\":\"Rejected.\",\"extra\":true}",
            b"{\"code\":\"Conflict\",\"message\":\"Rejected.\"}",
        ] {
            assert!(error_code("application/json", bytes).is_err());
        }
        let oversized = json!({"code":"conflict","message":"x".repeat(513)});
        assert!(error_code("application/json", &serde_json::to_vec(&oversized).unwrap()).is_err());
        assert_eq!(
            error_code(
                "application/problem+json",
                b"{\"code\":\"conflict\",\"message\":\"Rejected.\"}"
            )
            .unwrap(),
            "conflict"
        );
    }
}
#[cfg(all(test, unix))]
mod boundary_tests {
    use super::*;
    use crate::{
        journal::Journal,
        lease::Cancellation,
        test_http::{Peer, Reply},
    };
    #[test]
    fn exact_route_boundaries_reject_normalization_and_extra_lookup_exemptions() {
        for path in [
            "/api/v1/jobs/../claim",
            "/api/v1/jobs//claim",
            "/api/v1/jobs\\claim",
            "/api/v1/jobs/%2e/claim",
            "/api/v1/jobs/claim#secret",
            "/api/v1/agents/no/profiles?limit=001",
            "/api/v1/agents/00000000-0000-4000-8000-000000000001/profiles?limit=1&limit=2",
        ] {
            assert!(validate_path(path).is_err());
        }
        assert!(read_only_worklist(
            "/api/v1/jobs/00000000-0000-4000-8000-000000000001/worklist"
        ));
        assert!(!read_only_worklist("/api/v1/agents/not-a-job/worklist"));
    }
    #[tokio::test]
    async fn cancellation_during_retry_backoff_prevents_second_exchange() {
        let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Journal::open(dir.path().join("journal.json")).unwrap();
        let run = Uuid::new_v4();
        journal.begin(run, None, &"a".repeat(64)).unwrap();
        let peer = Peer::start(
            vec![Reply::Json(
                503,
                json!({"code":"service_unavailable","message":"Temporarily unavailable."}),
            )],
            Uuid::new_v4(),
        )
        .await;
        let cancel = Cancellation::default();
        let stop = cancel.clone();
        let trigger = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            stop.cancel();
        });
        let body = json!({"fixture":true});
        let policy = Mutation {
            journal: &journal,
            run,
            operation: "agent.heartbeat",
            receipt: &body,
            attempts: 2,
            backoff: 1.0,
            max_backoff: 1.0,
            guard: None,
            response_binding: None,
        }
        .fenced(&cancel);
        let start = std::time::Instant::now();
        let error = peer
            .client
            .mutation(
                &policy,
                "/api/v1/agents/00000000-0000-4000-8000-000000000001/heartbeat",
                &body,
                false,
                required,
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Stopped);
        assert!(start.elapsed() < Duration::from_millis(500));
        trigger.await.unwrap();
        assert_eq!(peer.finish().await.len(), 1);
        assert_eq!(journal.state().unwrap().records.len(), 1);
    }
    #[tokio::test]
    async fn retry_bounds_are_validated_before_journal_or_network() {
        let dir = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Journal::open(dir.path().join("journal.json")).unwrap();
        let run = Uuid::new_v4();
        journal.begin(run, None, &"a".repeat(64)).unwrap();
        let body = json!({});
        for (backoff, max_backoff, attempts) in [
            (f64::NAN, 1.0, 1),
            (1.0, f64::INFINITY, 1),
            (1.0, 0.0, 1),
            (0.0, 0.0, 0),
        ] {
            let policy = Mutation {
                journal: &journal,
                run,
                operation: "job.claim",
                receipt: &body,
                attempts,
                backoff,
                max_backoff,
                guard: None,
                response_binding: None,
            };
            assert!(
                ApiClient::enrollment("http://192.168.0.10:8081")
                    .unwrap()
                    .mutation(&policy, "/api/v1/jobs/claim", &body, true, required)
                    .await
                    .is_err()
            );
            assert!(journal.state().unwrap().records.is_empty());
        }
    }
}
