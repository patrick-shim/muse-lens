//! The key by which the apps know this server again. It is made once and stays through every
//! update. No authority vouches for it, and no app keeps it: the server vouches for it itself each
//! time that an app begins, see `computers/server_identity.rs` in the core.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use muselens_core::{Error, Result, computers::server_identity::ServerKeyHash};
use muselens_postgres::base::connection::{keep_protected_text, read_protected_text};
use rcgen::{
    CertificateParams, DnType, KeyPair, PKCS_ECDSA_P256_SHA256, PublicKeyData as _, date_time_ymd,
};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use tokio_rustls::rustls::{
    ServerConfig,
    crypto::ring::default_provider,
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
    version::TLS13,
};

pub struct ServerKey {
    pub(super) config: Arc<ServerConfig>,
    /// What the server vouches for.
    pub hash: ServerKeyHash,
}
impl ServerKey {
    /// Makes the key when there is none. One that is there and cannot be read is never replaced:
    /// apps that are running would take the server for another one.
    pub fn kept(file: &Path) -> Result<Self> {
        match file.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let key = made()?;
                keep_protected_text(file, &STANDARD.encode(key.serialize_der()))?;
                tracing::info!(event = "server_key_made");
                Self::of(&key)
            }
            _ => {
                let text = read_protected_text(file, 64, 1024)?;
                let key = STANDARD.decode(text.trim()).map_err(|_| failed())?;
                Self::of(&KeyPair::try_from(key).map_err(|_| failed())?)
            }
        }
    }
    /// For as long as this program runs. The server vouches for this one just as well.
    pub fn passing() -> Result<Self> {
        Self::of(&made()?)
    }
    /// The certificate is only the envelope that the protocol wants. It is made anew each time.
    fn of(key: &KeyPair) -> Result<Self> {
        let mut envelope = CertificateParams::default();
        envelope
            .distinguished_name
            .push(DnType::CommonName, "MuseLens");
        envelope.not_after = date_time_ymd(2099, 12, 31);
        let envelope = envelope.self_signed(key).map_err(|_| failed())?;
        let secret = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&TLS13])
            .map_err(|_| failed())?
            .with_no_client_auth()
            .with_single_cert(vec![envelope.der().clone()], secret)
            .map_err(|_| failed())?;
        Ok(Self {
            config: Arc::new(config),
            hash: Sha256::digest(key.subject_public_key_info()).into(),
        })
    }
}
fn made() -> Result<KeyPair> {
    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|_| failed())
}
fn failed() -> Error {
    Error::broken("The key of the server cannot be used.")
}
