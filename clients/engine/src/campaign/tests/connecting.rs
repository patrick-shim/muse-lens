//! Connecting this computer by the address of the server alone.
use super::*;
use crate::{
    campaign::connecting::ask_to_connect,
    test_http::{Door, Observation},
    waiting::cancellation::Cancellation,
};
use muselens_core::computers::{
    connecting::parse_credential,
    numbers::{Numbers, sealed},
    server_identity::hash_of,
};
use std::sync::Mutex;

/// What the server knows of the computers.
#[derive(Default)]
struct Desk {
    /// Request, hash of its key and what it hears.
    asked: Vec<(String, String, &'static str)>,
    /// What a request hears that nobody answered yet.
    answers: &'static str,
    /// The computer that it became.
    agent: Uuid,
    /// The key that opens the server.
    known: Option<String>,
    /// The next replies, instead of an answer.
    away: usize,
    /// The key by which the owner sees the digits. Without it the server does not encrypt.
    key: Option<[u8; 32]>,
    offers: Vec<(Uuid, [u8; 32])>,
    /// It shows another number than the one that it chose.
    cheats: bool,
    digits: Option<String>,
}
impl Desk {
    fn reply(&mut self, seen: &Observation) -> Reply {
        if self.away > 0 {
            self.away -= 1;
            return Reply::Disconnect;
        }
        let token = seen
            .headers
            .get("authorization")
            .cloned()
            .unwrap_or_default();
        let token = token.trim_start_matches("Bearer ").to_owned();
        if seen.path.ends_with("/heartbeat") {
            let agent = self.agent.to_string();
            if self.known.as_ref() != Some(&token) || seen.headers["x-agent-id"] != agent {
                return Reply::Json(
                    401,
                    json!({"code":"invalid_agent_credential","message":"x"}),
                );
            }
            let now = "2026-12-28T00:00:00Z";
            return Reply::Json(
                200,
                json!({"agent_status":"online","protocol_version":1,"server_time":now}),
            );
        }
        if seen.path == "/api/v1/connections/offers" {
            assert!(token.is_empty() && self.key.is_some());
            let (offer, number) = (Uuid::new_v4(), [self.offers.len() as u8 + 1; 32]);
            self.offers.push((offer, number));
            let sealed = hex::encode(sealed(offer, &number));
            return Reply::Json(200, json!({"offer":{"offer":offer,"sealed":sealed}}));
        }
        let (request, key) = parse_credential(&token).unwrap();
        assert!(!seen.headers.contains_key("x-agent-id"));
        let hash = hex::encode(key.hash());
        if seen.path == "/api/v1/connections" {
            assert_eq!(seen.body["request_id"], request.to_string());
            assert_eq!(seen.body["key_sha256"], hash);
            assert!(!seen.body.to_string().contains(&token));
            // The server reads no more of a computer that it does not know.
            assert!(seen.body.to_string().len() < 8 * 1024);
            assert_eq!(seen.body["number"].is_null(), self.key.is_none());
            if !self.asked.iter().any(|(id, ..)| *id == request.to_string()) {
                self.asked
                    .push((request.to_string(), hash.clone(), "waiting"));
            }
        } else {
            assert_eq!(seen.path, format!("/api/v1/connections/{request}"));
        }
        let asked = self
            .asked
            .iter_mut()
            .find(|(id, ..)| *id == request.to_string());
        let Some((_, kept, state)) = asked else {
            return Reply::Json(200, json!({"state":"expired"}));
        };
        assert_eq!(*kept, hash);
        if seen.method == "DELETE" && *state != "accepted" {
            self.asked.retain(|(id, ..)| *id != request.to_string());
            return Reply::Json(200, json!({"state":"expired"}));
        }
        let state = std::mem::replace(
            state,
            if *state == "waiting" {
                self.answers
            } else {
                state
            },
        );
        if state == "accepted" {
            self.known = Some(token);
            return Reply::Json(200, json!({"state":state,"agent_id":self.agent}));
        }
        let mut reply = json!({"state":state});
        if let Some(server_key) = self.key.filter(|_| seen.method == "POST") {
            let offer = seen.body["number"]["offer"].as_str().unwrap();
            let (_, mut server) = *self
                .offers
                .iter()
                .find(|(id, _)| id.to_string() == offer)
                .unwrap();
            let numbers = Numbers {
                computer: hash_of(seen.body["number"]["number"].as_str().unwrap()).unwrap(),
                server,
                key: server_key,
            };
            self.digits = Some(numbers.digits(request, &key.hash()));
            server[0] ^= u8::from(self.cheats);
            reply["number"] = json!(hex::encode(server));
        }
        Reply::Json(200, reply)
    }
}
struct World {
    desk: Arc<Mutex<Desk>>,
    peer: Peer,
    parent: std::path::PathBuf,
    path: std::path::PathBuf,
    cancel: Cancellation,
    _folder: tempfile::TempDir,
}
impl World {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let parent = folder.path().canonicalize().unwrap().join("client");
        bootstrap::private_directory(&parent, true).unwrap();
        let desk = Arc::new(Mutex::new(Desk {
            answers: "accepted",
            agent: Uuid::new_v4(),
            ..Desk::default()
        }));
        let answering = desk.clone();
        let peer = Peer::answering(Uuid::nil(), move |seen| {
            answering.lock().unwrap().reply(seen)
        })
        .await;
        Self {
            desk,
            peer,
            path: parent.join("bootstrap.toml"),
            parent,
            cancel: Cancellation::default(),
            _folder: folder,
        }
    }
    /// `anew`: the owner asked for it now. The number that was shown, and how it ended.
    async fn asks(&self, anew: bool) -> (Option<String>, Result<u64>) {
        let (engine, app) = std::os::unix::net::UnixStream::pair().unwrap();
        app.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let (server, name) = (self.peer.origin.as_str(), "거실 Mac");
        let mut runtime = runtime();
        runtime.name = name.into();
        let ended = ask_to_connect(
            &self.path,
            &self.parent,
            &runtime,
            &pipe,
            anew.then_some(server),
            anew.then_some(name),
            &self.cancel,
        );
        let ended = ended.await.map(|told| told["enrollments"]);
        let mut told = vec![0; 65_536];
        let length = std::io::Read::read(&mut &app, &mut told).unwrap_or_default();
        let shown = std::str::from_utf8(&told[..length])
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|frame| frame["type"] == "connecting");
        (
            shown.map(|frame| frame["digits"].as_str().unwrap().to_owned()),
            ended,
        )
    }
    fn waits(&self) -> bool {
        ["json", "token", "stopped"]
            .into_iter()
            .any(|end| self.request(end).exists())
    }
    fn request(&self, end: &str) -> std::path::PathBuf {
        self.parent.join(format!("connection-request.{end}"))
    }
    /// The owner of this computer gives up after a moment. `meanwhile` happens right before.
    async fn gives_up(&self, meanwhile: impl FnOnce(&mut Desk)) -> Result<u64> {
        let gives_up = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            meanwhile(&mut self.desk());
            std::fs::write(self.request("stopped"), "").unwrap();
            self.cancel.cancel();
        };
        tokio::join!(self.asks(true), gives_up).0.1
    }
    /// With a server that encrypts.
    async fn encrypted() -> (Self, Door) {
        let mut world = Self::new().await;
        let door = Door::before(&world.peer.origin).await;
        world.peer.origin = door.origin.clone();
        world.desk().key = Some(door.new_key());
        (world, door)
    }
    fn again(self) -> Self {
        Self {
            cancel: Cancellation::default(),
            ..self
        }
    }
    fn desk(&self) -> std::sync::MutexGuard<'_, Desk> {
        self.desk.lock().unwrap()
    }
    fn works(&self) {
        let connection = bootstrap::load(&self.path).unwrap();
        let desk = self.desk();
        assert_eq!(connection.control_plane.agent_id, desk.agent);
        assert_eq!(connection.control_plane.api_url, self.peer.origin);
        assert_eq!(Some(bootstrap::token(&connection).unwrap()), desk.known);
        assert!(!self.waits());
    }
}

