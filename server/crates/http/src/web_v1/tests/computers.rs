//! Who may answer a computer that asks to be connected, and what its own side is told.
use super::*;
use crate::{
    api::{ConnectionsState, connections_router},
    web_v1::{ComputersState, OwnComputer, computer_routes, own_computer_router},
};
use muselens_core::{
    collection::chosen::Leaves,
    computers::{
        board::{Board, News, news_of},
        connecting::{ComputerDesk, ConnectionDesk, ConnectionKey, request_ended},
        numbers::{Numbers, Offers},
    },
    contracts::computers::{
        ConnectedComputer, ConnectionAsk, ConnectionReply, ConnectionState, WaitingComputer,
    },
    services::control::{AgentAdministration, AgentRecord},
};

#[derive(Default)]
struct Desk(Mutex<Vec<String>>, std::sync::atomic::AtomicBool);
impl Desk {
    fn call(&self, call: String) {
        self.0.lock().unwrap().push(call);
    }
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}
#[async_trait]
impl ComputerDesk for Desk {
    async fn computers(&self) -> Result<(Vec<WaitingComputer>, Vec<ConnectedComputer>)> {
        self.call("look".into());
        Ok(Default::default())
    }
    async fn accept(&self, request: Uuid, same: Option<Uuid>, who: &str) -> Result<Uuid> {
        self.call(format!("accept {request} {} {who}", same.is_some()));
        Ok(request)
    }
    async fn decline(&self, request: Uuid, who: &str) -> Result<()> {
        self.call(format!("decline {request} {who}"));
        Err(request_ended())
    }
}
#[async_trait]
impl AgentAdministration for Desk {
    async fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        unreachable!()
    }
    async fn create_enrollment_code(&self, _: &str, _: Option<&str>, _: i64) -> Result<String> {
        unreachable!()
    }
    async fn revoke_agent(&self, computer: Uuid, sets: Leaves, who: &str) -> Result<()> {
        self.call(format!("disconnect {computer} {sets:?} {who}"));
        Ok(())
    }
    async fn name_agent(&self, computer: Uuid, name: &str, who: &str) -> Result<String> {
        self.call(format!("name {computer} {name} {who}"));
        Ok(name.trim().to_owned())
    }
}
#[async_trait]
impl ConnectionDesk for Desk {
    async fn ask(
        &self,
        asked: &ConnectionAsk,
        numbers: Option<&Numbers>,
    ) -> Result<ConnectionReply> {
        self.call(format!("ask {}", asked.name));
        if let Some(numbers) = numbers {
            self.call(format!("with {}", hex::encode(numbers.computer)));
        }
        Ok(ConnectionReply {
            state: ConnectionState::Waiting,
            agent_id: None,
            number: None,
        })
    }
    async fn state(&self, request: Uuid, key: &[u8; 32]) -> Result<ConnectionReply> {
        self.call(format!("state {request} {}", hex::encode(key)));
        if self.1.load(Ordering::SeqCst) {
            return Ok(ConnectionReply {
                state: ConnectionState::Expired,
                agent_id: None,
                number: None,
            });
        }
        Ok(ConnectionReply {
            state: ConnectionState::Accepted,
            agent_id: Some(Uuid::nil()),
            number: None,
        })
    }
    async fn withdraw(&self, request: Uuid, key: &[u8; 32]) -> Result<ConnectionReply> {
        self.call(format!("withdraw {request} {}", hex::encode(key)));
        Ok(ConnectionReply {
            state: ConnectionState::Expired,
            agent_id: None,
            number: None,
        })
    }
}
const ONE: &str = "11111111-2222-4333-8444-555555555555";

