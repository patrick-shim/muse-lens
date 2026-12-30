//! Every rule of "Which computer writes captions", against fake Ollama servers on
//! loopback. The running computer is named by slot so loopback fakes can be "others".
use muselens_caption_engine::routing::{MemoryStore, Plan, RouteStore, Target, discover_as};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// `installed` stands for the moment the model was pulled, which differs per computer.
#[derive(Clone, Copy)]
struct Computer {
    delay: u64,
    installed: &'static str,
}
fn computer(delay: u64, installed: &'static str) -> Computer {
    Computer { delay, installed }
}
fn answer(path: &str, computer: Computer) -> Value {
    let model = json!({"name":"vision:latest","digest":DIGEST,
        "modified_at":computer.installed,"size_vram":1024});
    match path {
        "/api/tags" | "/api/ps" => json!({"models":[model]}),
        "/api/show" => json!({"capabilities":["vision"]}),
        _ => json!({"done":true,"load_duration":0,"message":{"content":"Fruit."}}),
    }
}
async fn serve(computer: Computer) -> String {
    serve_changing(computer, Arc::new(AtomicU64::new(computer.delay))).await
}
/// A computer whose speed the test changes while it runs.
async fn serve_changing(computer: Computer, delay: Arc<AtomicU64>) -> String {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = socket.accept().await.unwrap();
            let delay = delay.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                loop {
                    if stream.read_buf(&mut request).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let Some(head) = request.windows(4).position(|p| p == b"\r\n\r\n") else {
                        continue;
                    };
                    let text = String::from_utf8_lossy(&request[..head]).to_ascii_lowercase();
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|l| l.parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= head + 4 + length {
                        break;
                    }
                }
                let line = String::from_utf8_lossy(&request);
                let path = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                if path == "/api/chat" {
                    tokio::time::sleep(Duration::from_millis(delay.load(Ordering::SeqCst))).await;
                }
                let body = answer(&path, computer).to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    origin
}
/// An address nothing listens on. It stays taken, or a test beside this one could get it.
async fn away() -> String {
    let socket = Box::leak(Box::new(tokio::net::TcpSocket::new_v4().unwrap()));
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    format!("http://{}", socket.local_addr().unwrap())
}
fn targets(origins: &[String]) -> Vec<Target> {
    origins
        .iter()
        .enumerate()
        .map(|(id, origin)| Target {
            id,
            origin: origin.clone(),
            model: "vision:latest".into(),
            digest: DIGEST.into(),
        })
        .collect()
}
async fn plan(origins: &[String], limit: Option<u32>, running: Option<usize>) -> Plan {
    discover_as(&MemoryStore::default(), &targets(origins), limit, running).await
}
/// Windows retries a refused connection until the connect timeout, so a closed
/// port reads as `timed_out` there.
fn reasons(plan: &Plan) -> Vec<&str> {
    plan.observations
        .iter()
        .map(|o| match o.reason.as_str() {
            "timed_out" => "offline",
            reason => reason,
        })
        .collect()
}

#[tokio::test]
async fn running_computer_is_first_and_the_others_follow_by_speed() {
    let origins = [
        serve(computer(150, "a")).await,
        serve(computer(20, "b")).await,
        serve(computer(150, "c")).await,
    ];
    // Slot 2 runs the job. It is as fast as slot 0 and slower than slot 1.
    let origins_fast_self = [
        serve(computer(300, "a")).await,
        serve(computer(150, "b")).await,
        serve(computer(155, "c")).await,
    ];
    assert_eq!(
        plan(&origins_fast_self, None, Some(2)).await.order,
        [2, 1, 0]
    );
    // More than 1.2 times the fastest other one: passed over, kept as the last resort.
    let slow = plan(&origins, None, Some(2)).await;
    assert_eq!(slow.order, [1, 0, 2]);
    assert_eq!(reasons(&slow), ["ready", "ready", "slow_local"]);
}

#[tokio::test]
async fn slow_computer_that_is_alone_is_used_and_says_so() {
    let origins = [away().await, serve(computer(1100, "b")).await];
    let alone = plan(&origins, Some(1), Some(1)).await;
    assert_eq!(alone.order, [1]);
    assert_eq!(reasons(&alone), ["offline", "slow_only"]);
}

