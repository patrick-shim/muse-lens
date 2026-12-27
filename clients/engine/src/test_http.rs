//! Test-only owned loopback HTTP peer; it has no production endpoint configuration.
use crate::api::ApiClient;
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};
use uuid::Uuid;
pub fn claim(campaign: Uuid) -> muselens_core::contracts::jobs::ClaimResponse {
    use muselens_core::contracts::Validate;
    let configuration = muselens_core::configuration::default_configuration()
        .unwrap()
        .agent_envelope(1, Some("webkit"))
        .unwrap();
    muselens_core::contracts::jobs::ClaimResponse::decode(serde_json::json!({
        "job_id": Uuid::new_v4(), "campaign_id": campaign, "run_id": Uuid::new_v4(),
        "lease_token": "fixture-only-lease-token-000000000001", "fence_generation": 1,
        "lease_expires_at": (chrono::Utc::now() + chrono::Duration::seconds(120))
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        "job_type": "sync", "browser": "webkit",
        "scope": {"version":1,"published_at_or_before":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros,true)},
        "profile": {"id": 1, "username": "fixture_profile", "folder": "fixture_profile"},
        "configuration": configuration,
        "head_sync": {"generation": 0, "bootstrap_status": "anchor_missing", "anchors": []},
        "execution_contract": "client_analysis_v1"
    }))
    .unwrap()
}
pub enum Reply {
    Json(u16, Value),
    Raw(u16, &'static str, &'static [u8]),
    /// A part of a file, with its place in the whole.
    Part(&'static str, &'static [u8]),
    /// A photo of the archive, with the hash of what should arrive.
    Photo(String, Vec<u8>),
    Disconnect,
}
pub struct Observation {
    pub path: String,
    pub idempotency: Option<String>,
    pub body: Value,
    pub headers: std::collections::BTreeMap<String, String>,
    pub authenticated: bool,
    pub profile_folders_requested: bool,
}
pub struct Peer {
    pub client: ApiClient,
    pub observed: Arc<Mutex<Vec<Observation>>>,
    task: JoinHandle<()>,
    endless: bool,
}
impl Peer {
    pub async fn start(replies: Vec<Reply>, agent: Uuid) -> Self {
        let requests = replies.len();
        let mut replies = replies.into_iter();
        Self::serve(requests, agent, move |_| replies.next().unwrap()).await
    }
    /// A server that decides each reply from the request, for as long as it is asked.
    pub async fn answering(
        agent: Uuid,
        reply: impl FnMut(&Observation) -> Reply + Send + 'static,
    ) -> Self {
        let mut peer = Self::serve(usize::MAX, agent, reply).await;
        peer.endless = true;
        peer
    }
    async fn serve(
        requests: usize,
        agent: Uuid,
        mut reply: impl FnMut(&Observation) -> Reply + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = ApiClient::loopback(listener.local_addr().unwrap(), agent);
        let observed = Arc::new(Mutex::new(Vec::new()));
        let records = observed.clone();
        let task = tokio::spawn(async move {
            for _ in 0..requests {
                // Longer than any test lets its clock jump.
                let (stream, _) = tokio::time::timeout(Duration::from_secs(120), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).await.unwrap();
                let path = first.split_whitespace().nth(1).unwrap().to_owned();
                let mut idempotency = None;
                let mut headers = std::collections::BTreeMap::new();
                let mut content_length = 0;
                let mut authenticated = false;
                let mut profile_folders_requested = false;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    assert!(line.len() < 16384);
                    if line == "\r\n" {
                        break;
                    }
                    let (name, value) = line.split_once(':').unwrap();
                    headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                    match name.to_ascii_lowercase().as_str() {
                        "idempotency-key" => idempotency = Some(value.trim().to_owned()),
                        "content-length" => content_length = value.trim().parse::<usize>().unwrap(),
                        "authorization" => authenticated = value.starts_with(" Bearer iga1."),
                        "x-muselens-profile-folders" => {
                            assert_eq!(value.trim(), "1");
                            assert!(!profile_folders_requested);
                            profile_folders_requested = true;
                        }
                        _ => {}
                    }
                }
                assert!(content_length <= 1_048_576);
                let mut bytes = vec![0; content_length];
                reader.read_exact(&mut bytes).await.unwrap();
                let body = if bytes.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
                };
                let observation = Observation {
                    path,
                    idempotency,
                    body,
                    headers,
                    authenticated,
                    profile_folders_requested,
                };
                let reply = reply(&observation);
                records.lock().unwrap().push(observation);
                let place = match &reply {
                    Reply::Part(place, _) => format!("Content-Range: {place}\r\n"),
                    Reply::Photo(sha256, _) => format!("X-Content-SHA256: {sha256}\r\n"),
                    _ => String::new(),
                };
                let response = match reply {
                    Reply::Disconnect => None,
                    Reply::Json(status, body) => Some((
                        status,
                        "application/json",
                        serde_json::to_vec(&body).unwrap(),
                    )),
                    Reply::Raw(status, mime, body) => Some((status, mime, body.to_vec())),
                    Reply::Photo(_, body) => Some((200, "application/octet-stream", body)),
                    Reply::Part(_, body) => Some((206, "application/octet-stream", body.to_vec())),
                };
                if let Some((status, mime, bytes)) = response {
                    let headers = format!(
                        "HTTP/1.1 {status} Fixture\r\nContent-Type: {mime}\r\n{place}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        bytes.len()
                    );
                    reader
                        .get_mut()
                        .write_all(headers.as_bytes())
                        .await
                        .unwrap();
                    reader.get_mut().write_all(&bytes).await.unwrap();
                }
            }
        });
        Self {
            client,
            observed,
            task,
            endless: false,
        }
    }
    /// What arrived, also when fewer requests came than answers were prepared.
    pub fn seen(self) -> Vec<Observation> {
        self.task.abort();
        std::mem::take(&mut *self.observed.lock().unwrap())
    }
    pub async fn finish(self) -> Vec<Observation> {
        if self.endless && !self.task.is_finished() {
            self.task.abort();
        } else {
            self.task.await.unwrap();
        }
        let mut records = self.observed.lock().unwrap();
        std::mem::take(&mut *records)
    }
}
