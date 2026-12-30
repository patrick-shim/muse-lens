//! A server that encrypts, one from before, and somebody between.
use super::*;
use crate::test_http::encryption;
use muselens_core::computers::server_identity::{stored_hash, vouch};
use std::{
    net::SocketAddr,
    sync::atomic::{AtomicU8, Ordering},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const COMPUTER: Uuid = Uuid::from_u128(0x11111111_2222_4333_8444_555555555555);
fn credential() -> String {
    format!("iga1.{COMPUTER}.{}", "f".repeat(48))
}
/// What the server is right now.
const ENCRYPTS: u8 = 0;
const FROM_BEFORE: u8 = 1;
const BETWEEN: u8 = 2;
const KEYLESS: u8 = 3;
const DATABASE_AWAY: u8 = 4;
const FORGOT: u8 = 5;
/// Encrypts, and its pages take no sign-in there: 0.00.60 and 0.00.61.
const PLAIN_PAGES: u8 = 6;

struct Server {
    address: SocketAddr,
    is: Arc<AtomicU8>,
    key: ServerKeyHash,
    /// The way and the path of every request, and whether the key of the computer came along.
    heard: Arc<Mutex<Vec<(bool, String, bool)>>>,
}
impl Server {
    async fn start(is: u8) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (keys, hash) = encryption();
        let server = Self {
            address: listener.local_addr().unwrap(),
            is: Arc::new(AtomicU8::new(is)),
            key: hash,
            heard: Arc::default(),
        };
        let (is, heard) = (server.is.clone(), server.heard.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (is, heard, keys) = (is.load(Ordering::SeqCst), heard.clone(), keys.clone());
                tokio::spawn(async move {
                    let mut first = [0];
                    stream.peek(&mut first).await.unwrap();
                    if first[0] == 0x16 && is != FROM_BEFORE {
                        if let Ok(stream) = keys.accept(stream).await {
                            answer(stream, true, is, &hash, &heard).await;
                        }
                    } else {
                        answer(stream, false, is, &hash, &heard).await;
                    }
                });
            }
        });
        server
    }
    fn client(&self) -> ApiClient {
        let server = format!("http://{}", self.address);
        ApiClient::new(&server, Some(COMPUTER), Some(credential())).unwrap()
    }
    /// As if the server were another computer.
    fn far(&self) -> ApiClient {
        let mut client = self.client();
        Arc::get_mut(&mut client.way).unwrap().here = false;
        client
    }
    fn heard(&self) -> Vec<(bool, String, bool)> {
        std::mem::take(&mut *self.heard.lock().unwrap())
    }
}
async fn answer(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    encrypted: bool,
    is: u8,
    hash: &ServerKeyHash,
    heard: &Mutex<Vec<(bool, String, bool)>>,
) {
    let mut request = Vec::new();
    let mut part = [0; 4096];
    let (head, body) = loop {
        let count = stream.read(&mut part).await.unwrap_or(0);
        if count == 0 {
            return;
        }
        request.extend_from_slice(&part[..count]);
        if request[0] == 0x16 {
            // As the gateway of a version from before.
            let refused = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n400 Bad Request";
            let _ = stream.write_all(refused).await;
            return;
        }
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let head = head.to_ascii_lowercase();
            let length = head.split("content-length: ").nth(1);
            let length = length
                .and_then(|it| it.lines().next()?.parse().ok())
                .unwrap_or(0);
            if body.len() >= length {
                break (head, body.to_owned());
            }
        }
    };
    let path = head.split(' ').nth(1).unwrap().to_owned();
    let with_key = head.contains("authorization: ");
    heard
        .lock()
        .unwrap()
        .push((encrypted, path.clone(), with_key));
    let (status, body) = match (path.as_str(), is) {
        (PATH | OFFERS, KEYLESS) => (404, json!({})),
        (PATH, DATABASE_AWAY) => {
            let body = json!({"code": "database_unavailable", "message": "Away."});
            (503, body)
        }
        (PATH, FORGOT) => (200, json!({"answers": []})),
        (PATH, is) => {
            let asked: ServerKeyAsk = serde_json::from_str(&body).unwrap();
            let nonce = hex::decode(asked.nonce).unwrap().try_into().unwrap();
            // Somebody between hands on what the server says of its own key.
            let own = if is == BETWEEN { &[9; 32] } else { hash };
            let answer = vouch(&stored_hash(&credential()), asked.agent_id, &nonce, own);
            (200, json!({"answers": [hex::encode(answer)]}))
        }
        _ => (200, json!({"ok": true})),
    };
    let body = body.to_string();
    let screens = match (path.as_str(), is) {
        (PATH, PLAIN_PAGES) => String::new(),
        _ => format!("{SCREENS}: encrypted\r\n"),
    };
    let answer = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{screens}Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
}
async fn ask(client: &ApiClient) -> Result<Option<Value>> {
    let path = "/api/v1/updates";
    client.request(Method::GET, path, None, None, false).await
}
fn was(encrypted: bool, path: &str, with_key: bool) -> (bool, String, bool) {
    (encrypted, path.to_owned(), with_key)
}

