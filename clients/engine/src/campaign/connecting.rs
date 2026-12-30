//! Connecting this computer by the address of the server alone. The app shows a number, the
//! owner compares it with the one on the server and accepts, and this program asks until then.
use super::{
    enrollment::{connected, keep, still_known},
    *,
};
use muselens_core::{
    base::{limits::CONNECTION_REQUEST_LIFETIME, security::random_bytes},
    computers::{
        connecting::{ConnectionKey, parse_credential, six_digits},
        numbers::{Numbers, sealed},
        server_identity::{ServerKeyHash, hash_of},
    },
    contracts::computers::{ConnectionAsk, ConnectionReply, ConnectionState, NumberSaid},
};

const AGAIN: Duration = Duration::from_secs(2);
/// The server ends a request by its own clock. This only ends the asking when no server
/// answers any more.
const LONGEST: Duration = CONNECTION_REQUEST_LIFETIME.saturating_add(Duration::from_secs(60));
const REQUEST: &str = "connection-request.json";
/// `iga2.{request}.{key}`, protected like the key of a connected computer.
const KEY: &str = "connection-request.token";
/// The app puts it there when its owner gives up, before it ends this program. Without it the
/// app is only closed, and goes on with the request later.
const GIVEN_UP: &str = "connection-request.stopped";
/// The server ends a request that it does not hear of any more by itself.
const FAREWELL: Duration = Duration::from_secs(4);
const PATH: &str = "/api/v1/connections";

