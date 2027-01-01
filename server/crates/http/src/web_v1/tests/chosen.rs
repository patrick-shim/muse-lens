//! The addresses of the chosen profiles and of the five that the server draws. What they
//! keep is checked by `muselens-postgres/tests/chosen.rs`.
use super::*;
use muselens_core::{
    collection::chosen::ChosenStore,
    contracts::chosen::{Chosen, ChosenChange, ChosenLeft, ChosenNow, ChosenPassed},
};

/// It keeps nothing and tells what it was asked.
#[async_trait]
impl ChosenStore for Fake {
    async fn chosen(&self, computer: Option<Uuid>) -> Result<Chosen> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("chosen {computer:?}"));
        Ok(Chosen {
            most: 10,
            sets: 3,
            anywhere: true,
            now: Utc::now().into(),
            own: None,
            mine: Vec::new(),
            others: Vec::new(),
            picked: Vec::new(),
            elsewhere: Vec::new(),
            drawn: false,
        })
    }
    async fn choose(&self, computer: Uuid, change: &ChosenChange) -> Result<Chosen> {
        let call = format!("choose {computer} {}", json!(change));
        self.calls.lock().unwrap().push(call);
        ChosenStore::chosen(self, None).await
    }
    async fn passed(&self, computer: Uuid, passed: &ChosenPassed) -> Result<Chosen> {
        let call = format!("passed {computer} {}", passed.profile);
        self.calls.lock().unwrap().push(call);
        ChosenStore::chosen(self, None).await
    }
    async fn left(&self, computer: Uuid, left: &ChosenLeft) -> Result<Chosen> {
        let call = format!("left {computer} {}", json!(left));
        self.calls.lock().unwrap().push(call);
        ChosenStore::chosen(self, None).await
    }
    async fn picked(&self, computer: Uuid, picked: &ChosenNow) -> Result<Chosen> {
        let call = format!("picked {computer} {}", json!(picked));
        self.calls.lock().unwrap().push(call);
        ChosenStore::chosen(self, None).await
    }
}

