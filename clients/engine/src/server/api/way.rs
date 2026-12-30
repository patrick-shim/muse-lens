//! How this app reaches its server: encrypted, if the server can do that.
//!
//! No authority vouches for the key of a server at home. The server shows with what both know of
//! the key of this computer that the key of the connection is its own, see `server_identity` in
//! the core. Only then the key of this computer goes out. A server from before takes the beginning
//! of the encryption for a request that it cannot read, and refuses it at once, so this app still works with one that went back.
use super::*;
use muselens_core::{
    computers::server_identity::{Nonce, ServerKeyHash, is_vouched},
    contracts::{
        computers::{ServerKeyAsk, ServerKeyReply},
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
/// A server that cannot encrypt is asked again after so long: it may have been updated.
const AGAIN: Duration = Duration::from_secs(120);

/// One way for all copies of a client.
pub(super) struct Way {
    server: String,
    plain: Client,
    /// Whom the server has to know. Without it, or with an address that has a certificate of its
    /// own, everything goes as the address says.
    known: Option<(Uuid, String)>,
    now: tokio::sync::Mutex<Now>,
}
enum Now {
    Unasked,
    Encrypted(Client),
    Plain(std::time::Instant),
}
/// Why it did not come to an encrypted connection.
enum Not {
    /// The server is of a version that does not know it, or cannot do it now.
    Able(Duration),
    Reached,
    /// Somebody else answers in its place.
    Itself,
}

impl Way {
    pub(super) fn new(server: &str, known: Option<(Uuid, String)>) -> Result<Self> {
        Ok(Self {
            plain: built(Client::builder())?,
            known: known.filter(|_| server.starts_with("http://")),
            server: server.to_owned(),
            now: tokio::sync::Mutex::new(Now::Unasked),
        })
    }
    /// The beginning of a request. Nothing secret went out when this fails.
    pub(super) async fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let plain = |method| self.plain.request(method, format!("{}{path}", self.server));
        let Some((computer, credential)) = &self.known else {
            return Ok(plain(method));
        };
        let mut now = self.now.lock().await;
        if let Now::Plain(since) = &*now
            && since.elapsed() < AGAIN
        {
            return Ok(plain(method));
        }
        if !matches!(&*now, Now::Encrypted(_)) {
            match self.shown(*computer, credential).await {
                Ok(client) => *now = Now::Encrypted(client),
                Err(Not::Able(lasts)) => {
                    let since = std::time::Instant::now();
                    *now = if lasts.is_zero() {
                        Now::Unasked
                    } else {
                        Now::Plain(since)
                    };
                    return Ok(plain(method));
                }
                Err(Not::Reached | Not::Itself) => return Err(Error::new(Kind::Transport)),
            }
        }
        let Now::Encrypted(client) = &*now else {
            return Err(Error::new(Kind::Transport));
        };
        Ok(client.request(method, format!("{}{path}", self.encrypted())))
    }
    /// A request did not arrive. The server may be another version by now, so the next one asks
    /// first.
    pub(super) async fn lost(&self) {
        let mut now = self.now.lock().await;
        if matches!(&*now, Now::Encrypted(_)) {
            *now = Now::Unasked;
        }
    }
    fn encrypted(&self) -> String {
        self.server.replacen("http://", "https://", 1)
    }
    /// Has the server show its key, and gives a client that talks with this key only.
    async fn shown(&self, computer: Uuid, credential: &str) -> std::result::Result<Client, Not> {
        let seen = Arc::new(OnlyOne::default());
        let config = ClientConfig::builder_with_provider(seen.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| Not::Reached)?
            .dangerous()
            .with_custom_certificate_verifier(seen.clone())
            .with_no_client_auth();
        let client = built(
            Client::builder()
                .use_preconfigured_tls(config)
                .https_only(true),
        )
        .map_err(|_| Not::Reached)?;
        let mut nonce: Nonce = [0; 32];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut nonce);
        let asked = ServerKeyAsk {
            agent_id: computer,
            nonce: hex::encode(nonce),
        };
        let asked = serde_json::to_vec(&asked).map_err(|_| Not::Reached)?;
        let answer = client
            .post(format!("{}{PATH}", self.encrypted()))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json")
            .header(header::USER_AGENT, "muselens-native-client/1")
            .body(asked)
            .send()
            .await
            .map_err(|error| {
                if speaks_plainly(&error) {
                    Not::Able(AGAIN)
                } else {
                    Not::Reached
                }
            })?;
        match answer.status().as_u16() {
            200 => {}
            404 | 405 => return Err(Not::Able(AGAIN)),
            // As while its database is away. Who asks for something hears the reason.
            _ => return Err(Not::Able(Duration::ZERO)),
        }
        let answer = decode_response(answer, false).await.ok().flatten();
        let answer: ServerKeyReply = answer
            .and_then(|answer| read_answer(answer).ok())
            .ok_or(Not::Itself)?;
        if answer.answers.is_empty() {
            // It does not know this computer, and says so to whatever is asked next.
            return Err(Not::Able(Duration::ZERO));
        }
        let key = seen.key().ok_or(Not::Itself)?;
        if !is_vouched(credential, computer, &nonce, &key, &answer.answers) {
            return Err(Not::Itself);
        }
        Ok(client)
    }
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
/// `Way::shown` to find out, before anything secret goes out.
#[derive(Debug)]
struct OnlyOne {
    key: Mutex<Option<ServerKeyHash>>,
    provider: Arc<CryptoProvider>,
}
impl Default for OnlyOne {
    fn default() -> Self {
        Self {
            key: Mutex::default(),
            provider: Arc::new(default_provider()),
        }
    }
}
impl OnlyOne {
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
