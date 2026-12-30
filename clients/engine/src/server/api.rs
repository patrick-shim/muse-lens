//! Authenticated contract HTTP. No redirects, proxy discovery or hidden mutation retry.
mod fetching;
mod mutation;
mod upload;
mod way;
mod wire;
use crate::{
    app::bootstrap::{self, Bootstrap},
    base::{
        error::{ApiStage, Error, Kind, Result},
        strict_json,
    },
    records::journal::{Journal, PostSealExpectation, ReceiptBinding, Record},
    waiting::wake,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use muselens_core::{
    base::contract::{self, Contract},
    computers::server_identity::ServerKeyHash,
    contracts::{Validate, computers::NumberOffers},
};
pub use mutation::*;
use reqwest::{Client, Method, RequestBuilder, header};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;
use way::Way;
use wire::*;
pub use wire::{required, typed};

/// Each request carries a number: a change its key, so that all its tries have the same. The
/// server writes it down with what became of the request, and a failure here tells it, so both
/// logs can be laid side by side.
const REQUEST: &str = "X-Request-Id";

/// Where every server tells its version to anyone, whatever contract it speaks.
pub(crate) const PROBE: &str = "/healthz";

/// Somebody waits at the screen for the answer of a server.
const REACH: Duration = Duration::from_secs(6);

#[derive(Clone)]
pub struct ApiClient {
    way: Arc<Way>,
    trace: Option<Arc<crate::app::pipe::NativePipe>>,
    pub agent_id: Option<Uuid>,
    token: Option<String>,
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
        Ok(muselens_core::base::security::derive_login_name(
            token.as_bytes(),
            login,
        ))
    }
    pub async fn enrollment(server: &str) -> Result<Self> {
        let new = Self::new(server, None, None)?;
        new.way.encrypts().await?;
        Ok(new)
    }
    /// A computer that asks to be connected, with the key that it will have then. `key`: that of
    /// the server, if the request was made with encryption.
    pub fn asking(server: &str, credential: &str, key: Option<ServerKeyHash>) -> Result<Self> {
        Ok(Self {
            way: Arc::new(Way::asking(server, key)?),
            ..Self::new(server, None, Some(credential.to_owned()))?
        })
    }
    /// The number that a server picked for a computer that is about to ask, and its key.
    pub async fn offered(server: &str) -> Result<Option<(NumberOffers, ServerKeyHash)>> {
        Way::new(server, None)?.offered().await
    }
    /// Where a window opens the screens of the server, and the key that has to answer there.
    pub(crate) async fn screens(&self) -> Result<(&str, Option<ServerKeyHash>)> {
        self.way.screens().await
    }
    /// Whether anybody answers at an address that was just typed, and soon.
    pub async fn answers(server: &str) -> Result<()> {
        let asked = Self::new(server, None, None)?;
        let request = asked.way.request(Method::GET, PROBE).await?;
        request
            .timeout(REACH)
            .send()
            .await
            .map(drop)
            .map_err(|_| Error::new(Kind::Transport).at_stage(ApiStage::Transport))
    }
    fn new(server: &str, agent_id: Option<Uuid>, token: Option<String>) -> Result<Self> {
        let known = agent_id.zip(token.clone());
        Ok(Self {
            way: Arc::new(Way::new(server, known)?),
            trace: None,
            agent_id,
            token,
        })
    }
    pub fn with_trace(mut self, pipe: Arc<crate::app::pipe::NativePipe>) -> Self {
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
    /// Of no computer, so nothing that needs one goes out.
    #[cfg(test)]
    pub(crate) fn nobody(server: &str) -> Result<Self> {
        Self::new(server, None, None)
    }
    #[cfg(test)]
    pub(crate) fn loopback(address: std::net::SocketAddr, agent: Uuid) -> Self {
        assert!(address.ip().is_loopback());
        let server = format!("http://{address}");
        let key = format!("iga1.{agent}.{}", "f".repeat(48));
        Self {
            // The peer of a test does not encrypt, and counts who comes.
            way: Arc::new(Way::new(&server, None).unwrap()),
            ..Self::new(&server, Some(agent), Some(key)).unwrap()
        }
    }
    /// The one place that says which computer asks. A server that wants another proof, such as
    /// a signature, gets it here.
    fn signed(&self, request: RequestBuilder) -> Result<RequestBuilder> {
        let Some(token) = &self.token else {
            return Err(Error::new(Kind::Authentication));
        };
        let request = request
            .header(contract::HEADER, Contract::CLIENT.number)
            .header(contract::VERSION, muselens_core::CLIENT_VERSION);
        let request = match self.agent_id {
            Some(agent) => request.header("X-Agent-ID", agent.to_string()),
            None => request,
        };
        Ok(request.bearer_auth(token))
    }
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<Uuid>,
        allow_empty: bool,
    ) -> Result<Option<Value>> {
        let (_, value) = self.exchange(method, path, body, key, allow_empty).await?;
        Ok(value)
    }
    /// The answer, and the number under which the server wrote the request down.
    async fn exchange(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<Uuid>,
        allow_empty: bool,
    ) -> Result<(Uuid, Option<Value>)> {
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
        let number = key.unwrap_or_else(Uuid::new_v4);
        let operation = trace_operation(path, body);
        let begun = self.way.request(method, path).await;
        let mut request = begun
            .map_err(|error| {
                let facts = json!({"operation":operation,"phase":"request","kind":"processing","outcome":"failed"});
                self.trace("fail", json!({}), facts, None);
                error.of_request(number)
            })?
            .header(header::ACCEPT, "application/json")
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "muselens-native-client/1");
        // Only a computer that asks to be connected has no key yet.
        if self.token.is_some() {
            request = self.signed(request)?;
            if profile_catalog && profile_catalog_agent(path) == self.agent_id {
                request = request.header("X-MuseLens-Profile-Folders", "1");
            }
        }
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key.to_string());
        }
        if let Some(body) = body {
            let encoded = muselens_core::base::canonical::to_string(body)?;
            if encoded.len() > 1_048_576 {
                return Err(Error::new(Kind::Protocol));
            }
            request = request
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .body(encoded);
        }
        request = request.header(REQUEST, number.to_string());
        let context = key.map_or_else(|| json!({}), |key| json!({"mutation_id":key}));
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
                wake::answered(sent, told_at(&response));
                response
            }
            Err(_) => {
                self.way.lost().await;
                self.trace("fail",context,json!({"operation":operation,"phase":"response","kind":"processing","outcome":"failed"}),Some(started.elapsed()));
                return Err(Error::new(Kind::Transport)
                    .at_stage(ApiStage::Transport)
                    .of_request(number));
            }
        };
        let status = response.status().as_u16();
        let result = decode_response(response, allow_empty)
            .await
            .map_err(|error| error.at_http_response(status).of_request(number));
        if let Err(error) = &result
            && error.is_unread()
        {
            self.trace_unread(error, operation, number);
            return Err(error.clone().at_operation(operation));
        }
        self.trace(if result.is_ok(){"end"}else{"fail"},context,json!({"operation":operation,"phase":"response","http_status":status,"outcome":if result.is_ok(){"ok"}else{"rejected"}}),Some(started.elapsed()));
        result.map(|value| (number, value))
    }
    pub async fn read<T: Validate>(&self, path: &str, body: Option<&Value>) -> Result<T> {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        self.ask(method, path, body, None, T::decode).await
    }
    /// One request and its answer, which `read` checks.
    pub async fn ask<T>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<Uuid>,
        read: impl FnOnce(Value) -> muselens_core::Result<T>,
    ) -> Result<T> {
        let operation = trace_operation(path, body);
        let (number, value) = self.exchange(method, path, body, key, false).await?;
        read(required(value)?).map_err(|error| {
            self.unread(error.into(), operation, number)
                .at_stage(ApiStage::Response)
                .at_operation(operation)
        })
    }
    /// The server answered well, and yet this app cannot use it. Without a line of its own the
    /// log would only show the good answer.
    fn unread(&self, error: Error, operation: &str, number: Uuid) -> Error {
        if error.is_unread() {
            self.trace_unread(&error, operation, number);
        }
        error.of_request(number)
    }
    fn trace_unread(&self, error: &Error, operation: &str, number: Uuid) {
        self.trace(
            "fail",
            json!({"mutation_id":number}),
            json!({"operation":operation,"phase":"response","outcome":"rejected","misfit":error.misfit()}),
            None,
        );
    }
    /// What the server says about new versions.
    pub(crate) async fn versions(&self) -> Result<muselens_core::contracts::updates::AppUpdates> {
        let read = muselens_core::contracts::read_answer;
        self.ask(reqwest::Method::GET, "/api/v1/updates", None, None, read)
            .await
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
#[cfg(all(test, unix))]
mod boundary_tests;
#[cfg(all(test, unix))]
mod tests;