/// What this computer asked. It stays until the owner answered, so an app that was closed
/// meanwhile goes on with the same request.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    version: u8,
    server: String,
    body: ConnectionAsk,
    #[serde(default)]
    way: Asking,
}
/// How it goes to the server.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Asking {
    /// Nothing went out yet.
    New,
    /// To a server on this computer that cannot encrypt. So did every request of an app from before.
    #[default]
    Plain,
    Encrypted {
        /// The key of the server, in hexadecimal digits.
        key: String,
        /// The hash of its number, which it shows once it has that of this computer.
        sealed: String,
    },
}
struct Request {
    asked: Asked,
    credential: String,
}
impl Request {
    fn kept(parent: &Path) -> Option<Self> {
        let bytes = bootstrap::read_regular(&parent.join(REQUEST), 32_768, true).ok()?;
        let asked: Asked = serde_json::from_value(strict_json::parse(&bytes, 32_768).ok()?).ok()?;
        let credential = bootstrap::secret(&parent.join(KEY)).ok()?;
        let (request, key) = parse_credential(&credential).ok()?;
        (asked.version == 1
            && request == asked.body.request_id
            && hex::encode(key.hash()) == asked.body.key_sha256
            && crate::app::server_address::parse(&asked.server)
                .is_ok_and(|same| same == asked.server))
        .then_some(Self { asked, credential })
    }
    fn new(parent: &Path, server: &str, runtime: &Runtime) -> Result<Self> {
        let key = ConnectionKey::new(random_bytes());
        let request = Uuid::new_v4();
        let credential = key.credential(request);
        let asked = Asked {
            version: 1,
            server: server.to_owned(),
            body: ConnectionAsk {
                request_id: request,
                key_sha256: hex::encode(key.hash()),
                name: runtime.name.clone(),
                os_name: Current::NAME.to_owned(),
                app_version: muselens_core::CLIENT_VERSION.to_owned(),
                protocol_version: 1,
                capabilities: runtime.capabilities(),
                number: None,
            },
            way: Asking::New,
        };
        bootstrap::write_token(&parent.join(KEY), &credential)?;
        let new = Self { asked, credential };
        new.keep(parent)?;
        Ok(new)
    }
    fn keep(&self, parent: &Path) -> Result<()> {
        let text = muselens_core::base::canonical::to_string(&self.asked)?;
        bootstrap::atomic_private(&parent.join(REQUEST), text.as_bytes(), true)
    }
    /// Finds out how to ask, before the first question.
    async fn choose_way(&mut self, parent: &Path) -> Result<()> {
        if !matches!(self.asked.way, Asking::New) {
            return Ok(());
        }
        self.asked.way = match ApiClient::offered(&self.asked.server).await? {
            None => Asking::Plain,
            Some((offers, key)) => {
                let offer = offers
                    .offer
                    .ok_or_else(|| Error::new(Kind::ConnectionsFull))?;
                // Only now: the server has shown first that its own is chosen.
                self.asked.body.number = Some(NumberSaid {
                    offer: offer.offer,
                    number: hex::encode(random_bytes::<32>()),
                });
                Asking::Encrypted {
                    key: hex::encode(key),
                    sealed: offer.sealed,
                }
            }
        };
        self.keep(parent)
    }
    fn server_key(&self) -> Result<Option<ServerKeyHash>> {
        match &self.asked.way {
            Asking::Encrypted { key, .. } => Ok(Some(hash_of(key)?)),
            _ => Ok(None),
        }
    }
    fn client(&self) -> Result<ApiClient> {
        ApiClient::asking(&self.asked.server, &self.credential, self.server_key()?)
    }
    /// The server that the request was made with is there no more: it went back to a version
    /// without encryption, or has another key.
    async fn lost_its_server(&self) -> bool {
        let Ok(Some(key)) = self.server_key() else {
            return false;
        };
        match ApiClient::offered(&self.asked.server).await {
            Ok(now) => now.is_none_or(|(_, now)| now != key),
            Err(_) => false,
        }
    }
    /// It was asked so long ago that the server has ended it, whoever closed the app meanwhile.
    fn overdue(parent: &Path) -> bool {
        std::fs::metadata(parent.join(REQUEST))
            .and_then(|file| file.modified())
            .is_ok_and(|asked| {
                asked
                    .elapsed()
                    .is_ok_and(|age| age > CONNECTION_REQUEST_LIFETIME)
            })
    }
    /// How the server answers without being asked anew: which computer this is, if it is one.
    async fn once(&self, method: Method) -> Result<Option<Uuid>> {
        if matches!(self.asked.way, Asking::New) {
            return Ok(None);
        }
        let client = self.client()?;
        let id = self.asked.body.request_id;
        let key = (method != Method::GET).then_some(id);
        let path = format!("{PATH}/{id}");
        let read = ConnectionReply::decode;
        let reply = client.ask(method, &path, None, key, read).await?;
        Ok(reply
            .agent_id
            .filter(|_| reply.state == ConnectionState::Accepted))
    }
    /// The server shows it no longer. A server that cannot be told ends it by itself, and
    /// nothing can come of it, as its key goes away here.
    async fn withdraw(&self) -> Option<Uuid> {
        let told = tokio::time::timeout(FAREWELL, self.once(Method::DELETE)).await;
        told.ok()?.ok()?
    }
    /// `reply`: the first one, with the number of the server.
    fn digits(&self, reply: &ConnectionReply) -> Result<String> {
        let (request, key) = parse_credential(&self.credential)?;
        let (Asking::Encrypted { sealed: shown, .. }, Some(said), Some(server_key)) =
            (&self.asked.way, &self.asked.body.number, self.server_key()?)
        else {
            return Ok(six_digits(request, &key.hash()));
        };
        let server = hash_of(reply.number.as_deref().unwrap_or_default())?;
        // Else it has chosen its number after it saw the one of this computer.
        if hex::encode(sealed(said.offer, &server)) != *shown {
            return Err(Error::new(Kind::ConnectionExpired));
        }
        let numbers = Numbers {
            computer: hash_of(&said.number)?,
            server,
            key: server_key,
        };
        Ok(numbers.digits(request, &key.hash()))
    }
}
/// The server will not hear of this request any more.
fn ended(error: &Error) -> bool {
    matches!(
        error.kind,
        Kind::ConnectionDeclined | Kind::ConnectionExpired | Kind::ConnectionsFull
    )
}
fn forget(parent: &Path) {
    for file in [REQUEST, KEY] {
        // What is left of an answered request is only asked about once more.
        let _ = bootstrap::remove_private(&parent.join(file));
    }
    // The word of the owner goes last, or a request could be left that nobody wants.
    let _ = std::fs::remove_file(parent.join(GIVEN_UP));
}

