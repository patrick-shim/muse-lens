use super::*;
use muselens_core::computers::server_identity::ServerKeyHash;
use muselens_postgres::base::connection::keep_protected_text;
use std::os::unix::fs::PermissionsExt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::ring::default_provider,
        pki_types::{CertificateDer, ServerName, UnixTime},
    },
};

/// Takes any server. What an app does with it is tested in the engine.
#[derive(Debug)]
struct Anybody;
impl ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("Too old".into()))
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

fn private_folder() -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    (folder, path)
}
/// Answers with the first two lines that it hears.
async fn gateway() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut heard = String::new();
                stream.read_line(&mut heard).await.unwrap();
                stream.read_line(&mut heard).await.unwrap();
                stream.write_all(heard.as_bytes()).await.unwrap();
            });
        }
    });
    address
}
async fn talk(mut stream: impl AsyncRead + AsyncWrite + Unpin) -> String {
    stream.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).await;
    answer
}

#[tokio::test]
async fn one_port_takes_both_and_names_the_visitor() {
    let (_folder, path) = private_folder();
    let key = ServerKey::kept(&path.join("server_key")).unwrap();
    let settings = DoorSettings {
        listens_at: "127.0.0.1:0".parse().unwrap(),
        leads_to: gateway().await,
        key_file: path.join("server_key"),
    };
    let door = Door::open(&settings, Some(&key)).await.unwrap();
    let address = door.listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let served = tokio::spawn(door.serve(async {
        let _ = stopped.await;
    }));
    let expected = |from: SocketAddr| {
        format!(
            "PROXY TCP4 127.0.0.1 127.0.0.1 {} {}\r\nGET / HTTP/1.1\r\n",
            from.port(),
            address.port()
        )
    };

    let plain = TcpStream::connect(address).await.unwrap();
    let from = plain.local_addr().unwrap();
    assert_eq!(talk(plain).await, expected(from));

    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anybody))
        .with_no_client_auth();
    let stream = TcpStream::connect(address).await.unwrap();
    let from = stream.local_addr().unwrap();
    let name = ServerName::from(address.ip());
    let encrypted = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await
        .unwrap();
    assert_eq!(talk(encrypted).await, expected(from));

    // Somebody who is inside when the server stops is served to the end.
    let mut late = TcpStream::connect(address).await.unwrap();
    late.write_all(b"G").await.unwrap();
    // They come in one after another, so once a later one is served this one is inside.
    let after = TcpStream::connect(address).await.unwrap();
    let from = after.local_addr().unwrap();
    assert_eq!(talk(after).await, expected(from));
    stop.send(()).unwrap();
    let closed = async {
        while TcpStream::connect(address).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let closed = tokio::time::timeout(Duration::from_secs(20), closed).await;
    closed.expect("nobody comes in any more");
    assert!(!served.is_finished());
    late.write_all(b"ET / HTTP/1.1\r\n").await.unwrap();
    let mut answer = String::new();
    late.read_to_string(&mut answer).await.unwrap();
    assert!(answer.ends_with("GET / HTTP/1.1\r\n"));
    drop(late);
    served.await.unwrap();
}

#[tokio::test]
async fn a_visitor_who_left_without_a_word_does_not_hold_the_server_back() {
    let settings = DoorSettings {
        listens_at: "127.0.0.1:0".parse().unwrap(),
        leads_to: gateway().await,
        key_file: std::path::PathBuf::new(),
    };
    let door = Door::open(&settings, None).await.unwrap();
    let address = door.listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let served = tokio::spawn(door.serve(async {
        let _ = stopped.await;
    }));
    let mut gone = TcpStream::connect(address).await.unwrap();
    gone.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    let mut answer = String::new();
    gone.read_to_string(&mut answer).await.unwrap();
    assert!(answer.ends_with("GET / HTTP/1.1\r\n"));
    // The gateway is done, and this side stays open.
    stop.send(()).unwrap();
    let ended = tokio::time::timeout(GOODBYE * 2, served).await;
    ended.expect("it waits for one who left").unwrap();
    drop(gone);
}

#[test]
fn the_key_stays_and_a_broken_one_is_never_replaced() {
    let (_folder, path) = private_folder();
    let file = path.join("server_key");
    let first: ServerKeyHash = ServerKey::kept(&file).unwrap().hash;
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(ServerKey::kept(&file).unwrap().hash, first);

    let broken = "notakey".repeat(20);
    keep_protected_text(&file, &broken).unwrap();
    assert!(ServerKey::kept(&file).is_err());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap().trim(),
        broken.trim()
    );
    let (one, other) = (ServerKey::passing().unwrap(), ServerKey::passing().unwrap());
    assert_ne!(one.hash, other.hash);
}