#[tokio::test]
async fn the_address_alone_connects_once_the_owner_accepted() {
    let world = World::new().await;
    let (digits, ended) = world.asks(true).await;
    assert_eq!(ended.unwrap(), 1);
    assert!(digits.is_some_and(|digits| digits.len() == 6));
    world.works();
    // Asking once more, also at another address of the same server, changes nothing.
    assert_eq!(world.asks(true).await.1.unwrap(), 0);
    assert_eq!(world.desk().asked.len(), 1);
    // The owner took it out: it comes with another key, and never gives up the old one before.
    world.desk().known = None;
    world.desk().answers = "declined";
    let before = std::fs::read(world.parent.join("agent.token")).unwrap();
    assert_eq!(
        world.asks(true).await.1.unwrap_err().kind,
        Kind::ConnectionDeclined
    );
    assert_eq!(
        std::fs::read(world.parent.join("agent.token")).unwrap(),
        before
    );
    assert!(!world.waits());
    world.desk().answers = "accepted";
    world.desk().agent = Uuid::new_v4();
    assert_eq!(world.asks(true).await.1.unwrap(), 1);
    world.works();
    assert_eq!(world.desk().asked.len(), 3);
}

#[tokio::test]
async fn the_digits_are_those_of_the_encrypted_connection() {
    let (world, _door) = World::encrypted().await;
    let (digits, ended) = world.asks(true).await;
    assert_eq!(ended.unwrap(), 1);
    assert!(digits.is_some());
    assert_eq!(digits, world.desk().digits);
    // Nothing went out before the offer.
    let first = world.peer.observed.lock().unwrap()[0].path.clone();
    assert_eq!(first, "/api/v1/connections/offers");

    // Somebody between has another key, so its digits are not those of the owner.
    let (world, _door) = World::encrypted().await;
    world.desk().key = Some([9; 32]);
    let (digits, _) = world.asks(true).await;
    assert!(digits.is_some());
    assert_ne!(digits, world.desk().digits);

    // Whoever chooses its number afterwards gets no digits at all.
    let (world, _door) = World::encrypted().await;
    world.desk().cheats = true;
    let (digits, ended) = world.asks(true).await;
    assert_eq!(digits, None);
    assert_eq!(ended.unwrap_err().kind, Kind::ConnectionExpired);
}
#[tokio::test]
async fn an_encrypted_request_goes_on_only_with_the_same_server() {
    let left = async || {
        let (world, door) = World::encrypted().await;
        world.desk().answers = "waiting";
        let closes = async {
            tokio::time::sleep(Duration::from_millis(800)).await;
            world.cancel.cancel();
        };
        let ((digits, _), ()) = tokio::join!(world.asks(true), closes);
        world.desk().answers = "accepted";
        (digits, world.again(), door)
    };
    let (digits, world, _door) = left().await;
    assert_eq!(world.asks(false).await.0, digits);
    world.works();
    assert_eq!(world.desk().offers.len(), 1);

    // It has another key by now, or went back to a version from before. An app that goes on by
    // itself says that the request ended, and whoever presses again gets a new one.
    for back in [false, true] {
        for anew in [false, true] {
            let (digits, world, door) = left().await;
            let key = (!back).then(|| door.new_key());
            if back {
                door.goes_back();
            }
            world.desk().key = key;
            let (now, ended) = world.asks(anew).await;
            if anew {
                assert_eq!(ended.unwrap(), 1, "{back}");
                assert!(now.is_some() && now != digits);
                world.works();
            } else {
                assert_eq!(
                    (now, ended.unwrap_err().kind),
                    (None, Kind::ConnectionExpired)
                );
                assert!(!world.waits());
            }
        }
    }
}