#[tokio::test]
async fn a_computer_over_the_limit_is_passed_over() {
    let origins = [
        serve(computer(1100, "a")).await,
        serve(computer(20, "b")).await,
        serve(computer(1100, "c")).await,
    ];
    let over = plan(&origins, Some(1), Some(0)).await;
    assert_eq!(over.order, [1, 0]);
    assert_eq!(reasons(&over), ["slow_local", "ready", "slow"]);
}

#[tokio::test]
async fn a_slow_other_computer_alone_is_not_used() {
    let origins = [away().await, serve(computer(1100, "b")).await];
    let none = plan(&origins, Some(1), Some(0)).await;
    assert!(none.order.is_empty());
    assert_eq!(reasons(&none), ["offline", "slow"]);
}

#[tokio::test]
async fn nothing_works_gives_an_empty_plan_with_the_reasons() {
    let origins = [away().await, away().await];
    let none = plan(&origins, None, Some(0)).await;
    assert!(none.order.is_empty());
    assert_eq!(reasons(&none), ["offline", "offline"]);
}

#[tokio::test]
async fn the_same_computer_under_two_addresses_counts_once() {
    let origins = [
        serve(computer(20, "a")).await,
        serve(computer(20, "a")).await,
        serve(computer(20, "b")).await,
    ];
    let own = plan(&origins, None, Some(1)).await;
    assert_eq!(own.order, [1, 2]);
    assert_eq!(reasons(&own), ["self_alias", "ready", "ready"]);
    let other = plan(&origins, None, Some(2)).await;
    assert_eq!(other.order, [2, 0]);
    assert_eq!(reasons(&other), ["ready", "duplicate_host", "ready"]);
}

#[tokio::test]
async fn an_unreachable_own_address_does_not_hide_the_reachable_one() {
    // No slot is named: both loopback addresses are recognised as this computer.
    let origins = [away().await, serve(computer(20, "a")).await];
    let found = plan(&origins, None, None).await;
    assert_eq!(found.order, [1]);
    assert_eq!(reasons(&found), ["offline", "ready"]);
}

/// Ages every hold in the saved measurements, as if five minutes had passed.
fn let_holds_expire(store: &MemoryStore) {
    let mut saved: Value = serde_json::from_slice(&store.load().unwrap()).unwrap();
    for entry in saved["entries"].as_array_mut().unwrap() {
        if entry["hold_until"] != 0 {
            entry["hold_until"] = json!(1);
        }
    }
    store.save(&serde_json::to_vec(&saved).unwrap());
}

#[tokio::test]
async fn a_passed_over_computer_is_measured_again_and_returns() {
    let delay = Arc::new(AtomicU64::new(1100));
    let origins = [
        away().await,
        serve_changing(computer(1100, "b"), delay.clone()).await,
    ];
    let store = MemoryStore::default();
    let targets = targets(&origins);
    let slow = discover_as(&store, &targets, Some(1), Some(0)).await;
    assert!(slow.order.is_empty());
    delay.store(20, Ordering::SeqCst);
    let_holds_expire(&store);
    let again = discover_as(&store, &targets, Some(1), Some(0)).await;
    assert_eq!(again.order, [1]);
}

#[tokio::test]
async fn a_slow_own_computer_keeps_hosted_services_out() {
    let origins = [away().await, serve(computer(1100, "b")).await];
    assert!(!plan(&origins, Some(1), Some(0)).await.allows_hosted());
    let nothing = [away().await, away().await];
    assert!(plan(&nothing, None, Some(0)).await.allows_hosted());
}

#[tokio::test]
async fn a_model_that_is_gone_is_told_from_one_that_was_pulled_anew() {
    let origins = [
        serve(computer(20, "a")).await,
        serve(computer(20, "b")).await,
        serve(computer(20, "c")).await,
    ];
    let mut targets = targets(&origins);
    targets[0].model = "removed:8b".into();
    targets[1].digest = "b".repeat(64);
    let plan = discover_as(&MemoryStore::default(), &targets, None, None).await;
    assert_eq!(reasons(&plan), ["missing_model", "changed_model", "ready"]);
    assert_eq!(plan.order, [2]);
}
