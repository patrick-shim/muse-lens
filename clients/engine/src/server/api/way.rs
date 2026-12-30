//! How this app reaches its server: encrypted, if the server can do that.
//!
//! No authority vouches for the key of a server at home. The server shows with what both know of
//! the key of this computer that the key of the connection is its own, see `server_identity` in
//! the core. Only then the key of this computer goes out.
//!
//! Without encryption nothing but the question for the version goes to another computer, or
//! whoever stands between could say that the server cannot encrypt. A server on this computer is
//! reached either way.
use super::*;
use muselens_core::{
    base::security::random_bytes,
    computers::server_identity::{Nonce, SCREENS, ServerKeyHash, is_vouched},
    contracts::{
        computers::{NumberOffers, ServerKeyAsk, ServerKeyReply},
        read_answer,
    },
};
use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, ring::default_provider, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

const PATH: &str = "/api/v1/server-key";
const OFFERS: &str = "/api/v1/connections/offers";
/// A server that cannot encrypt is asked again after so long: it may have been updated.
const AGAIN: Duration = Duration::from_secs(120);

/// One way for all copies of a client.
pub(super) struct Way {
    server: String,
    /// The same with `https`. None for an address that has a certificate of its own.
    secure: Option<String>,
    plain: Client,
    /// Whom the server has to know. Without it, or with an address that has a certificate of its
    /// own, everything goes as the address says.
    known: Option<(Uuid, String)>,
    /// What goes to the server never leaves this computer.
    here: bool,
    now: tokio::sync::Mutex<Now>,
}
enum Now {
    Unasked,
    /// It could not be asked then, and why.
    Failed(std::time::Instant, Error),
    Encrypted(Client),
    Plain(std::time::Instant),
}
/// What a server is that vouched for its key.
struct Shown {
    key: ServerKeyHash,
    /// Talks with this key only.
    client: Client,
    /// Its pages work over this connection, too.
    has_screens: bool,
}
/// Why it did not come to an encrypted connection. Only the first is a reason to go without.
enum Not {
    /// The server is of a version that does not know it.
    Able,
    Reached,
    /// It knows it and has another answer, as while its database is away.
    Now(Error),
    /// Somebody else answers in its place.
    Itself,
}
impl Not {
    fn error(self) -> Error {
        match self {
            Self::Now(error) => error,
            Self::Able | Self::Reached | Self::Itself => {
                Error::new(Kind::Transport).at_stage(ApiStage::Transport)
            }
        }
    }
}

