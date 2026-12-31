//! The administrator reads and changes what holds for all computers.
use super::*;
use crate::web_v1::{SpeedDesk, speed_routes};

#[tokio::test]
async fn the_owner_changes_the_speed_and_begins_a_day_anew() {
    let fake = Arc::new(Fake::default());
    let router = speed_routes().with_state(SpeedDesk {
        page: state(fake.clone(), 1).0,
        library: fake.clone(),
    });
    let path = "/web/v1/speed";
    let nobody = Sent {
        session: false,
        ..Sent::default()
    };
    assert_eq!(send(&router, "GET", path, nobody, "").await.0, 401);
    let (status, facts) = send(&router, "GET", path, Sent::default(), "").await;
    assert_eq!((status, &facts["speed"]), (200, &json!("normal")));
    assert_eq!(facts["counted"]["posts"], 0);
    let ask = async |sent, body: Value| send(&router, "POST", path, sent, &body.to_string()).await;
    let good = json!({"request_id":REQUEST,"change":{"speed":"slow","count":"anew"}});
    let unproven = Sent {
        csrf: None,
        ..Sent::default()
    };
    assert_eq!(ask(unproven, good.clone()).await.0, 403);
    for wrong in [
        json!({"change":{"speed":"slow"}}),
        json!({"request_id":REQUEST,"change":{}}),
        json!({"request_id":REQUEST,"change":{"factor":1}}),
        json!({"request_id":REQUEST,"speed":"slow"}),
    ] {
        assert_eq!(ask(Sent::default(), wrong).await.0, 422);
    }
    fake.calls.lock().unwrap().clear();
    let (status, facts) = ask(Sent::default(), good).await;
    assert_eq!((status, &facts["speed"]), (200, &json!("slow")));
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls.last().unwrap(), "Slow anew fixture-admin");
}

#[tokio::test]
async fn the_owner_chooses_which_photos_are_saved() {
    let fake = Arc::new(Fake::default());
    let router = speed_routes().with_state(SpeedDesk {
        page: state(fake.clone(), 1).0,
        library: fake.clone(),
    });
    let path = "/web/v1/photo-choice";
    let nobody = Sent {
        session: false,
        ..Sent::default()
    };
    assert_eq!(send(&router, "GET", path, nobody, "").await.0, 401);
    let (status, facts) = send(&router, "GET", path, Sent::default(), "").await;
    assert_eq!((status, &facts["choice"]), (200, &json!("person")));
    let ask = async |sent, body: Value| send(&router, "POST", path, sent, &body.to_string()).await;
    let good = json!({"request_id":REQUEST,"change":{"choice":"any_trace","any_trace_from":0.3}});
    let unproven = Sent {
        csrf: None,
        ..Sent::default()
    };
    assert_eq!(ask(unproven, good.clone()).await.0, 403);
    for wrong in [
        json!({"change":{"choice":"person"}}),
        json!({"request_id":REQUEST,"change":{"choice":"everything"}}),
        json!({"request_id":REQUEST,"change":{"choice":"any_trace","any_trace_from":0.9}}),
    ] {
        assert_eq!(ask(Sent::default(), wrong).await.0, 422);
    }
    fake.calls.lock().unwrap().clear();
    let (status, facts) = ask(Sent::default(), good).await;
    assert_eq!((status, &facts["any_trace_from"]), (200, &json!(0.3)));
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls.last().unwrap(), "AnyTrace fixture-admin");
}
