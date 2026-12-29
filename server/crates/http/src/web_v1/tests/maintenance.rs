//! The owner stops all work and starts it again.
use super::*;
use muselens_core::contracts::maintenance::{Maintenance, Standstill, WorkLeft};

#[async_trait]
impl MaintenanceDesk for Fake {
    async fn standstill(&self) -> Result<Option<Standstill>> {
        let calls = self.calls.lock().unwrap();
        let last = calls.iter().rev().find(|call| call.starts_with("still "));
        Ok(last
            .and_then(|call| match call.split(' ').nth(1) {
                Some("stop") => Some(false),
                Some("start") => Some(true),
                _ => None,
            })
            .map(|start| Standstill { since: 60, start }))
    }
    async fn maintenance(&self) -> Result<Maintenance> {
        Ok(Maintenance::new(
            self.standstill().await?,
            WorkLeft::default(),
        ))
    }
    async fn stop(&self, actor: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("still stop {actor}"));
        Ok(())
    }
    async fn start(&self, actor: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("still start {actor}"));
        Ok(())
    }
}

#[tokio::test]
async fn the_owner_stops_all_work_and_starts_it_again() {
    let f = fixture();
    let path = "/web/v1/maintenance";
    let state = async || {
        let (status, answer) = send(&f.router, "GET", path, Sent::default(), "").await;
        assert_eq!(status, 200);
        answer["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(state().await, "working");
    for (stop, wanted) in [(true, "stopped"), (false, "starting")] {
        let wish = json!({"request_id":REQUEST,"stop":stop}).to_string();
        let (status, answer) = send(&f.router, "POST", path, Sent::default(), &wish).await;
        assert_eq!((status, &answer["state"]), (200, &json!(wanted)));
        assert_eq!(answer["since"], "1970-01-01T00:01:00Z");
        assert_eq!(state().await, wanted);
    }
}
