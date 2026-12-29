//! The addresses of the chosen profiles. What they keep is checked by
//! `muselens-postgres/tests/chosen.rs`.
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
