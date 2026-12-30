//! Test-only owned loopback HTTP peer; it has no production endpoint configuration.
use crate::server::api::ApiClient;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, copy_bidirectional},
    net::TcpListener,
    task::JoinHandle,
};
use uuid::Uuid;
pub fn claim(campaign: Uuid) -> muselens_core::contracts::jobs::ClaimResponse {
    use muselens_core::contracts::Validate;
    let configuration = muselens_core::setup::configuration::default_configuration()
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
        "execution_contract": "client_analysis_v1",
        "ownership_skip_contract": 1, "post_skip_contract": 2, "open_list_contract": 1,
        "covered_posts": [], "known_posts": [],
    }))
    .unwrap()
}
/// Whether the server would take what is said of a list or of a post. A fixture that takes
/// anything hides an app that asks for what no server gives.
fn fits(asked: &Observation) -> bool {
    use muselens_core::contracts::{
        Validate,
        discovery::{DiscoveryRequest, PostDeferRequest, PostSkipRequest},
    };
    let body = asked.body.clone();
    let route = asked.path.strip_prefix("/api/v1/jobs/").unwrap_or_default();
    match route.rsplit('/').next() {
        Some("discoveries") => DiscoveryRequest::decode(body).is_ok(),
        Some("skip") => PostSkipRequest::decode(body).is_ok(),
        Some("defer") => PostDeferRequest::decode(body).is_ok(),
        _ => true,
    }
}
/// A new key of a server that encrypts, and its hash.
pub fn encryption() -> (tokio_rustls::TlsAcceptor, [u8; 32]) {
    use rcgen::PublicKeyData as _;
    use sha2::Digest as _;
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let envelope = rcgen::CertificateParams::default()
        .self_signed(&key)
        .unwrap();
    let secret = rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![envelope.der().clone()], secret.into())
    .unwrap();
    let hash = sha2::Sha256::digest(key.subject_public_key_info()).into();
    (tokio_rustls::TlsAcceptor::from(Arc::new(config)), hash)
}
/// Stands in front of a peer and encrypts, as the door of the server does.
pub struct Door {
    pub origin: String,
    /// None: a server from before.
    keys: Arc<Mutex<Option<tokio_rustls::TlsAcceptor>>>,
}
impl Door {
    pub async fn before(peer: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = Self {
            origin: format!("http://{}", listener.local_addr().unwrap()),
            keys: Arc::default(),
        };
        let inside = peer.trim_start_matches("http://").to_owned();
        let keys = door.keys.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (keys, inside) = (keys.lock().unwrap().clone(), inside.clone());
                tokio::spawn(async move {
                    let mut inside = tokio::net::TcpStream::connect(inside).await.ok()?;
                    let mut stream = stream;
                    let copied = match keys {
                        Some(keys) => {
                            let mut stream = keys.accept(stream).await.ok()?;
                            copy_bidirectional(&mut stream, &mut inside).await
                        }
                        None => copy_bidirectional(&mut stream, &mut inside).await,
                    };
                    copied.ok()
                });
            }
        });
        door
    }
    /// From now on it has another key.
    pub fn new_key(&self) -> [u8; 32] {
        let (keys, hash) = encryption();
        *self.keys.lock().unwrap() = Some(keys);
        hash
    }
    pub fn goes_back(&self) {
        *self.keys.lock().unwrap() = None;
    }
}
pub enum Reply {
    Json(u16, Value),
    Raw(u16, &'static str, &'static [u8]),
    /// As the server refuses: with a general code, and beside it why and what to do.
    Refused(u16, muselens_core::base::refusals::Refusal),
    /// A part of a file, with its place in the whole.
    Part(&'static str, &'static [u8]),
    /// A photo of the archive, with the hash of what should arrive.
    Photo(String, Vec<u8>),
    Disconnect,
}
pub struct Observation {
    pub method: String,
    pub path: String,
    pub idempotency: Option<String>,
    pub body: Value,
    pub headers: std::collections::BTreeMap<String, String>,
    pub authenticated: bool,
    pub profile_folders_requested: bool,
}
pub struct Peer {
    pub client: ApiClient,
    pub origin: String,
    pub observed: Arc<Mutex<Vec<Observation>>>,
    /// How many heartbeats of a job came after the first one of an ordered server.
    pub later_beats: Arc<AtomicUsize>,
    task: JoinHandle<()>,
    endless: bool,
}
impl Peer {
    /// A server with one reply for each request, in this order. A lease beats every 15 seconds,
    /// so how often it does depends on how busy the computer is: the first beat takes its place
    /// in the order, and the later ones get the same reply beside it and are not recorded.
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
        let address = listener.local_addr().unwrap();
        let client = ApiClient::loopback(address, agent);
        let observed = Arc::new(Mutex::new(Vec::new()));
        let records = observed.clone();
        let later_beats = Arc::new(AtomicUsize::new(0));
        let counted = later_beats.clone();
        let task = tokio::spawn(async move {
            let mut beat = None;
            let mut answered = 0;
            while answered < requests {
                // Longer than any test lets its clock jump.
                let (stream, _) = tokio::time::timeout(Duration::from_secs(120), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut begins = [0];
                if stream
                    .peek(&mut begins)
                    .await
                    .is_ok_and(|_| begins[0] == 0x16)
                {
                    // It does not encrypt, and says so as a server from before does.
                    let mut stream = stream;
                    let _ = stream.read(&mut [0; 4096]).await;
                    let refused = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(refused).await;
                    continue;
                }
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).await.unwrap();
                if first.is_empty() {
                    // Given up before it asked anything.
                    continue;
                }
                let mut words = first.split_whitespace().map(str::to_owned);
                let method = words.next().unwrap();
                let path = words.next().unwrap();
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
                        "authorization" => authenticated = value.starts_with(" Bearer iga"),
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
                    method,
                    path,
                    idempotency,
                    body,
                    headers,
                    authenticated,
                    profile_folders_requested,
                };
                let beats = requests != usize::MAX
                    && observation.path.starts_with("/api/v1/jobs/")
                    && observation.path.ends_with("/heartbeat");
                let reply = match &beat {
                    Some(body) if beats => {
                        counted.fetch_add(1, Ordering::SeqCst);
                        Reply::Json(200, Value::clone(body))
                    }
                    _ => {
                        answered += 1;
                        let mut reply = reply(&observation);
                        if !fits(&observation) {
                            let refused = muselens_core::base::refusals::Refusal::RequestInvalid;
                            reply = Reply::Refused(422, refused);
                        }
                        if let (true, Reply::Json(200, body)) = (beats, &reply) {
                            beat = Some(body.clone());
                        }
                        records.lock().unwrap().push(observation);
                        reply
                    }
                };
                let date = crate::waiting::wake::testing::told()
                    .map(|now| format!("Date: {}\r\n", now.format("%a, %d %b %Y %H:%M:%S GMT")))
                    .unwrap_or_default();
                let place = match &reply {
                    Reply::Part(place, _) => format!("Content-Range: {place}\r\n"),
                    Reply::Photo(sha256, _) => format!("X-Content-SHA256: {sha256}\r\n"),
                    Reply::Refused(_, why) => format!(
                        "X-MuseLens-Reason: {}\r\nX-MuseLens-Answer: {}\r\n",
                        why.as_str(),
                        why.answer().as_str()
                    ),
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
                    Reply::Refused(status, why) => Some((
                        status,
                        "application/json",
                        serde_json::to_vec(
                            &serde_json::json!({"code":why.code(),"message":"Fixture refusal."}),
                        )
                        .unwrap(),
                    )),
                    Reply::Photo(_, body) => Some((200, "application/octet-stream", body)),
                    Reply::Part(_, body) => Some((206, "application/octet-stream", body.to_vec())),
                };
                if let Some((status, mime, bytes)) = response {
                    let headers = format!(
                        "HTTP/1.1 {status} Fixture\r\nContent-Type: {mime}\r\n{place}{date}Content-Length: {}\r\nConnection: close\r\n\r\n",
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
            origin: format!("http://{address}"),
            observed,
            later_beats,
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

#[tokio::test]
async fn a_later_beat_of_a_lease_takes_no_reply_of_another_request() {
    let json = |name: &str| Reply::Json(200, serde_json::json!({ "is": name }));
    let peer = Peer::start(vec![json("beat"), json("other"), json("last")], Uuid::nil()).await;
    let beat = format!("/api/v1/jobs/{}/heartbeat", Uuid::nil());
    for (path, is) in [
        (beat.as_str(), "beat"),
        (&beat, "beat"),
        ("/api/v1/other", "other"),
        (&beat, "beat"),
        ("/api/v1/last", "last"),
    ] {
        let body = serde_json::json!({});
        let answer = peer
            .client
            .request(
                reqwest::Method::POST,
                path,
                Some(&body),
                Some(Uuid::new_v4()),
                false,
            )
            .await
            .unwrap();
        assert_eq!(answer.unwrap()["is"], is);
    }
    assert_eq!(peer.later_beats.load(Ordering::SeqCst), 2);
    assert_eq!(peer.finish().await.len(), 3);
}
