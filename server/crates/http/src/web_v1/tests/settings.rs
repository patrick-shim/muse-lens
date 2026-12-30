//! The routes of the apps' settings. What they keep is checked by
//! `muselens-postgres/tests/app_settings.rs`.
use super::*;
use muselens_core::{
    computers::app_settings::{self, Place, Set},
    contracts::app_settings::{
        AppSettingChange, AppSettings, AppSettingsChange, SettingsOfComputers,
    },
};
use std::collections::BTreeMap;

fn as_answer(computer: Uuid, set: &Set) -> AppSettings {
    AppSettings {
        computer,
        settings: app_settings::effective(&Set::new(), set),
        refused: Vec::new(),
        secure: None,
    }
}

/// It keeps nothing and tells what it was asked.
#[async_trait]
impl AppSettingsStore for Fake {
    async fn of(&self, computer: Uuid) -> Result<AppSettings> {
        self.calls.lock().unwrap().push(format!("of {computer}"));
        Ok(as_answer(computer, &Set::new()))
    }
    async fn sent(&self, computer: Uuid, change: &AppSettingsChange) -> Result<AppSettings> {
        let wishes = json!(change.settings);
        let first = change.first;
        let call = format!("sent {computer} {wishes} {first}");
        self.calls.lock().unwrap().push(call);
        let set = Set::from([("theme".to_owned(), json!("dark"))]);
        Ok(as_answer(computer, &set))
    }
    async fn overview(&self) -> Result<SettingsOfComputers> {
        Ok(app_settings::overview(Set::new(), Vec::new()))
    }
    async fn settle(&self, name: &str, value: &Value, actor: &str) -> Result<()> {
        let call = format!("settle {name} {value} {actor}");
        self.calls.lock().unwrap().push(call);
        Ok(())
    }
    async fn set(
        &self,
        place: Place,
        wishes: &BTreeMap<String, Option<Value>>,
        request: Uuid,
        actor: &str,
    ) -> Result<SettingsOfComputers> {
        let call = format!("set {place:?} {} {request} {actor}", json!(wishes));
        self.calls.lock().unwrap().push(call);
        AppSettingsStore::overview(self).await
    }
    async fn history(&self, place: Place, name: &str) -> Result<Vec<AppSettingChange>> {
        let call = format!("history {place:?} {name}");
        self.calls.lock().unwrap().push(call);
        Ok(Vec::new())
    }
}

#[tokio::test]
async fn an_app_reads_and_changes_the_settings_of_its_own_computer_only() {
    let fake = Arc::new(Fake::default());
    let router = settings_router(AppsOwnSettings {
        agents: fake.clone(),
        settings: fake.clone(),
    });
    let path = "/api/v1/settings";
    let wish = format!(r#"{{"request_id":"{REQUEST}","value":"dark"}}"#);
    let dark = &format!(r#"{{"settings":{{"theme":{wish}}}}}"#);
    assert_eq!(from_app(&router, "GET", path, false, "").await.0, 401);
    assert_eq!(from_app(&router, "PUT", path, false, dark).await.0, 401);
    let (status, answer) = from_app(&router, "GET", path, true, "").await;
    let theme = json!({"value":"system","from":"default"});
    assert_eq!((status, &answer["settings"]["theme"]), (200, &theme));
    for wrong in [
        "",
        "{}",
        r#"{"settings":["theme"]}"#,
        // Without the number of the change it could count twice.
        r#"{"settings":{"theme":"dark"}}"#,
        r#"{"settings":{"theme":{"value":"dark"}}}"#,
        // No way to another computer, or to all of them.
        r#"{"settings":{},"computer":"all"}"#,
    ] {
        assert_eq!(from_app(&router, "PUT", path, true, wrong).await.0, 422);
    }
    fake.calls.lock().unwrap().clear();
    let (status, answer) = from_app(&router, "PUT", path, true, dark).await;
    let theme = json!({"value":"dark","from":"computer"});
    assert_eq!((status, &answer["settings"]["theme"]), (200, &theme));
    let sent = format!(r#"sent {COMPUTER} {{"theme":{wish}}} false"#);
    assert_eq!(*fake.calls.lock().unwrap(), ["RecordUse".to_owned(), sent]);
}

#[tokio::test]
async fn the_administrator_sets_all_computers_or_one() {
    let f = fixture();
    let path = "/web/v1/app-settings";
    let sent = async |body: Value| {
        let (status, _) = send(&f.router, "POST", path, Sent::default(), &body.to_string()).await;
        assert_eq!(status, 200);
    };
    let settings = json!({"theme":null});
    sent(json!({"request_id":REQUEST,"settings":settings})).await;
    sent(json!({"request_id":REQUEST,"settings":settings,"computer":COMPUTER})).await;
    let history = format!("{path}/history?name=theme&computer={COMPUTER}");
    let (status, answer) = send(&f.router, "GET", &history, Sent::default(), "").await;
    assert_eq!((status, answer), (200, json!({"changes":[]})));
    assert_eq!(
        *f.fake.calls.lock().unwrap(),
        [
            format!(r#"set All {{"theme":null}} {REQUEST} fixture-admin"#),
            format!(r#"set Computer({COMPUTER}) {{"theme":null}} {REQUEST} fixture-admin"#),
            format!("history Computer({COMPUTER}) theme"),
        ]
    );
}
