//! Ignored, explicitly socket-gated. A computer asks to be connected, the owner accepts it,
//! and its key opens the server from then on. A computer with a key of before stays connected.
use muselens_core::{
    ErrorKind,
    computers::board::{Asker, ComputerBoard as _},
    computers::connecting::{
        ComputerDesk, ConnectionDesk, ConnectionKey, machine_hash, six_digits,
    },
    computers::numbers::Numbers,
    computers::server_identity::{ComputerKeys as _, stored_hash},
    contracts::{
        agents::{AgentHeartbeatRequest, EnrollmentRequest, EnrollmentRequestOsName},
        computers::{ConnectedComputer, ConnectionAsk, ConnectionState, NumberSaid},
        orders::{ComputerOrder, ComputerStands, GivenOrder, OrderEnded, OrderState, SayState},
    },
    services::control::{AgentAdministration, Agents, AuthenticationMode},
};
use muselens_postgres::computers::{
    agents::{AgentAdministrationRepository, AgentRepository},
    board::SharedBoard,
    connections::Connections,
};
use serde_json::json;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use uuid::Uuid;

/// Both tests count who waits, in the same database.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn fixture() -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("muselens_runtime")
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .unwrap()
}
/// A computer that asks, with the key it keeps.
struct Asking {
    request: Uuid,
    key: ConnectionKey,
    asked: ConnectionAsk,
}
fn asking(name: &str, number: u8) -> Asking {
    let (request, key) = (Uuid::new_v4(), ConnectionKey::new([number; 32]));
    let asked = ConnectionAsk {
        request_id: request,
        key_sha256: hex::encode(key.hash()),
        name: name.into(),
        os_name: "macos".into(),
        app_version: "1".into(),
        protocol_version: 1,
        capabilities: json!({}),
        number: None,
    };
    Asking {
        request,
        key,
        asked,
    }
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_computer_asks_and_is_connected_once_the_owner_accepted() {
    use ConnectionState::*;
    let _alone = ALONE.lock().await;
    let pool = fixture().await;
    let desk = Connections::new(pool.clone());
    let agents = AgentRepository::new(pool.clone(), 1, vec![7; 32]).unwrap();
    let owner = AgentAdministrationRepository::new(pool.clone());
    let opens = async |agent: Uuid, token: &str| {
        let tried = agents.authenticate_agent(agent, token, AuthenticationMode::RecordUse);
        match tried.await {
            Ok(known) => known.id == agent,
            Err(error) => {
                assert_eq!(error.kind, ErrorKind::Unauthorized);
                false
            }
        }
    };
    let state = async |of: &Asking| {
        let reply = desk.state(of.request, &of.key.hash()).await.unwrap();
        (reply.state, reply.agent_id)
    };

    // This is how the computers came that are connected today.
    let code = owner
        .create_enrollment_code("owner", None, 5)
        .await
        .unwrap();
    let with_code = EnrollmentRequest {
        enrollment_code: code,
        // The way of before knows such names only.
        name: "Living room".into(),
        os_name: EnrollmentRequestOsName::Macos,
        app_version: "1".into(),
        protocol_version: 1,
        capabilities: json!({}),
    };
    let before = agents
        .enroll_agent(&with_code, Uuid::new_v4())
        .await
        .unwrap();
    assert!(before.agent_token.starts_with("iga1."));
    assert!(opens(before.agent_id, &before.agent_token).await);

    let one = asking("living room\u{202e}", 1);
    for _ in 0..2 {
        assert_eq!(desk.ask(&one.asked, None).await.unwrap().state, Waiting);
    }
    // Whoever has another key does not hear anything of it.
    assert_eq!(
        desk.state(one.request, &[9; 32]).await.unwrap().state,
        Expired
    );
    let (waiting, _) = desk.computers().await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].digits, six_digits(one.request, &one.key.hash()));
    assert_eq!(waiting[0].name, "living room");
    assert_eq!(waiting[0].known.as_ref().unwrap().id, before.agent_id);
    // Not before the owner answered.
    let key = one.key.credential(one.request);
    assert!(!opens(before.agent_id, &key).await);
    assert!(!opens(one.request, &key).await);

    // Another computer of the same name. The one of before stays connected.
    let added = desk.accept(one.request, None, "owner").await.unwrap();
    assert_eq!(
        desk.accept(one.request, None, "owner").await.unwrap(),
        added
    );
    assert_eq!(state(&one).await, (Accepted, Some(added)));
    assert_ne!(added, before.agent_id);
    assert!(opens(added, &key).await && opens(before.agent_id, &before.agent_token).await);
    // The server vouches for itself with the keys that open something now.
    let kept = desk.stored(before.agent_id).await.unwrap();
    assert_eq!(kept, [stored_hash(&before.agent_token)]);
    assert_eq!(desk.stored(added).await.unwrap(), [stored_hash(&key)]);
    assert!(desk.stored(one.request).await.unwrap().is_empty());
    assert!(!opens(before.agent_id, &key).await);
    let ended = desk.decline(one.request, "owner").await.unwrap_err();
    assert_eq!(ended.code, "connection_request_ended");
    let named = async |id: Uuid| -> Option<ConnectedComputer> {
        let (_, computers) = desk.computers().await.unwrap();
        computers.into_iter().find(|computer| computer.id == id)
    };
    assert_eq!(named(added).await.unwrap().name, "living room 2");

    // The computer of before comes back without its files. Only its new key counts then.
    owner
        .revoke_agent(before.agent_id, Default::default(), "owner")
        .await
        .unwrap();
    assert!(!opens(before.agent_id, &before.agent_token).await);
    assert!(!named(before.agent_id).await.unwrap().connected);
    let two = asking("Living room", 2);
    desk.ask(&two.asked, None).await.unwrap();
    let nobody = desk.accept(two.request, Some(Uuid::nil()), "owner").await;
    assert_eq!(nobody.unwrap_err().kind, ErrorKind::NotFound);
    let same = desk
        .accept(two.request, Some(before.agent_id), "owner")
        .await
        .unwrap();
    assert_eq!(same, before.agent_id);
    assert!(named(same).await.unwrap().connected);
    assert!(opens(same, &two.key.credential(two.request)).await);
    assert!(!opens(same, &before.agent_token).await);
    // Disconnecting ends the key at once, and its request opens nothing any more.
    owner
        .revoke_agent(same, Default::default(), "owner")
        .await
        .unwrap();
    assert!(!opens(same, &two.key.credential(two.request)).await);
    assert_eq!(state(&two).await, (Refused, None));

    let three = asking("거실 PC", 3);
    desk.ask(&three.asked, None).await.unwrap();
    desk.decline(three.request, "owner").await.unwrap();
    assert_eq!(state(&three).await, (Declined, None));
    assert_eq!(desk.ask(&three.asked, None).await.unwrap().state, Declined);
    assert!(desk.accept(three.request, None, "owner").await.is_err());

    // The computer gives up. Nobody can accept it any more, and one that was accepted stays.
    let four = asking("PC", 4);
    desk.ask(&four.asked, None).await.unwrap();
    let wrong = desk.withdraw(four.request, &three.key.hash()).await;
    assert_eq!(wrong.unwrap().state, Expired);
    assert_eq!(state(&four).await, (Waiting, None));
    let gone = desk.withdraw(four.request, &four.key.hash()).await.unwrap();
    assert_eq!(gone.state, Expired);
    assert!(desk.computers().await.unwrap().0.is_empty());
    assert!(desk.accept(four.request, None, "owner").await.is_err());
    let late = desk.withdraw(one.request, &one.key.hash()).await.unwrap();
    assert_eq!((late.state, late.agent_id), (Accepted, Some(added)));
    assert!(opens(added, &key).await);

    // Five wait at once. One that nobody answered makes room for the next.
    let many: Vec<_> = (10..16).map(|number| asking("PC", number)).collect();
    for (number, one) in many.iter().enumerate() {
        let expected = if number < 5 { Waiting } else { Full };
        assert_eq!(desk.ask(&one.asked, None).await.unwrap().state, expected);
    }
    sqlx::query("UPDATE library.clients SET expires_at=clock_timestamp() WHERE id=$1")
        .bind(many[0].request)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(state(&many[0]).await, (Expired, None));
    assert!(desk.accept(many[0].request, None, "owner").await.is_err());
    assert_eq!(desk.ask(&many[5].asked, None).await.unwrap().state, Waiting);
    for one in &many[1..] {
        desk.decline(one.request, "owner").await.unwrap();
    }
    assert!(desk.computers().await.unwrap().0.is_empty());
    let told: Vec<String> = sqlx::query_scalar(
        "SELECT detail->>'action' FROM library.events WHERE event_type='audit' AND detail->>'action' IN('agent.accept','agent.decline') ORDER BY id LIMIT 3",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(told, ["agent.accept", "agent.accept", "agent.accept"]);
    pool.close().await;
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_machine_that_was_wiped_goes_on_as_the_computer_that_it_was() {
    let _alone = ALONE.lock().await;
    let pool = fixture().await;
    let desk = Connections::new(pool.clone());
    let owner = AgentAdministrationRepository::new(pool.clone());
    let machine =
        |number: u128| json!({"machine": machine_hash(&Uuid::from_u128(number).to_string())});
    let connects = async |name: &str, key: u8, number: u128, same: Option<Uuid>| {
        let mut one = asking(name, key);
        one.asked.capabilities = machine(number);
        desk.ask(&one.asked, None).await.unwrap();
        let (waiting, _) = desk.computers().await.unwrap();
        let waiting = waiting.into_iter().find(|asks| asks.request == one.request);
        let known = waiting.unwrap().known;
        (
            desk.accept(one.request, same, "owner").await.unwrap(),
            known,
            one.request,
        )
    };
    let ago = async |minutes: i32| {
        sqlx::query(
            "UPDATE library.clients SET last_seen_at=clock_timestamp()-make_interval(mins=>$1)
             WHERE kind IN ('desktop','credential')",
        )
        .bind(minutes)
        .execute(&pool)
        .await
        .unwrap();
    };
    let named = async |id: Uuid| {
        let (_, computers) = desk.computers().await.unwrap();
        let mut one = computers.into_iter().filter(|computer| computer.id == id);
        one.next().unwrap()
    };
    let count = async || desk.computers().await.unwrap().1.len();

    let (mac, known, first) = connects("Wiped", 41, 7_001, None).await;
    assert!(known.is_none());
    // Its new system gave it another name, and nobody has to say that it is the same.
    ago(30).await;
    let all = count().await;
    let (again, known, second) = connects("Fresh", 42, 7_001, None).await;
    assert_eq!((again, known.unwrap().same_machine), (mac, true));
    assert_eq!(
        (count().await, named(mac).await.name.as_str()),
        (all, "Fresh")
    );
    // Only the new key opens anything.
    let revoked: Vec<bool> = sqlx::query_scalar(
        "SELECT revoked_at IS NOT NULL FROM library.clients WHERE id IN ($1,$2) ORDER BY id=$2",
    )
    .bind(first)
    .bind(second)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(revoked, [true, false]);
    // A press that comes twice does not end what goes on by now.
    assert_eq!(desk.accept(second, None, "owner").await.unwrap(), mac);
    assert!(named(mac).await.connected);

    // It runs, so this is a copy of a virtual machine and another computer.
    sqlx::query("UPDATE library.clients SET last_seen_at=clock_timestamp() WHERE id=$1")
        .bind(second)
        .execute(&pool)
        .await
        .unwrap();
    let (copy, known, _) = connects("Copy", 43, 7_001, None).await;
    assert_ne!(copy, mac);
    assert!(known.is_none());

    a_number_binds_the_digits_to_the_key_of_the_server(&pool).await;
    // One that was disconnected before is known as well.
    owner
        .revoke_agent(mac, Default::default(), "owner")
        .await
        .unwrap();
    owner
        .revoke_agent(copy, Default::default(), "owner")
        .await
        .unwrap();
    assert!(desk.stored(copy).await.unwrap().is_empty());
    ago(30).await;
    let (back, ..) = connects("Fresh", 44, 7_001, None).await;
    assert!(back == mac || back == copy);

    // Another machine takes the place of one that was sold, also under its own name.
    let (new, known, _) = connects("Bought", 45, 7_002, Some(back)).await;
    assert_eq!((new, known.is_none()), (back, true));
    assert_eq!(named(back).await.name, "Bought");
    a_computer_with_the_name_of_an_earlier_app_gets_its_own(&pool).await;
    a_computer_gets_another_name_and_leaves_by_itself(&pool).await;
    what_one_process_hears_the_other_knows(&pool).await;
}

/// Not a test of its own: the one before counts the computers.
async fn a_number_binds_the_digits_to_the_key_of_the_server(pool: &PgPool) {
    use ConnectionState::*;
    let desk = Connections::new(pool.clone());
    let mut one = asking("Bound", 77);
    // What it says there itself does not count.
    one.asked.capabilities = json!({"connecting": ["00", "00", "00"]});
    one.asked.number = Some(NumberSaid {
        offer: Uuid::new_v4(),
        number: hex::encode([1; 32]),
    });
    // The offer is gone: it asks anew.
    assert_eq!(desk.ask(&one.asked, None).await.unwrap().state, Expired);
    let mut numbers = Numbers {
        computer: [1; 32],
        server: [2; 32],
        key: [3; 32],
    };
    let digits = numbers.digits(one.request, &one.key.hash());
    // The answer was lost, and then the server started again. A second number changes nothing.
    for again in [0, 1, 2] {
        numbers.server = [2 + again; 32];
        let given = (again < 2).then_some(&numbers);
        let reply = desk.ask(&one.asked, given).await.unwrap();
        assert_eq!(reply.state, Waiting);
        assert_eq!(reply.number, Some(hex::encode([2; 32])));
    }
    let (waiting, _) = desk.computers().await.unwrap();
    let shown = waiting.iter().find(|it| it.request == one.request).unwrap();
    assert_eq!(shown.digits, digits);
    // An app that knows no encryption still gets the digits that it can work out.
    let mut two = asking("Plain", 78);
    two.asked.capabilities = json!({"connecting": ["00", "00", "00"]});
    let reply = desk.ask(&two.asked, None).await.unwrap();
    assert_eq!((reply.state, reply.number), (Waiting, None));
    let (waiting, _) = desk.computers().await.unwrap();
    let shown = waiting.iter().find(|it| it.request == two.request).unwrap();
    assert_eq!(shown.digits, six_digits(two.request, &two.key.hash()));
    for one in [one, two] {
        desk.withdraw(one.request, &one.key.hash()).await.unwrap();
    }
}
/// As the one before.
async fn a_computer_with_the_name_of_an_earlier_app_gets_its_own(pool: &PgPool) {
    let desk = Connections::new(pool.clone());
    let owner = AgentAdministrationRepository::new(pool.clone());
    let agents = AgentRepository::new(pool.clone(), 1, vec![7; 32]).unwrap();
    let connected = async |name: &str| {
        let code = owner.create_enrollment_code("owner", None, 5).await;
        let request = EnrollmentRequest {
            enrollment_code: code.unwrap(),
            name: name.into(),
            os_name: EnrollmentRequestOsName::Windows,
            app_version: "1".into(),
            protocol_version: 1,
            capabilities: json!({}),
        };
        let enrolled = agents.enroll_agent(&request, Uuid::new_v4()).await;
        enrolled.unwrap().agent_id
    };
    let says = async |id: Uuid, name: &str| {
        let beat = AgentHeartbeatRequest {
            app_version: "1".into(),
            protocol_version: 1,
            capabilities: json!({"computer_name": name}),
        };
        agents
            .heartbeat_agent(id, &beat, Uuid::new_v4())
            .await
            .unwrap();
        let (_, computers) = desk.computers().await.unwrap();
        let one = computers.into_iter().find(|computer| computer.id == id);
        one.unwrap().name
    };
    let first = connected("This Windows PC").await;
    let second = connected("This Windows PC").await;
    let chosen = connected("Chosen by the owner").await;
    assert_eq!(says(first, "\u{202e} ").await, "This Windows PC");
    assert_eq!(says(first, "DEMO-PC").await, "DEMO-PC");
    // Another machine of the same name is told apart.
    assert_eq!(says(second, "demo-pc").await, "demo-pc 2");
    // Only a name that says nothing is replaced.
    assert_eq!(says(first, "OTHER-PC").await, "DEMO-PC");
    assert_eq!(says(chosen, "DEMO-3").await, "Chosen by the owner");
    // One that collects nothing sends no heartbeat, and is still seen to have a new version.
    agents.agent_runs(chosen, "0.00.55").await.unwrap();
    let (_, computers) = desk.computers().await.unwrap();
    let version = |id: Uuid| {
        let one = computers.iter().find(|computer| computer.id == id);
        one.unwrap().app_version.clone()
    };
    assert_eq!(
        (version(chosen), version(first)),
        ("0.00.55".into(), "1".into())
    );
}

/// Not a test of its own, as the one before.
async fn a_computer_gets_another_name_and_leaves_by_itself(pool: &PgPool) {
    let desk = Connections::new(pool.clone());
    let owner = AgentAdministrationRepository::new(pool.clone());
    let agents = AgentRepository::new(pool.clone(), 1, vec![7; 32]).unwrap();
    let connects = async |name: &str, number: u8| {
        let mut one = asking(name, number);
        let machine = machine_hash(&Uuid::from_u128(8_000).to_string());
        if number > 71 {
            one.asked.capabilities = json!({"machine": machine});
        }
        desk.ask(&one.asked, None).await.unwrap();
        let computer = desk.accept(one.request, None, "owner").await.unwrap();
        (computer, one.key.credential(one.request))
    };
    let called = async |id: Uuid| {
        let (_, computers) = desk.computers().await.unwrap();
        let one = computers.into_iter().find(|one| one.id == id).unwrap();
        (one.name, one.connected)
    };
    let (other, _) = connects("Study", 71).await;
    let (own, key) = connects("Desk", 72).await;
    let itself = own.to_string();

    let given = owner.name_agent(own, "  Kitchen \u{202e} Mac ", "owner");
    assert_eq!(given.await.unwrap(), "Kitchen Mac");
    let by_itself = owner.name_agent(own, "Desk 2", &itself).await.unwrap();
    assert_eq!(called(own).await, (by_itself, true));
    // The same once more changes nothing and leaves no trace.
    owner.name_agent(own, "Desk 2", &itself).await.unwrap();
    // In other letters it is still the name of the other one, also when that one is gone.
    for wrong in ["STUDY", "This Mac", " \u{200b} "] {
        assert!(owner.name_agent(own, wrong, &itself).await.is_err());
    }
    owner
        .revoke_agent(other, Default::default(), "owner")
        .await
        .unwrap();
    let taken = owner.name_agent(own, "study", &itself).await.unwrap_err();
    assert_eq!(taken.kind, ErrorKind::Conflict);
    let nobody = owner.name_agent(Uuid::new_v4(), "Nobody", "owner").await;
    assert_eq!(nobody.unwrap_err().kind, ErrorKind::NotFound);
    assert_eq!(called(own).await, ("Desk 2".into(), true));

    owner
        .revoke_agent(own, Default::default(), &itself)
        .await
        .unwrap();
    let opens = agents.authenticate_agent(own, &key, AuthenticationMode::RecordUse);
    assert_eq!(opens.await.err().unwrap().kind, ErrorKind::Unauthorized);
    assert!(!called(own).await.1);
    // Who did it stays known.
    let told: Vec<(String, String)> = sqlx::query_as(
        "SELECT detail->>'action',detail->>'actor_type' FROM library.events
         WHERE event_type='audit' AND detail->>'target_id'=$1 AND detail->>'action'<>'agent.accept' ORDER BY id",
    )
    .bind(&itself)
    .fetch_all(pool)
    .await
    .unwrap();
    let told: Vec<_> = told.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(
        told,
        [
            ("agent.rename", "admin"),
            ("agent.rename", "agent"),
            ("agent.revoke", "agent")
        ]
    );
    // It comes back as the computer that it was.
    let (back, _) = connects("Desk 2", 73).await;
    assert_eq!((back, called(own).await), (own, ("Desk 2".into(), true)));
}

/// The apps speak to one process of the server and its owner to another. Both know the same.
async fn what_one_process_hears_the_other_knows(pool: &PgPool) {
    let (apps, first) = SharedBoard::new(pool.clone());
    let (screens, second) = SharedBoard::new(pool.clone());
    let listening = [tokio::spawn(first), tokio::spawn(second)];
    let computer = Uuid::new_v4();
    let says = |ended| SayState {
        stands: ComputerStands::Working,
        words: "받는 중".into(),
        takes: vec![ComputerOrder::Pause],
        work: None,
        ended,
    };
    let until = async |there: &dyn Fn() -> bool| {
        for _ in 0..100 {
            // It speaks again and again, as the first word may come before anybody listens.
            apps.say(computer, says(None)).await.unwrap();
            if there() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the other process never heard of it");
    };
    until(&|| screens.said(computer).is_some()).await;
    assert_eq!(screens.mark(), apps.mark());

    let id = Uuid::new_v4();
    let order = ComputerOrder::Pause;
    for _ in 0..2 {
        // The same request again is the same order.
        let asked = screens.order(computer, id, order, Asker::Owner("owner"));
        asked.await.unwrap();
    }
    until(&|| apps.last_order(computer).is_some()).await;
    let given = apps.say(computer, says(None)).await.unwrap();
    assert_eq!(given, Some(GivenOrder { id, order }));
    let ended = OrderEnded {
        id,
        done: true,
        words: None,
    };
    assert_eq!(apps.say(computer, says(Some(ended))).await.unwrap(), None);
    until(&|| screens.last_order(computer).unwrap().state == OrderState::Done).await;
    let told: Vec<String> = sqlx::query_scalar(
        "SELECT concat_ws(' ',detail->>'actor_type',detail->'detail'->>'order') FROM library.events
         WHERE event_type='audit' AND detail->>'action'='agent.order' AND detail->>'target_id'=$1",
    )
    .bind(computer.to_string())
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(told, ["admin pause"]);
    listening.iter().for_each(tokio::task::JoinHandle::abort);
}