#[tokio::test]
async fn only_the_owner_answers_a_computer_that_asks() {
    let desk = Arc::new(Desk::default());
    let router = computer_routes().with_state(ComputersState {
        page: state(Arc::new(Fake::default()), 1).0,
        desk: desk.clone(),
        agents: desk.clone(),
        board: Arc::new(NoBoard),
    });
    let nobody = || Sent {
        session: false,
        ..Sent::default()
    };
    let page = "/web/v1/computers";
    assert_eq!(send(&router, "GET", page, nobody(), "").await.0, 401);
    assert!(desk.calls().is_empty());
    let (status, facts) = send(&router, "GET", page, Sent::default(), "").await;
    assert_eq!((status, &facts["waiting"]), (200, &json!([])));
    assert!(facts["address"].as_str().unwrap().starts_with("http"));
    assert_eq!(desk.calls(), ["look"]);
    assert_eq!(facts["installers"], json!([]));
    let installer = format!("{page}/installers/MuseLens.dmg");
    for (sent, status) in [(nobody(), 401), (Sent::default(), 404)] {
        assert_eq!(send(&router, "GET", &installer, sent, "").await.0, status);
    }
    let accept = format!("accept {ONE} false fixture-admin");
    for (path, status, wanted) in [
        (
            format!("requests/{ONE}/accept"),
            200,
            vec![accept.as_str(), "look"],
        ),
        (
            format!("requests/{ONE}/decline"),
            409,
            vec!["decline 11111111-2222-4333-8444-555555555555 fixture-admin"],
        ),
        (
            format!("{ONE}/disconnect"),
            200,
            vec![
                "disconnect 11111111-2222-4333-8444-555555555555 Stay fixture-admin",
                "look",
            ],
        ),
    ] {
        let path = format!("{page}/{path}");
        let ask =
            async |sent, body: Value| send(&router, "POST", &path, sent, &body.to_string()).await;
        let good = || json!({"request_id": REQUEST});
        assert_eq!(ask(nobody(), good()).await.0, 401);
        let sent = Sent {
            csrf: None,
            ..Default::default()
        };
        assert_eq!(ask(sent, good()).await.0, 403);
        assert_eq!(ask(Sent::default(), json!({})).await.0, 422);
        assert!(desk.calls().is_empty(), "{path}");
        let (got, answer) = ask(Sent::default(), good()).await;
        assert_eq!(got, status, "{path}");
        if status == 409 {
            assert_eq!(answer["code"], "connection_request_ended");
        }
        assert_eq!(desk.calls(), wanted);
    }
}

#[tokio::test]
async fn the_owner_says_what_becomes_of_the_sets_of_a_computer_that_leaves() {
    let desk = Arc::new(Desk::default());
    let router = computer_routes().with_state(ComputersState {
        page: state(Arc::new(Fake::default()), 1).0,
        desk: desk.clone(),
        agents: desk.clone(),
        board: Arc::new(NoBoard),
    });
    let other = Uuid::from_u128(7);
    for (sets, wanted) in [
        (json!({"sets_end": true}), Some(Leaves::End)),
        (json!({"sets_to": other}), Some(Leaves::To(other))),
        (json!({"sets_to": ONE}), None),
        (json!({"sets_to": other, "sets_end": true}), None),
    ] {
        let mut body = sets;
        body["request_id"] = json!(REQUEST);
        let path = format!("/web/v1/computers/{ONE}/disconnect");
        let sent = Sent::default();
        let (status, _) = send(&router, "POST", &path, sent, &body.to_string()).await;
        assert_eq!(status, if wanted.is_some() { 200 } else { 422 });
        let calls = desk.calls();
        let called = wanted.map(|sets| format!("disconnect {ONE} {sets:?} fixture-admin"));
        assert_eq!(calls.first(), called.as_ref());
    }
}

#[tokio::test]
async fn the_owner_names_a_computer() {
    let desk = Arc::new(Desk::default());
    let router = computer_routes().with_state(ComputersState {
        page: state(Arc::new(Fake::default()), 1).0,
        desk: desk.clone(),
        agents: desk.clone(),
        board: Arc::new(NoBoard),
    });
    let path = format!("/web/v1/computers/{ONE}/name");
    let ask = async |sent, body: Value| send(&router, "POST", &path, sent, &body.to_string()).await;
    let good = json!({"request_id": REQUEST, "name": "거실 Mac"});
    let nobody = Sent {
        session: false,
        ..Sent::default()
    };
    assert_eq!(ask(nobody, good.clone()).await.0, 401);
    let nameless = json!({"request_id": REQUEST});
    assert_eq!(ask(Sent::default(), nameless).await.0, 422);
    assert!(desk.calls().is_empty());
    assert_eq!(ask(Sent::default(), good).await.0, 200);
    let named = format!("name {ONE} 거실 Mac fixture-admin");
    assert_eq!(desk.calls(), [named.as_str(), "look"]);
}