#[tokio::test]
async fn an_app_chooses_for_its_own_computer_only() {
    let fake = Arc::new(Fake::default());
    let router = chosen_router(AppChosen {
        agents: fake.clone(),
        store: fake.clone(),
    });
    let (path, passed) = ("/api/v1/chosen", "/api/v1/chosen/passed");
    let change = r#"{"profiles":[7,8],"every":"two_weeks","take":[8]}"#;
    let left = r#"{"computer":"11111111-2222-4333-8444-555555555555","set":2,"take":true}"#;
    let one = r#"{"profile":7,"due_at":"2026-12-29T00:00:00+09:00"}"#;
    for (method, path, body) in [
        ("GET", path, ""),
        ("PUT", path, change),
        ("POST", passed, one),
        ("POST", "/api/v1/chosen/left", left),
        ("PUT", "/api/v1/chosen/now", r#"{"profiles":[8,7]}"#),
    ] {
        assert_eq!(from_app(&router, method, path, false, body).await.0, 401);
        assert_eq!(from_app(&router, method, path, true, body).await.0, 200);
    }
    for wrong in [
        "{}",
        r#"{"profiles":[7],"every":"day"}"#,
        r#"{"profiles":[7],"every":"week","computer":"x"}"#,
    ] {
        assert_eq!(from_app(&router, "PUT", path, true, wrong).await.0, 422);
    }
    let calls = fake.calls.lock().unwrap();
    let sent = json!({"profiles":[7,8],"every":"two_weeks","take":[8]});
    assert!(calls.contains(&format!("chosen Some({COMPUTER})")));
    assert!(calls.contains(&format!("choose {COMPUTER} {sent}")));
    assert!(calls.contains(&format!("passed {COMPUTER} 7")));
    let sent = json!({"profiles":[8,7]});
    assert!(calls.contains(&format!("picked {COMPUTER} {sent}")));
}

/// The five profiles that the server draws. What it keeps is checked by
/// `muselens-postgres/tests/rota.rs`.
mod rota {
    use super::*;
    use crate::web_v1::{AppRota, RotaDesk, rota_router, rota_routes};
    use muselens_core::{
        collection::rota::RotaStore,
        contracts::rota::{RotaAsk, RotaNext, RotaState},
    };

    #[async_trait]
    impl RotaStore for Fake {
        async fn next(&self, computer: Uuid, ask: &RotaAsk) -> Result<RotaNext> {
            let call = format!("next {computer} {}", json!(ask));
            self.calls.lock().unwrap().push(call);
            Ok(RotaNext {
                on: false,
                now: Utc::now().into(),
                turn: None,
                five: Vec::new(),
                ended: None,
                again_at: None,
                rests_until: None,
                open: None,
            })
        }
        async fn state(&self) -> Result<RotaState> {
            Ok(RotaState {
                on: false,
                since: None,
                now: Utc::now().into(),
                most: 5,
                profiles: 0,
                computers: Vec::new(),
                unreadable: false,
            })
        }
        async fn switch(&self, on: bool, by: &str) -> Result<RotaState> {
            self.calls.lock().unwrap().push(format!("switch {on} {by}"));
            Ok(RotaState {
                on,
                ..RotaStore::state(self).await?
            })
        }
    }

    #[tokio::test]
    async fn an_app_asks_for_its_own_next_profile_only() {
        let fake = Arc::new(Fake::default());
        let router = rota_router(AppRota {
            agents: fake.clone(),
            store: fake.clone(),
        });
        let path = "/api/v1/rota/next";
        let told = r#"{"after":{"turn":7,"became":"lists"}}"#;
        // An app of later may say more, which is passed over.
        let later = r#"{"after":{"turn":7,"became":"lists","more":1},"later":[true]}"#;
        for body in ["{}", told, later] {
            assert_eq!(from_app(&router, "POST", path, false, body).await.0, 401);
            let (status, answer) = from_app(&router, "POST", path, true, body).await;
            assert_eq!((status, &answer["on"]), (200, &json!(false)));
            assert!(answer.get("turn").is_none());
        }
        for wrong in [
            r#"{"after":{"turn":7}}"#,
            r#"{"after":{"turn":7,"became":"rested"}}"#,
            r#"{"after":{"turn":-1,"became":"lists"}}"#,
        ] {
            assert_eq!(from_app(&router, "POST", path, true, wrong).await.0, 422);
        }
        let calls = fake.calls.lock().unwrap();
        let sent = json!({"after":{"turn":7,"became":"lists"}});
        assert!(calls.contains(&format!("next {COMPUTER} {}", json!({}))));
        assert!(calls.contains(&format!("next {COMPUTER} {sent}")));
    }

    #[tokio::test]
    async fn the_owner_looks_at_the_drawing_and_turns_it_on() {
        let fake = Arc::new(Fake::default());
        let router = rota_routes().with_state(RotaDesk {
            page: state(fake.clone(), 1).0,
            store: fake.clone(),
        });
        let path = "/web/v1/rota";
        let nobody = Sent {
            session: false,
            ..Sent::default()
        };
        assert_eq!(send(&router, "GET", path, nobody, "").await.0, 401);
        let (status, facts) = send(&router, "GET", path, Sent::default(), "").await;
        assert_eq!(
            (status, &facts["on"], &facts["most"]),
            (200, &json!(false), &json!(5))
        );
        let ask =
            async |sent, body: Value| send(&router, "POST", path, sent, &body.to_string()).await;
        let good = json!({"request_id":REQUEST,"change":{"on":true}});
        let unproven = Sent {
            csrf: None,
            ..Sent::default()
        };
        assert_eq!(ask(unproven, good.clone()).await.0, 403);
        for wrong in [
            json!({"change":{"on":true}}),
            json!({"request_id":REQUEST,"change":{}}),
            json!({"request_id":REQUEST,"change":{"on":true,"most":9}}),
            json!({"request_id":REQUEST,"on":true}),
        ] {
            assert_eq!(ask(Sent::default(), wrong).await.0, 422);
        }
        let (status, facts) = ask(Sent::default(), good).await;
        assert_eq!((status, &facts["on"]), (200, &json!(true)));
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.last().unwrap(), "switch true fixture-admin");
    }
}
