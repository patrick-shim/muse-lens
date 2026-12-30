//! What the check of the archive refuses and asks its desk.
use super::*;
use crate::web_v1::{ArchiveCheckState, archive_check_routes};
use muselens_core::{
    archive::library_check::{ArchiveCheckDesk, another_question},
    contracts::{
        Timestamp,
        archive_check::{ArchiveCheck, CheckKind, CheckSchedule, FullCheck},
    },
};

#[derive(Default)]
struct Desk(Mutex<Vec<String>>);
impl Desk {
    fn call(&self, call: String) {
        self.0.lock().unwrap().push(call);
    }
}
#[async_trait]
impl ArchiveCheckDesk for Desk {
    async fn status(&self) -> Result<ArchiveCheck> {
        self.call("status".into());
        Ok(ArchiveCheck {
            zone: "Asia/Seoul".into(),
            schedule: CheckSchedule::default(),
            next_quick: None,
            next_full: None,
            running: None,
            last: None,
            preview: None,
            full: FullCheck::default(),
            question: None,
        })
    }
    async fn run(&self, kind: CheckKind, who: &str) -> Result<()> {
        self.call(format!("run {kind:?} {who}"));
        Ok(())
    }
    async fn answer(&self, _: &Timestamp, yes: bool, who: &str) -> Result<()> {
        self.call(format!("answer {yes} {who}"));
        Err(another_question())
    }
    async fn schedule(&self, schedule: CheckSchedule, who: &str) -> Result<()> {
        self.call(format!("every {} {who}", schedule.every_hours));
        Ok(())
    }
}

#[tokio::test]
async fn the_archive_is_checked_only_for_its_owner() {
    let desk = Arc::new(Desk::default());
    let router = archive_check_routes().with_state(ArchiveCheckState {
        page: state(Arc::new(Fake::default()), 1).0,
        desk: desk.clone(),
    });
    let calls = || std::mem::take(&mut *desk.0.lock().unwrap());
    let nobody = || Sent {
        session: false,
        ..Sent::default()
    };
    let page = "/web/v1/archive-check";
    assert_eq!(send(&router, "GET", page, nobody(), "").await.0, 401);
    assert!(calls().is_empty());
    let (status, facts) = send(&router, "GET", page, Sent::default(), "").await;
    assert_eq!((status, &facts["schedule"]["on"]), (200, &json!(false)));
    assert_eq!(calls(), ["status"]);
    for (path, body, status, wanted) in [
        (
            "run",
            json!({"kind":"full"}),
            200,
            vec!["run Full fixture-admin", "status"],
        ),
        (
            "answer",
            json!({"until":"2026-01-02T03:04:05Z","yes":true}),
            409,
            vec!["answer true fixture-admin"],
        ),
        (
            "schedule",
            json!({"schedule":{"on":true,"every_hours":6,"full_at":0}}),
            200,
            vec!["every 6 fixture-admin", "status"],
        ),
    ] {
        let path = format!("{page}/{path}");
        let ask =
            async |sent, body: &Value| send(&router, "POST", &path, sent, &body.to_string()).await;
        let mut good = body.clone();
        good["request_id"] = json!(REQUEST);
        assert_eq!(ask(nobody(), &good).await.0, 401);
        let sent = Sent {
            csrf: None,
            ..Default::default()
        };
        assert_eq!(ask(sent, &good).await.0, 403);
        assert_eq!(ask(Sent::default(), &body).await.0, 422);
        let mut other = good.clone();
        other["delete"] = json!(true);
        assert_eq!(ask(Sent::default(), &other).await.0, 422);
        assert!(calls().is_empty(), "{path}");
        let (got, answer) = ask(Sent::default(), &good).await;
        assert_eq!(got, status, "{path}");
        if status == 409 {
            assert_eq!(answer["code"], "another_question");
        }
        assert_eq!(calls(), wanted);
    }
}