#[tokio::test]
async fn a_connected_computer_changes_only_itself() {
    let desk = Arc::new(Desk::default());
    let router = own_computer_router(OwnComputer {
        agents: Arc::new(Fake::default()),
        computers: desk.clone(),
        board: Arc::new(NoBoard),
    });
    let (name, leave) = (
        "/api/v1/computers/own/name",
        "/api/v1/computers/own/disconnect",
    );
    let wish = r#"{"name":" 거실 Mac "}"#;
    assert_eq!(from_app(&router, "PUT", name, false, wish).await.0, 401);
    assert_eq!(from_app(&router, "POST", leave, false, "{}").await.0, 401);
    for (method, path, wrong) in [
        ("PUT", name, "{}"),
        ("PUT", name, r#"{"name":"Mac","id":1}"#),
        ("POST", leave, ""),
        ("POST", leave, r#"{"sets_end":true}"#),
    ] {
        assert_eq!(from_app(&router, method, path, true, wrong).await.0, 422);
    }
    assert!(desk.calls().is_empty());
    assert_eq!(
        from_app(&router, "PUT", name, true, wish).await,
        (200, json!({"name":"거실 Mac"}))
    );
    assert_eq!(
        from_app(&router, "POST", leave, true, "{}").await,
        (200, json!({"disconnected":true}))
    );
    assert_eq!(
        desk.calls(),
        [
            format!("name {COMPUTER}  거실 Mac  {COMPUTER}"),
            format!("disconnect {COMPUTER} Stay {COMPUTER}"),
        ]
    );
}

/// One process with a board of its own, which writes down who asks whom.
#[derive(Default)]
struct Here(Board, Mutex<Vec<String>>);
#[async_trait]
impl ComputerBoard for Here {
    async fn say(&self, computer: Uuid, said: SayState) -> Result<Option<GivenOrder>> {
        for news in news_of(computer, said)? {
            self.0.hear(news, Utc::now());
        }
        Ok(self.0.waiting(computer, Utc::now()))
    }
    async fn order(
        &self,
        computer: Uuid,
        id: Uuid,
        order: ComputerOrder,
        asker: Asker<'_>,
    ) -> Result<()> {
        self.0.takes(computer, order, Utc::now())?;
        self.1.lock().unwrap().push(format!("{asker:?} {order:?}"));
        let given = GivenOrder { id, order };
        self.0.hear(News::Asked(computer, given), Utc::now());
        Ok(())
    }
    fn said(&self, computer: Uuid) -> Option<ComputerSaid> {
        self.0.said(computer, Utc::now())
    }
    fn last_order(&self, computer: Uuid) -> Option<LastOrder> {
        self.0.last(computer, Utc::now())
    }
    fn mark(&self) -> String {
        self.0.mark(Utc::now())
    }
}

#[tokio::test]
async fn a_computer_says_its_state_and_gets_what_others_ask_of_it() {
    let (desk, board) = (Arc::new(Desk::default()), Arc::new(Here::default()));
    let apps = own_computer_router(OwnComputer {
        agents: Arc::new(Fake::default()),
        computers: desk.clone(),
        board: board.clone(),
    });
    let page = computer_routes().with_state(ComputersState {
        page: state(Arc::new(Fake::default()), 1).0,
        desk: desk.clone(),
        agents: desk,
        board: board.clone(),
    });
    let state = "/api/v1/computers/own/state";
    let says = async |body: Value| from_app(&apps, "PUT", state, true, &body.to_string()).await;
    let working = json!({"stands":"working","words":"받는 중","takes":["pause"]});
    let nobody = from_app(&apps, "PUT", state, false, &working.to_string()).await;
    assert_eq!(nobody.0, 401);
    let mut wrong = working.clone();
    wrong["words"] = json!("a\nb");
    assert_eq!(says(wrong).await.0, 422);

    let mut more = working.clone();
    more["work"] = json!({"username":"sample.account","post":5,"posts":4});
    assert_eq!(says(more.clone()).await.0, 422, "more posts than there are");

    let order = format!("/web/v1/computers/{COMPUTER}/order");
    let asks = |what: &str| json!({"request_id": REQUEST, "order": what}).to_string();
    let owner = async |body: &str| send(&page, "POST", &order, Sent::default(), body).await;
    let (status, refused) = owner(&asks("pause")).await;
    assert_eq!((status, &refused["code"]), (409, &json!("computer_away")));
    assert_eq!(says(working.clone()).await, (200, json!({})));
    let (status, refused) = owner(&asks("resume")).await;
    assert_eq!((status, &refused["code"]), (409, &json!("order_not_now")));
    assert_eq!(owner(&asks("quit")).await.0, 422);
    let stranger = Sent {
        session: false,
        ..Sent::default()
    };
    let nobody = send(&page, "POST", &order, stranger, &asks("pause")).await;
    assert_eq!(nobody.0, 401);

    assert_eq!(owner(&asks("pause")).await.0, 200);
    let given = json!({"order":{"id":REQUEST,"order":"pause"}});
    assert_eq!(says(working.clone()).await, (200, given.clone()));
    let mut paused = json!({"stands":"stopped","words":"일시정지","takes":["resume"]});
    paused["ended"] = json!({"id": REQUEST, "done": true});
    assert_eq!(says(paused).await, (200, json!({})));
    // An app asks in the same way, with its own key.
    let order = format!("/api/v1/computers/{COMPUTER}/order");
    let resume = json!({"request_id": ONE, "order": "resume"}).to_string();
    assert_eq!(from_app(&apps, "POST", &order, false, &resume).await.0, 401);
    let given = json!({"order":{"id":ONE,"order":"resume"}});
    assert_eq!(
        from_app(&apps, "POST", &order, true, &resume).await,
        (200, given)
    );
    let asked = board.1.lock().unwrap().join(", ");
    let computer = COMPUTER;
    assert_eq!(
        asked,
        format!("Owner(\"fixture-admin\") Pause, Computer({computer}) Resume")
    );
}

#[tokio::test]
async fn a_computer_hears_of_its_own_request_only() {
    let desk = Arc::new(Desk::default());
    let router = connections_router(ConnectionsState {
        desk: desk.clone(),
        protocol_version: 1,
        offers: Some(Arc::new(Offers::new([3; 32]))),
    });
    let key = ConnectionKey::new([1; 32]);
    let request = Uuid::parse_str(ONE).unwrap();
    let asked = json!({"request_id":ONE,"key_sha256":hex::encode(key.hash()),"name":"Mac",
        "os_name":"macos","app_version":"1","protocol_version":1,"capabilities":{}});
    let send = async |method: &str, path: &str, token: Option<String>, body: Value| {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        router
            .clone()
            .oneshot(request)
            .await
            .unwrap()
            .status()
            .as_u16()
    };
    let page = "/api/v1/connections";
    // Without a number only a request that is there already goes on.
    for (unknown, status) in [(false, 200), (true, 409)] {
        desk.1.store(unknown, Ordering::SeqCst);
        assert_eq!(send("POST", page, None, asked.clone()).await, status);
        assert!(desk.calls().iter().all(|call| call.starts_with("state")));
    }
    desk.1.store(false, Ordering::SeqCst);
    for (field, wrong, status) in [
        ("protocol_version", json!(2), 409),
        ("key_sha256", json!("no"), 422),
        ("name", json!(""), 422),
        ("name", json!("x".repeat(201)), 422),
        ("capabilities", json!({"x": "x".repeat(9_000)}), 413),
    ] {
        let mut asked = asked.clone();
        asked[field] = wrong;
        assert_eq!(send("POST", page, None, asked).await, status, "{field}");
    }
    // A computer that knows encryption says a number, once for every offer.
    let offers = format!("{page}/offers");
    let made = Request::post(&offers).body(Body::empty()).unwrap();
    let made = router.clone().oneshot(made).await.unwrap().into_body();
    let made = axum::body::to_bytes(made, 4096).await.unwrap();
    let made: Value = serde_json::from_slice(&made).unwrap();
    assert_eq!(made["offer"]["sealed"].as_str().unwrap().len(), 64);
    let number = |number: String| {
        let mut asked = asked.clone();
        asked["number"] = json!({"offer": made["offer"]["offer"], "number": number});
        asked
    };
    assert_eq!(send("POST", page, None, number("07".into())).await, 422);
    let said = "07".repeat(32);
    assert_eq!(send("POST", page, None, number(said.clone())).await, 200);
    assert_eq!(desk.calls(), ["ask Mac".to_owned(), format!("with {said}")]);
    assert_eq!(send("POST", page, None, number(said)).await, 200);
    assert_eq!(desk.calls(), ["ask Mac"]);
    let one = format!("{page}/{ONE}");
    let other = key.credential(Uuid::nil());
    for token in [None, Some("iga2.wrong".to_owned()), Some(other)] {
        assert_eq!(send("GET", &one, token.clone(), json!({})).await, 401);
        assert_eq!(send("DELETE", &one, token, json!({})).await, 401);
    }
    assert!(desk.calls().is_empty());
    let mine = Some(key.credential(request));
    for (method, call) in [("GET", "state"), ("DELETE", "withdraw")] {
        assert_eq!(send(method, &one, mine.clone(), json!({})).await, 200);
        assert_eq!(
            desk.calls(),
            [format!("{call} {ONE} {}", hex::encode(key.hash()))]
        );
    }
}