/// The digits on this screen are no longer those of the server then.
#[tokio::test]
async fn a_request_ends_when_its_server_goes_back_while_it_waits() {
    let (world, door) = World::encrypted().await;
    world.desk().answers = "waiting";
    let changes = async {
        tokio::time::sleep(Duration::from_millis(800)).await;
        door.goes_back();
    };
    let ((digits, ended), ()) = tokio::join!(world.asks(true), changes);
    assert!(digits.is_some());
    assert_eq!(ended.unwrap_err().kind, Kind::ConnectionExpired);
    assert!(!world.waits());
}

/// The app is closed while it waits, or the computer goes out between two files.
#[tokio::test]
async fn an_app_that_starts_again_goes_on_with_the_same_request() {
    let world = World::new().await;
    world.desk().answers = "waiting";
    let cancel = world.cancel.clone();
    let stops = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancel.cancel();
    });
    let (first, ended) = world.asks(true).await;
    stops.await.unwrap();
    assert_eq!(ended.unwrap_err().kind, Kind::Stopped);
    assert!(world.waits() && !world.path.exists());

    // The server starts again meanwhile, too.
    let world = World {
        cancel: Cancellation::default(),
        ..world
    };
    world.desk().answers = "accepted";
    let kept = ["connection-request.json", "connection-request.token"]
        .map(|file| (file, std::fs::read(world.parent.join(file)).unwrap()));
    let (again, ended) = world.asks(false).await;
    assert_eq!(ended.unwrap(), 1);
    assert_eq!(first, again);
    assert_eq!(world.desk().asked.len(), 1);
    world.works();

    // It went out after the first file, with the request still there.
    for lost in ["agent.token", "bootstrap.toml"] {
        for (file, bytes) in &kept {
            bootstrap::atomic_private(&world.parent.join(file), bytes, true).unwrap();
        }
        bootstrap::remove_private(&world.parent.join(lost)).unwrap();
        assert_eq!(world.asks(false).await.1.unwrap(), 1, "{lost}");
        world.works();
    }
    // It went out before it cleared the request away.
    for (file, bytes) in &kept {
        bootstrap::atomic_private(&world.parent.join(file), bytes, true).unwrap();
    }
    assert_eq!(world.asks(false).await.1.unwrap(), 0);
    world.works();
    assert_eq!(world.desk().asked.len(), 1);
}