#[tokio::test]
async fn the_key_of_the_computer_goes_out_after_the_server_showed_its_own() {
    let server = Server::start(ENCRYPTS).await;
    let client = server.client();
    ask(&client).await.unwrap();
    ask(&client.clone()).await.unwrap();
    let asked = was(true, "/api/v1/updates", true);
    assert_eq!(
        server.heard(),
        [was(true, PATH, false), asked.clone(), asked]
    );
}
#[tokio::test]
async fn a_server_from_before_and_one_that_went_back_are_reached_too() {
    let server = Server::start(FROM_BEFORE).await;
    let plain = was(false, "/api/v1/updates", true);
    ask(&server.client()).await.unwrap();
    assert_eq!(server.heard(), std::slice::from_ref(&plain));

    server.is.store(ENCRYPTS, Ordering::SeqCst);
    let client = server.client();
    ask(&client).await.unwrap();
    server.heard();
    server.is.store(FROM_BEFORE, Ordering::SeqCst);
    // One request is lost, as whenever a server starts again. The callers repeat it.
    assert_eq!(ask(&client).await.unwrap_err().kind, Kind::Transport);
    ask(&client).await.unwrap();
    assert_eq!(server.heard(), [plain]);
}
#[tokio::test]
async fn nothing_but_the_version_goes_to_another_computer_without_encryption() {
    for is in [FROM_BEFORE, KEYLESS] {
        let server = Server::start(is).await;
        let client = server.far();
        for _ in 0..2 {
            assert_eq!(ask(&client).await.unwrap_err().kind, Kind::ServerTooOld);
        }
        assert!(client.screens().await.is_err());
        assert!(client.way.offered().await.is_err());
        assert!(client.way.encrypts().await.is_err());
        client.relay(Method::GET, PROBE, None).await.unwrap();
        let plain = |heard: Vec<(bool, String, bool)>| {
            let plain = heard.into_iter().filter(|(encrypted, ..)| !encrypted);
            plain.collect::<Vec<_>>()
        };
        assert_eq!(plain(server.heard()), [was(false, PROBE, false)]);
        // It was updated meanwhile, and is reached by an app that asks anew.
        server.is.store(ENCRYPTS, Ordering::SeqCst);
        ask(&server.far()).await.unwrap();
        assert_eq!(plain(server.heard()), []);
    }
    // One that is only busy is not too old.
    let server = Server::start(DATABASE_AWAY).await;
    let away = ask(&server.far()).await.unwrap_err();
    assert_eq!((away.kind, away.status), (Kind::Service, Some(503)));
    // A request that an app from before made without encryption is made anew.
    let asking = |server| ApiClient::asking(server, &credential(), None).map(drop);
    assert_eq!(
        asking("http://192.168.0.10:8081").unwrap_err().kind,
        Kind::ConnectionExpired
    );
    asking("http://127.0.0.1:8081").unwrap();
    asking("https://photos.example.com").unwrap();
}
#[test]
fn only_the_addresses_of_this_computer_are_here() {
    for here in ["127.0.0.1:8081", "127.0.0.2", "localhost:8081", "[::1]:80"] {
        assert!(is_here(&format!("http://{here}")), "{here}");
    }
    for far in ["192.168.0.10", "localhost.example.com", "[fd00::1]"] {
        assert!(!is_here(&format!("http://{far}")), "{far}");
    }
}
#[tokio::test]
async fn somebody_between_gets_no_key() {
    let server = Server::start(BETWEEN).await;
    let client = server.client();
    for _ in 0..2 {
        assert_eq!(ask(&client).await.unwrap_err().kind, Kind::Transport);
    }
    let asked = was(true, PATH, false);
    assert_eq!(server.heard(), [asked.clone(), asked]);
}
#[tokio::test]
async fn a_server_that_cannot_show_its_key_now_hears_none_and_is_asked_again() {
    let server = Server::start(DATABASE_AWAY).await;
    let client = server.client();
    let (shows, plain) = (was(true, PATH, false), was(false, "/api/v1/updates", true));
    let away = ask(&client).await.unwrap_err();
    assert_eq!((away.kind, away.status), (Kind::Service, Some(503)));
    assert_eq!(away.code.as_deref(), Some("database_unavailable"));
    let version = client.relay(Method::GET, PROBE, None).await.unwrap();
    assert_eq!(version.0, 200);
    server.is.store(FORGOT, Ordering::SeqCst);
    let unknown = ask(&client).await.unwrap_err();
    assert_eq!(
        (unknown.kind, unknown.status),
        (Kind::Authentication, Some(401))
    );
    let probe = was(false, PROBE, false);
    assert_eq!(server.heard(), [shows.clone(), probe, shows.clone()]);
    server.is.store(ENCRYPTS, Ordering::SeqCst);
    ask(&client).await.unwrap();
    assert_eq!(
        server.heard(),
        [shows.clone(), was(true, "/api/v1/updates", true)]
    );

    server.is.store(KEYLESS, Ordering::SeqCst);
    let client = server.client();
    ask(&client).await.unwrap();
    ask(&client).await.unwrap();
    assert_eq!(server.heard(), [shows, plain.clone(), plain]);
}
#[tokio::test]
async fn the_screens_open_with_the_key_of_the_server_and_no_other() {
    let server = Server::start(ENCRYPTS).await;
    let (plain, secure) = (
        format!("http://{}", server.address),
        format!("https://{}", server.address),
    );
    let client = server.client();
    let here = (&*secure, Some(server.key));
    assert_eq!(client.screens().await.unwrap(), here);
    // The server may have another key by now, so it is asked each time.
    client.screens().await.unwrap();
    let asked = was(true, PATH, false);
    assert_eq!(server.heard(), [asked.clone(), asked]);
    for is in [FROM_BEFORE, KEYLESS, PLAIN_PAGES] {
        server.is.store(is, Ordering::SeqCst);
        assert_eq!(client.screens().await.unwrap(), (&*plain, None));
    }
    for (is, status) in [
        (BETWEEN, None),
        (DATABASE_AWAY, Some(503)),
        (FORGOT, Some(401)),
    ] {
        server.is.store(is, Ordering::SeqCst);
        assert_eq!(client.screens().await.unwrap_err().status, status);
    }
    let own = "https://photos.example.com";
    let client = ApiClient::new(own, Some(COMPUTER), Some(credential())).unwrap();
    assert_eq!(client.screens().await.unwrap(), (own, None));
}
#[test]
fn the_port_stays_the_same_with_encryption() {
    for (server, with) in [
        (
            "http://192.168.0.10:8081",
            Some("https://192.168.0.10:8081"),
        ),
        ("http://192.168.0.10", Some("https://192.168.0.10:80")),
        ("http://[fd00::1]", Some("https://[fd00::1]:80")),
        ("https://photos.example.com", None),
    ] {
        assert_eq!(secure(server).unwrap().as_deref(), with);
    }
}
#[tokio::test]
async fn nobody_there_is_not_a_reason_to_go_without_encryption() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = Server {
        address: listener.local_addr().unwrap(),
        is: Arc::default(),
        key: ServerKeyHash::default(),
        heard: Arc::default(),
    };
    let first = tokio::spawn(async move {
        let (stream, _): (TcpStream, _) = listener.accept().await.unwrap();
        let mut first = [0];
        stream.peek(&mut first).await.unwrap();
        (first[0], listener)
    });
    assert_eq!(
        ask(&server.client()).await.unwrap_err().kind,
        Kind::Transport
    );
    let (first, listener) = first.await.unwrap();
    assert_eq!(first, 0x16);
    let more = tokio::time::timeout(Duration::from_millis(100), listener.accept());
    assert!(more.await.is_err(), "it was tried without");
}
#[tokio::test]
async fn requests_that_wait_together_hear_together_that_nobody_answers() {
    let server = Server::start(BETWEEN).await;
    let client = server.client();
    let all = tokio::join!(ask(&client), ask(&client), ask(&client));
    for ended in [all.0, all.1, all.2] {
        assert_eq!(ended.unwrap_err().kind, Kind::Transport);
    }
    assert_eq!(server.heard(), [was(true, PATH, false)]);
    server.is.store(ENCRYPTS, Ordering::SeqCst);
    ask(&client).await.unwrap();
}
#[tokio::test]
async fn a_connection_code_goes_encrypted_when_the_server_can() {
    let enroll = "/api/v1/agents/enroll";
    for (is, encrypted) in [(ENCRYPTS, true), (FROM_BEFORE, false), (KEYLESS, false)] {
        let server = Server::start(is).await;
        let address = format!("http://{}", server.address);
        let client = ApiClient::enrollment(&address).await.unwrap();
        let code = json!({"enrollment_code": "x"});
        let sent = client.way.request(Method::POST, enroll).await.unwrap();
        sent.body(code.to_string()).send().await.unwrap();
        let heard = server.heard();
        assert_eq!(heard.last(), Some(&was(encrypted, enroll, false)), "{is}");
    }
    let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    assert!(ApiClient::enrollment(&address).await.is_err());
}