impl Way {
    pub(super) fn new(server: &str, known: Option<(Uuid, String)>) -> Result<Self> {
        let secure = secure(server)?;
        Ok(Self {
            plain: built(Client::builder())?,
            known: known.filter(|_| secure.is_some()),
            secure,
            // The long test runs on one computer and has to show that nothing goes without.
            here: !cfg!(feature = "soak") && is_here(server),
            server: server.to_owned(),
            now: tokio::sync::Mutex::new(Now::Unasked),
        })
    }
    /// For a computer that asks to be connected. With the key that the server had when the
    /// request began nothing goes to another one, and nothing without encryption.
    pub(super) fn asking(server: &str, key: Option<ServerKeyHash>) -> Result<Self> {
        let mut way = Self::new(server, None)?;
        if let Some(key) = key {
            let (_, client) = opened(Some(key))?;
            way.now = tokio::sync::Mutex::new(Now::Encrypted(client));
        } else if way.must_encrypt().is_err() {
            // An app from before made it without encryption. A new one is made with it.
            return Err(Error::new(Kind::ConnectionExpired));
        }
        Ok(way)
    }
    /// The refusal to go on without encryption, where that is not allowed.
    fn must_encrypt(&self) -> Result<()> {
        if self.here || self.secure.is_none() {
            return Ok(());
        }
        Err(Error::new(Kind::ServerTooOld))
    }
    /// For a computer that brings a code: encrypted, if the server can do that. Nobody vouches for
    /// its key, but whoever only listens hears nothing.
    pub(super) async fn encrypts(&self) -> Result<()> {
        if self.secure.is_none() {
            return Ok(());
        }
        let (_, client) = opened(None)?;
        let nobody = ServerKeyAsk {
            agent_id: Uuid::nil(),
            nonce: hex::encode(random_bytes::<32>()),
        };
        match self.said(&client, PATH, &nobody).await {
            Ok(_) => *self.now.lock().await = Now::Encrypted(client),
            Err(Not::Able) => self.must_encrypt()?,
            Err(not) => return Err(not.error()),
        }
        Ok(())
    }
    /// What the server offers to a computer that asks, and the key of its connection. Nobody
    /// vouches for the key yet: the digits do. None from one on this computer that cannot encrypt.
    pub(super) async fn offered(&self) -> Result<Option<(NumberOffers, ServerKeyHash)>> {
        if self.secure.is_none() {
            return Ok(None);
        }
        let away = || Not::Itself.error();
        let (seen, client) = opened(None)?;
        let answer = match self.said(&client, OFFERS, &json!({})).await {
            Ok((answer, _)) => answer,
            Err(Not::Able) => return self.must_encrypt().map(|()| None),
            Err(not) => return Err(not.error()),
        };
        let offers = read_answer(answer).map_err(|_| away())?;
        Ok(Some((offers, seen.key().ok_or_else(away)?)))
    }
    /// The beginning of a request. Nothing secret went out when this fails.
    pub(super) async fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let plain = |method| {
            // The version is for anyone, and says why a server is too old.
            if path != PROBE {
                self.must_encrypt()?;
            }
            Ok(self.plain.request(method, format!("{}{path}", self.server)))
        };
        let came = std::time::Instant::now();
        let mut now = self.now.lock().await;
        let Some((computer, credential)) = &self.known else {
            return match &*now {
                Now::Encrypted(client) => Ok(client.request(method, self.encrypted(path))),
                _ => plain(method),
            };
        };
        if let Now::Plain(since) = &*now
            && since.elapsed() < AGAIN
        {
            return plain(method);
        }
        if !matches!(&*now, Now::Encrypted(_)) {
            // No key goes along with it, so a server that can show nothing now answers it too.
            if path == PROBE {
                return plain(method);
            }
            // Whoever waited here meanwhile hears the same, and not one after the other.
            if let Now::Failed(at, error) = &*now
                && *at >= came
            {
                return Err(error.clone());
            }
            match self.shown(*computer, credential).await {
                Ok(shown) => *now = Now::Encrypted(shown.client),
                Err(Not::Able) => {
                    *now = Now::Plain(std::time::Instant::now());
                    return plain(method);
                }
                Err(not) => {
                    let error = not.error();
                    *now = Now::Failed(std::time::Instant::now(), error.clone());
                    return Err(error);
                }
            }
        }
        let Now::Encrypted(client) = &*now else {
            return Err(Not::Reached.error());
        };
        Ok(client.request(method, self.encrypted(path)))
    }
    /// Where the screens of the server are, and the key that every connection to them has to have.
    /// Asked anew each time, as a server gets another key when it is set up again. Without a key
    /// the address has a certificate of its own, or the server is of a version that cannot encrypt
    /// or takes no sign-in from an encrypted page. Such a one comes back when an update fails.
    pub(super) async fn screens(&self) -> Result<(&str, Option<ServerKeyHash>)> {
        let Some((secure, (computer, credential))) =
            self.secure.as_deref().zip(self.known.as_ref())
        else {
            return Ok((&self.server, None));
        };
        match self.shown(*computer, credential).await {
            Ok(shown) if shown.has_screens => Ok((secure, Some(shown.key))),
            Ok(_) => Ok((&self.server, None)),
            Err(Not::Able) => self.must_encrypt().map(|()| (&*self.server, None)),
            Err(not) => Err(not.error()),
        }
    }
    /// A request did not arrive. The server may be another version by now, so the next one asks
    /// first.
    pub(super) async fn lost(&self) {
        let mut now = self.now.lock().await;
        if self.known.is_some() && matches!(&*now, Now::Encrypted(_)) {
            *now = Now::Unasked;
        }
    }
    fn encrypted(&self, path: &str) -> String {
        format!("{}{path}", self.secure.as_ref().unwrap_or(&self.server))
    }
    /// Has the server show its key, and gives a client that talks with this key only.
    async fn shown(&self, computer: Uuid, credential: &str) -> std::result::Result<Shown, Not> {
        let (seen, client) = opened(None).map_err(|_| Not::Reached)?;
        let nonce: Nonce = random_bytes();
        let asked = ServerKeyAsk {
            agent_id: computer,
            nonce: hex::encode(nonce),
        };
        let (answer, headers) = self.said(&client, PATH, &asked).await?;
        let answer: ServerKeyReply = read_answer(answer).map_err(|_| Not::Itself)?;
        if answer.answers.is_empty() {
            // It does not know this computer, and would refuse its key.
            let code = "invalid_agent_credential".to_owned();
            return Err(Not::Now(Error::http(401, code).at_http_response(401)));
        }
        let key = seen.key().ok_or(Not::Itself)?;
        if !is_vouched(credential, computer, &nonce, &key, &answer.answers) {
            return Err(Not::Itself);
        }
        Ok(Shown {
            key,
            client,
            has_screens: headers.contains_key(SCREENS),
        })
    }
    /// One question over an encrypted connection, without the key of this computer.
    async fn said(
        &self,
        client: &Client,
        path: &str,
        asked: &impl serde::Serialize,
    ) -> std::result::Result<(Value, header::HeaderMap), Not> {
        let asked = serde_json::to_vec(asked).map_err(|_| Not::Reached)?;
        let answer = client
            .post(self.encrypted(path))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json")
            .header(header::USER_AGENT, "muselens-native-client/1")
            .body(asked)
            .send()
            .await
            .map_err(|error| {
                if speaks_plainly(&error) {
                    Not::Able
                } else {
                    Not::Reached
                }
            })?;
        let status = answer.status().as_u16();
        if matches!(status, 404 | 405) {
            return Err(Not::Able);
        }
        let headers = answer.headers().clone();
        match decode_response(answer, false).await {
            Ok(Some(answer)) => Ok((answer, headers)),
            Err(error) if status != 200 => Err(Not::Now(error.at_http_response(status))),
            _ => Err(Not::Itself),
        }
    }
}
/// The address with `https`, on the port that it has now: 80 when it names none.
fn secure(server: &str) -> Result<Option<String>> {
    let url = reqwest::Url::parse(server).map_err(|_| Error::new(Kind::Bootstrap))?;
    Ok(
        match (url.scheme(), url.host_str(), url.port_or_known_default()) {
            ("http", Some(host), Some(port)) => Some(format!("https://{host}:{port}")),
            _ => None,
        },
    )
}
/// Whether the address is one of this computer itself.
fn is_here(server: &str) -> bool {
    let url = reqwest::Url::parse(server).ok();
    url.as_ref()
        .and_then(|url| url.host_str())
        .is_some_and(|host| {
            let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
            host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
        })
}
/// A client that talks with one server only: the one with `key`, or else the first that it meets.
fn opened(key: Option<ServerKeyHash>) -> Result<(Arc<OnlyOne>, Client)> {
    let seen = Arc::new(OnlyOne::with(key));
    let config = ClientConfig::builder_with_provider(seen.provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Error::new(Kind::Transport))?
        .dangerous()
        .with_custom_certificate_verifier(seen.clone())
        .with_no_client_auth();
    let client = Client::builder()
        .use_preconfigured_tls(config)
        .https_only(true);
    Ok((seen, built(client)?))
}
fn built(client: reqwest::ClientBuilder) -> Result<Client> {
    client
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| Error::new(Kind::Transport))
}
/// Whether what answered does not know encryption at all.
fn speaks_plainly(error: &reqwest::Error) -> bool {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(now) = cause {
        if matches!(now.downcast_ref(), Some(rustls::Error::InvalidMessage(_))) {
            return true;
        }
        // An error of the system hides from `source` what is in it.
        cause = match now.downcast_ref::<std::io::Error>() {
            Some(error) => error.get_ref().map(|inside| inside as _),
            None => now.source(),
        };
    }
    false
}

/// Takes the key that comes first and no other after it. Whether it is the right one is for
/// `Way::shown` or the digits to find out, before anything secret goes out.
#[derive(Debug)]
struct OnlyOne {
    key: Mutex<Option<ServerKeyHash>>,
    provider: Arc<CryptoProvider>,
}
impl OnlyOne {
    fn with(key: Option<ServerKeyHash>) -> Self {
        Self {
            key: Mutex::new(key),
            provider: Arc::new(default_provider()),
        }
    }
    fn key(&self) -> Option<ServerKeyHash> {
        self.key.lock().ok().and_then(|key| *key)
    }
}
impl ServerCertVerifier for OnlyOne {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let key = ParsedCertificate::try_from(end_entity)?.subject_public_key_info();
        let key: ServerKeyHash = Sha256::digest(&key).into();
        let mut known = self
            .key
            .lock()
            .map_err(|_| rustls::Error::General("The key is not readable.".into()))?;
        if *known.get_or_insert(key) == key {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::CertificateError::ApplicationVerificationFailure.into())
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("Only TLS 1.3 is offered.".into()))
    }
    /// The server has the key that its certificate names.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, signed, algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(all(test, unix))]
mod tests;