#[tokio::test]
async fn a_request_that_ended_is_told_once_and_asked_anew() {
    for (state, kind) in [
        ("expired", Kind::ConnectionExpired),
        ("full", Kind::ConnectionsFull),
        ("refused", Kind::ConnectionExpired),
    ] {
        let world = World::new().await;
        world.desk().answers = state;
        assert_eq!(world.asks(true).await.1.unwrap_err().kind, kind);
        assert!(!world.waits() && !world.path.exists());
    }
    // It expired while the app was closed. Whoever presses again does not hear of that.
    let world = World::new().await;
    world.desk().answers = "waiting";
    world.cancel.cancel();
    // Cancelled before it asked, or while it waits.
    let _ = world.asks(true).await;
    let world = World {
        cancel: Cancellation::default(),
        ..world
    };
    for asked in &mut world.desk().asked {
        asked.2 = "expired";
    }
    world.desk().answers = "accepted";
    assert_eq!(world.asks(true).await.1.unwrap(), 1);
    world.works();
}

#[tokio::test]
async fn giving_up_takes_the_request_back_on_both_sides() {
    let world = World::new().await;
    world.desk().answers = "waiting";
    let ended = world.gives_up(|_| ()).await;
    assert_eq!(ended.unwrap_err().kind, Kind::Stopped);
    assert_eq!(world.desk().asked, []);
    assert!(!world.waits() && !world.path.exists());

    // The server cannot be told. Its key is gone, so nothing can come of an answer.
    let world = world.again();
    let ended = world.gives_up(|desk| desk.away = 100).await;
    assert_eq!(ended.unwrap_err().kind, Kind::Stopped);
    assert!(!world.waits() && !world.path.exists());
    world.desk().away = 0;

    // The owner of the server was faster.
    let world = world.again();
    world.desk().asked.clear();
    let ended = world.gives_up(|desk| desk.asked[0].2 = "accepted").await;
    assert_eq!(ended.unwrap(), 1);
    world.works();

    // The power went before the server was told: the next start does it.
    let world = World::new().await;
    world.desk().answers = "waiting";
    let closes = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        world.cancel.cancel();
    };
    let _ = tokio::join!(world.asks(true), closes);
    std::fs::write(world.request("stopped"), "").unwrap();
    let world = world.again();
    let ended = world.asks(false).await.1;
    assert_eq!(ended.unwrap_err().kind, Kind::Stopped);
    assert!(!world.waits() && world.desk().asked.is_empty());
}