/// `server`: where to ask. Without it the request that was left goes on.
pub(super) async fn ask_to_connect(
    path: &Path,
    parent: &Path,
    runtime: &Runtime,
    pipe: &NativePipe,
    server: Option<&str>,
    name: Option<&str>,
    cancel: &Cancellation,
) -> Result<BTreeMap<String, u64>> {
    let mut kept = Request::kept(parent);
    let asked_now = server.is_some();
    // It was closed or went out before it could tell the server that nobody wants this any more.
    if parent.join(GIVEN_UP).exists() {
        if let Some(kept) = kept.take() {
            kept.withdraw().await;
        }
        forget(parent);
        if !asked_now {
            return Err(Error::new(Kind::Stopped));
        }
    }
    let server = match (server, &kept) {
        (Some(server), _) => server.to_owned(),
        (None, Some(kept)) => kept.asked.server.clone(),
        (None, None) => {
            // Nothing says where to ask any more. Only the connection of before can count.
            still_known(path, runtime, None).await?;
            return Ok(connected(0));
        }
    };
    let overdue = !asked_now && Request::overdue(parent);
    match still_known(path, runtime, Some(&server)).await {
        Ok(()) => {
            forget(parent);
            return Ok(connected(0));
        }
        Err(error) if overdue || matches!(error.kind, Kind::Authentication | Kind::Bootstrap) => {}
        Err(error) => return Err(error),
    }
    let same = |kept: &Request| {
        kept.asked.server == server && name.is_none_or(|name| kept.asked.body.name == name)
    };
    let kept = match kept {
        Some(kept) if !same(&kept) => {
            // Or this computer would wait there twice.
            kept.withdraw().await;
            None
        }
        kept => kept,
    };
    // Whoever presses again after the last request ended means a new one.
    let mut again = asked_now && kept.is_some();
    let mut request = match kept {
        Some(kept) => kept,
        None => Request::new(parent, &server, runtime)?,
    };
    let agent_id = loop {
        let mut shown = false;
        let asks = async {
            if overdue {
                // Asking anew would begin another ten minutes that nobody waits for.
                // Without an answer that can be read nobody knows what became of it, so it stays.
                let agent_id = request.once(Method::GET).await?;
                return agent_id.ok_or_else(|| Error::new(Kind::ConnectionExpired));
            }
            request.choose_way(parent).await?;
            answered(&request, pipe, &mut shown).await
        };
        let answer = tokio::select! {
            answer = asks => answer,
            () = cancel.cancelled() => Err(Error::new(Kind::Stopped)),
        };
        let given_up = matches!(&answer, Err(error) if error.kind == Kind::Stopped)
            && parent.join(GIVEN_UP).exists();
        if given_up {
            // The owner of the server can be faster. Then both sides say connected.
            if let Some(agent_id) = request.withdraw().await {
                break Ok(agent_id);
            }
            forget(parent);
        }
        match answer {
            Err(error) if again && !shown && ended(&error) => {
                again = false;
                request = Request::new(parent, &server, runtime)?;
            }
            answer => break answer,
        }
    };
    let agent_id = match agent_id {
        Ok(agent_id) => agent_id,
        Err(error) => {
            if ended(&error) {
                forget(parent);
            }
            return Err(error);
        }
    };
    let token_file = parent.join("agent.token");
    keep(
        path,
        Bootstrap {
            bootstrap_version: 1,
            control_plane: ControlPlane {
                api_url: server,
                agent_id,
                token_file: token_file.clone(),
            },
        },
    )?;
    bootstrap::write_token(&token_file, &request.credential)?;
    bootstrap::token(&bootstrap::load(path)?)?;
    // Last, so that a computer that went out meanwhile asks again and hears the same.
    forget(parent);
    Ok(connected(1))
}
/// Asks until the owner answered, and tells which computer this is now.
/// `shown` says whether the owner of this computer saw the number.
async fn answered(request: &Request, pipe: &NativePipe, shown: &mut bool) -> Result<Uuid> {
    let client = request.client()?;
    let id = request.asked.body.request_id;
    let body = serde_json::to_value(&request.asked.body).map_err(crate::base::error::protocol)?;
    let read = ConnectionReply::decode;
    let first = match client
        .ask(Method::POST, PATH, Some(&body), Some(id), read)
        .await
    {
        // It does not know this way to connect yet.
        Err(error) if error.is_missing_route() => return Err(Error::new(Kind::ServerTooOld)),
        Err(error) if error.kind == Kind::Transport && request.lost_its_server().await => {
            return Err(Error::new(Kind::ConnectionExpired));
        }
        first => first?,
    };
    let mut reply = Some(first);
    let began = std::time::Instant::now();
    loop {
        if let Some(reply) = reply.take() {
            match (reply.state, reply.agent_id) {
                (ConnectionState::Waiting, _) if *shown => {}
                (ConnectionState::Waiting, _) => {
                    pipe.connecting(&request.digits(&reply)?).await?;
                    *shown = true;
                }
                (ConnectionState::Accepted, Some(agent_id)) => return Ok(agent_id),
                (ConnectionState::Declined, _) => return Err(Error::new(Kind::ConnectionDeclined)),
                (ConnectionState::Full, _) => return Err(Error::new(Kind::ConnectionsFull)),
                _ => return Err(Error::new(Kind::ConnectionExpired)),
            }
        }
        if began.elapsed() > LONGEST {
            return Err(Error::new(Kind::ConnectionExpired));
        }
        tokio::time::sleep(AGAIN).await;
        reply = match client
            .ask(Method::GET, &format!("{PATH}/{id}"), None, None, read)
            .await
        {
            // The owner of the server sees other digits now, or none, whatever is shown here.
            Err(error) if error.kind == Kind::Transport && request.lost_its_server().await => {
                return Err(Error::new(Kind::ConnectionExpired));
            }
            // The server starts again, or the network is away for a moment.
            Err(error) if matches!(error.kind, Kind::Transport | Kind::Service | Kind::Busy) => {
                None
            }
            reply => Some(reply?),
        };
    }
}
