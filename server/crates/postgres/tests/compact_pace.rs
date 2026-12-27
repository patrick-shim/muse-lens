//! The shared pace on the disconnected compact fixture, with invented logins only.
use muselens_core::{
    contracts::{
        Validate,
        pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest},
    },
    control::Pace,
    pace::{FACTOR_AFTER_429, POST_LIMITS, WaitReason},
};
use muselens_core::{pace::Speed, web_views::LibraryOverview};
use muselens_postgres::{
    pace::{PaceRepository, waiting_computers},
    web_library::LibraryRepository,
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use uuid::Uuid;

const HOUR: i64 = 3_600;
fn ask(login: &str, wants: &str) -> PaceAskRequest {
    PaceAskRequest::decode(json!({"login":login,"wants":wants})).unwrap()
}
fn slow_down(login: &str, round: i64) -> PaceSlowDownRequest {
    PaceSlowDownRequest::decode(json!({"login":login,"round":round})).unwrap()
}
fn waits_for(answer: &PaceAnswer, reason: WaitReason, seconds: i64) {
    assert!(!answer.granted);
    let wait = answer.wait.as_ref().unwrap();
    assert_eq!(wait.reason, reason);
    let left = wait.seconds.unwrap();
    assert!((seconds - 120..=seconds).contains(&left), "{left}");
}
async fn records(pool: &PgPool) -> Vec<(i64, String, i64, Value)> {
    sqlx::query_as(
        "SELECT id::bigint,name,revision_no::bigint,document FROM library.settings
         WHERE category='pace' ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}
/// Put the record of the login that waits back in time, as if the seconds had passed.
async fn pass(pool: &PgPool, name: &str, seconds: i64) {
    let text: String = sqlx::query_scalar(
        "SELECT document::text FROM library.settings WHERE category='pace' AND name=$1",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap();
    let mut document: Value = serde_json::from_str(&text).unwrap();
    let earlier = |value: &mut Value| {
        if let Some(at) = value.as_i64() {
            *value = json!(at - seconds);
        }
    };
    for key in [
        "seen_at",
        "work_started_at",
        "last_action_at",
        "calm_day_started_at",
        "wait_until",
    ] {
        earlier(&mut document[key]);
    }
    for group in document["actions"].as_array_mut().unwrap() {
        earlier(&mut group[0]);
    }
    sqlx::query("UPDATE library.settings SET document=$2 WHERE category='pace' AND name=$1")
        .bind(name)
        .bind(document)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn computers_share_the_pace_of_one_login() {
    let socket = std::path::PathBuf::from(
        std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET").expect("Explicit disposable socket"),
    );
    assert!(socket.is_absolute() && socket.is_dir());
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(
            PgConnectOptions::new()
                .socket(&socket)
                .port(5432)
                .username("muselens_runtime")
                .database("muselens_review")
                .ssl_mode(PgSslMode::Disable),
        )
        .await
        .unwrap();
    let isolated: bool = sqlx::query_scalar(
        "SELECT current_database()='muselens_review' AND current_user='muselens_runtime'
         AND current_setting('listen_addresses')=''",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(isolated);
    let pace = PaceRepository::new(pool.clone(), vec![42; 64]).unwrap();
    let computers = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let (shared, other) = ("71000000001", "71000000002");

    // Three computers ask at the same moment, also for a login nobody knew yet.
    let mut questions = tokio::task::JoinSet::new();
    for computer in computers {
        for _ in 0..15 {
            let pace = pace.clone();
            questions.spawn(async move {
                pace.ask(computer, Uuid::new_v4(), &ask(shared, "action"))
                    .await
                    .unwrap()
            });
        }
    }
    let answers = questions.join_all().await;
    let (_, limit) = POST_LIMITS[0];
    let granted: Vec<_> = answers.iter().filter(|a| a.granted).collect();
    assert_eq!(granted.len() as i64, limit);
    for answer in granted {
        assert_eq!(answer.use_within_seconds, Some(30));
        assert!(answer.rest_in_seconds.unwrap() <= 50 * 60);
    }
    for answer in answers.iter().filter(|a| !a.granted) {
        waits_for(answer, WaitReason::Limit, 640);
        PaceAnswer::decode(serde_json::to_value(answer).unwrap()).unwrap();
    }
    let stored = records(&pool).await;
    assert_eq!(stored.len(), 1);
    assert_eq!((stored[0].1.len(), stored[0].2), (64, 1));
    assert!(!stored[0].3.to_string().contains(shared));
    // Another secret finds nothing.
    let elsewhere = PaceRepository::new(pool.clone(), vec![43; 64]).unwrap();
    let answer = elsewhere
        .ask(computers[0], Uuid::new_v4(), &ask(shared, "nothing"))
        .await
        .unwrap();
    assert_eq!((answer.wait, answer.change), (None, 0));

    // Both computers met the same 429. It counts once, all wait, another login does not.
    let slowed = slow_down(shared, 0);
    let (first, second) = tokio::join!(
        pace.slow_down(computers[0], Uuid::new_v4(), &slowed),
        pace.slow_down(computers[1], Uuid::new_v4(), &slowed),
    );
    for answer in [first.unwrap(), second.unwrap()] {
        waits_for(&answer, WaitReason::SlowDown, 8 * HOUR);
        assert_eq!((answer.round, answer.factor), (1, FACTOR_AFTER_429));
    }
    for (computer, wants) in [(computers[2], "action"), (computers[0], "photos")] {
        let answer = pace
            .ask(computer, Uuid::new_v4(), &ask(shared, wants))
            .await
            .unwrap();
        waits_for(&answer, WaitReason::SlowDown, 8 * HOUR);
    }
    let answer = pace
        .ask(computers[0], Uuid::new_v4(), &ask(other, "action"))
        .await
        .unwrap();
    assert!(answer.granted);
    let waiting = waiting_computers(&pool).await.unwrap();
    assert!(
        waiting
            .iter()
            .any(|(id, wait)| *id == computers[2] && wait.reason == WaitReason::SlowDown)
    );

    // The next ones wait 16 and 24 hours. The fourth stops until the owner goes on.
    let name = &stored[0].1;
    for (round, hours) in [(1, 8), (2, 16)] {
        pass(&pool, name, hours * HOUR).await;
        let action = ask(shared, "action");
        let answer = pace.ask(computers[1], Uuid::new_v4(), &action).await;
        assert!(answer.unwrap().granted);
        let answer = pace
            .slow_down(computers[1], Uuid::new_v4(), &slow_down(shared, round))
            .await
            .unwrap();
        waits_for(&answer, WaitReason::SlowDown, (hours + 8) * HOUR);
    }
    pass(&pool, name, 24 * HOUR).await;
    let fourth = pace
        .slow_down(computers[2], Uuid::new_v4(), &slow_down(shared, 3))
        .await
        .unwrap();
    let wait = fourth.wait.unwrap();
    assert_eq!((wait.reason, wait.seconds), (WaitReason::Stopped, None));
    pass(&pool, name, 500 * HOUR).await;
    let action = ask(shared, "action");
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert_eq!(answer.unwrap().wait.unwrap().reason, WaitReason::Stopped);
    let go_on = PaceGoOnRequest::decode(json!({"login":shared,"round":4})).unwrap();
    let answer = pace.go_on(computers[0], Uuid::new_v4(), &go_on).await;
    assert_eq!(answer.unwrap().wait, None);
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert!(answer.unwrap().granted);

    // A record that cannot be read gives no permit.
    sqlx::query(
        "UPDATE library.settings SET document='{\"version\":2}' WHERE category='pace' AND name=$1",
    )
    .bind(name)
    .execute(&pool)
    .await
    .unwrap();
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert!(answer.is_err());
    // Leave nothing behind that stops the other readers of the fixture.
    sqlx::query("UPDATE library.settings SET document=$2 WHERE category='pace' AND name=$1")
        .bind(name)
        .bind(&stored[0].3)
        .execute(&pool)
        .await
        .unwrap();

    // Lists have their own record beside the login's, which stays as an earlier server reads it.
    let third = "71000000003";
    let computer = computers[0];
    let list = ask(third, "list");
    for _ in 0..30 {
        let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
        assert!(answer.granted && answer.use_within_seconds.is_some());
    }
    let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 640);
    let logins = records(&pool).await;
    assert!(
        logins
            .iter()
            .all(|(.., login)| login.get("lists").is_none())
    );

    // The owner's choice holds from the next question on, for every login.
    let library = LibraryRepository::new(pool.clone());
    let speed = async |speed| library.choose_speed(speed, "fixture").await.unwrap();
    assert_eq!(library.speed().await.unwrap().speed, Speed::Normal);
    let page = ask(third, "action");
    assert_eq!(speed(Speed::Slow).await.speed, Speed::Slow);
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    assert_eq!((answer.granted, answer.factor), (true, 2));
    for _ in 0..2 {
        assert_eq!(speed(Speed::Fast).await.speed, Speed::Fast);
    }
    for _ in 0..49 {
        let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
        assert_eq!((answer.granted, answer.factor), (true, 1));
    }
    let now = speed(Speed::Normal).await;
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 640);
    let used = now.used.last().unwrap();
    assert_eq!((used.last_hour.posts, used.last_hour.lists), (50, 30));
    assert_eq!(used.busiest_hour, used.last_24_hours);
    pool.close().await;
}