#[tokio::test]
async fn a_request_that_is_too_old_is_told_and_one_for_another_server_is_taken_back() {
    let left = async || {
        let world = World::new().await;
        world.desk().answers = "waiting";
        let closes = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            world.cancel.cancel();
        };
        let _ = tokio::join!(world.asks(true), closes);
        world.again()
    };
    let ages = |world: &World| {
        let asked = std::fs::File::options()
            .append(true)
            .open(world.request("json"))
            .unwrap();
        let then = std::time::SystemTime::now() - Duration::from_secs(660);
        asked.set_modified(then).unwrap();
    };
    // Whoever hears nothing cannot know that it is over, and asks again later.
    for (away, kind) in [(0, Kind::ConnectionExpired), (100, Kind::Transport)] {
        let world = left().await;
        ages(&world);
        world.desk().away = away;
        let (digits, ended) = world.asks(false).await;
        assert_eq!(digits, None);
        assert_eq!(ended.unwrap_err().kind, kind);
        assert_eq!(world.waits(), away > 0);
    }
    // It was accepted in time, while the app was closed.
    let world = left().await;
    ages(&world);
    world.desk().asked[0].2 = "accepted";
    assert_eq!(world.asks(false).await.1.unwrap(), 1);
    world.works();

    let old = left().await;
    let new = World::new().await;
    for end in ["json", "token"] {
        std::fs::copy(old.request(end), new.request(end)).unwrap();
    }
    assert_eq!(new.asks(true).await.1.unwrap(), 1);
    assert!(old.desk().asked.is_empty());
}

#[tokio::test]
async fn a_server_that_is_away_is_asked_on_and_an_older_one_says_so() {
    let world = World::new().await;
    // Nothing is given up when nobody answers the first question.
    world.desk().away = 100;
    assert_eq!(world.asks(true).await.1.unwrap_err().kind, Kind::Transport);
    assert!(world.waits());
    world.desk().away = 0;
    let desk = world.desk.clone();
    world.desk().answers = "waiting";
    let accepts = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut desk = desk.lock().unwrap();
        desk.away = 1;
        desk.answers = "accepted";
        desk.asked[0].2 = "accepted";
    });
    assert_eq!(world.asks(true).await.1.unwrap(), 1);
    accepts.await.unwrap();
    world.works();
    assert_eq!(world.desk().asked.len(), 1);

    let world = World::new().await;
    let older = Peer::answering(Uuid::nil(), |_| {
        Reply::Json(404, json!({"code":"route_not_found","message":"x"}))
    })
    .await;
    let world = World {
        peer: older,
        ..world
    };
    assert_eq!(
        world.asks(true).await.1.unwrap_err().kind,
        Kind::ServerTooOld
    );
}

/// The computers that are connected today have a key of the way before.
#[tokio::test]
async fn a_computer_with_a_key_of_before_stays_connected() {
    let world = World::new().await;
    let agent = world.desk().agent;
    let key = format!("iga1.{agent}.{}", "f".repeat(48));
    world.desk().known = Some(key.clone());
    let token_file = world.parent.join("agent.token");
    bootstrap::write_token(&token_file, &key).unwrap();
    let connection = Bootstrap {
        bootstrap_version: 1,
        control_plane: ControlPlane {
            api_url: world.peer.origin.clone(),
            agent_id: agent,
            token_file,
        },
    };
    crate::campaign::enrollment::keep(&world.path, connection).unwrap();
    for anew in [false, true] {
        assert_eq!(world.asks(anew).await.1.unwrap(), 0);
        world.works();
    }
    // The server is found at another address. Nobody has to accept anything there.
    let mut gone = bootstrap::load(&world.path).unwrap();
    gone.control_plane.api_url = "http://127.0.0.1:9".into();
    crate::campaign::enrollment::keep(&world.path, gone).unwrap();
    assert_eq!(world.asks(true).await.1.unwrap(), 0);
    world.works();
    assert!(world.desk().asked.is_empty());
}

/// A server that is somewhere else for a moment, or says what this app cannot read, says nothing
/// about the request.
#[tokio::test]
async fn a_last_look_that_tells_nothing_keeps_the_request() {
    let world = World::new().await;
    world.desk().answers = "waiting";
    let closes = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        world.cancel.cancel();
    };
    let _ = tokio::join!(world.asks(true), closes);
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(86_400);
    let file = std::fs::File::options()
        .write(true)
        .open(world.request("json"))
        .unwrap();
    file.set_modified(long_ago).unwrap();
    for asked in &mut world.desk().asked {
        asked.2 = "of_tomorrow";
    }
    let world = world.again();
    let ended = world.asks(false).await.1.unwrap_err();
    assert!(ended.is_unread() && world.waits(), "{ended}");
    for asked in &mut world.desk().asked {
        asked.2 = "expired";
    }
    let ended = world.asks(false).await.1.unwrap_err();
    assert_eq!(ended.kind, Kind::ConnectionExpired);
    assert!(!world.waits());
}
