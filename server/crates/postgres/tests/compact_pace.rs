//! The shared pace on the disconnected compact fixture, with invented logins only.
use muselens_core::{
    base::hours::{Hours, Window},
    collection::pace::Speed,
    contracts::web::{
        CountChange, DevelopingChange, FreeChange, HoursChange, SlowdownChange, SpeedChange,
    },
    services::web_views::LibraryOverview,
};
use muselens_core::{
    base::security::derive_login_name,
    collection::pace::{FACTOR_AFTER_429, LoginPace, Report, WaitReason, Wanted},
    contracts::{
        Validate,
        pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest},
    },
    services::control::Pace,
};
use muselens_postgres::{
    collection::pace::{PaceRepository, waiting_computers},
    screens::library::LibraryRepository,
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use uuid::Uuid;

const HOUR: i64 = 3_600;
const KEY: [u8; 64] = [42; 64];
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
/// Put the record of all logins and its copies back in time, as if the seconds had passed.
async fn pass(pool: &PgPool, seconds: i64) {
    let stored: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id::bigint,document::text FROM library.settings WHERE category IN ('pace','pace_together')",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    for (id, text) in stored {
        let mut document: Value = serde_json::from_str(&text).unwrap();
        let earlier = |value: &mut Value| {
            if let Some(at) = value.as_i64() {
                *value = json!(at - seconds);
            }
        };
        let pace = if document.get("pace").is_some() {
            &mut document["pace"]
        } else {
            &mut document
        };
        for key in [
            "seen_at",
            "work_started_at",
            "last_action_at",
            "calm_day_started_at",
            "wait_until",
        ] {
            earlier(&mut pace[key]);
        }
        for group in pace["actions"].as_array_mut().unwrap() {
            earlier(&mut group[0]);
        }
        sqlx::query("UPDATE library.settings SET document=$2 WHERE id=$1")
            .bind(id)
            .bind(document)
            .execute(pool)
            .await
            .unwrap();
    }
}
/// As if no app had ever asked.
async fn forget(owner: &PgPool) {
    sqlx::query("DELETE FROM library.settings WHERE category LIKE 'pace%'")
        .execute(owner)
        .await
        .unwrap();
}
/// What an earlier server kept of a login.
async fn counted_apart(pool: &PgPool, login: &str, pace: &LoginPace, lists: Option<Value>) {
    let name = derive_login_name(&KEY, login);
    for (category, document) in [("pace", Some(json!(pace))), ("pace_lists", lists)] {
        let Some(document) = document else { continue };
        sqlx::query(
            "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
             VALUES($1,$2,1,1,$3,'pace',clock_timestamp(),true)
             ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document",
        )
        .bind(category)
        .bind(&name)
        .bind(document)
        .execute(pool)
        .await
        .unwrap();
    }
}
async fn pool_as(user: &str) -> PgPool {
    let socket = std::path::PathBuf::from(
        std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET").expect("Explicit disposable socket"),
    );
    assert!(socket.is_absolute() && socket.is_dir());
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(
            PgConnectOptions::new()
                .socket(&socket)
                .port(5432)
                .username(user)
                .database("muselens_review")
                .ssl_mode(PgSslMode::Disable),
        )
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn computers_share_one_pace() {
    let (pool, owner) = (pool_as("muselens_runtime").await, pool_as("postgres").await);
    let isolated: bool = sqlx::query_scalar(
        "SELECT current_database()='muselens_review' AND current_user='muselens_runtime'
         AND current_setting('listen_addresses')=''",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(isolated);
    let pace = PaceRepository::new(pool.clone(), KEY.to_vec()).unwrap();
    forget(&owner).await;
    let computers = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let (shared, other) = ("71000000001", "71000000002");

    // At any time of the day. The hours have their own part at the end.
    let library = LibraryRepository::new(pool.clone());
    let hours = async |on, windows| {
        let change = SpeedChange {
            hours: Some(HoursChange {
                on,
                windows: Some(windows),
            }),
            ..SpeedChange::default()
        };
        library.change_speed(&change, "fixture").await.unwrap()
    };
    let first = library.speed().await.unwrap();
    // The owner chose nothing yet.
    assert_eq!(first.speed, Speed::Normal);
    let fast = SpeedChange {
        speed: Some(Speed::Fast),
        ..SpeedChange::default()
    };
    library.change_speed(&fast, "fixture").await.unwrap();
    let first = first.hours;
    assert!(!first.on && first.windows.len() == 2);
    assert_eq!(hours(false, first.windows).await.hours.opens_at, None);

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
    let (_, limit) = Speed::Fast.stage().posts[0];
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
    // Another secret finds the same.
    let elsewhere = PaceRepository::new(pool.clone(), vec![43; 64]).unwrap();
    let answer = elsewhere
        .ask(computers[0], Uuid::new_v4(), &ask(shared, "nothing"))
        .await
        .unwrap();
    waits_for(&answer, WaitReason::Limit, 640);

    // Both computers met the same 429. It counts once, and all wait, whatever
    // login they have.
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
        for login in [shared, other] {
            let answer = pace
                .ask(computer, Uuid::new_v4(), &ask(login, wants))
                .await
                .unwrap();
            waits_for(&answer, WaitReason::SlowDown, 8 * HOUR);
        }
    }
    let waiting = waiting_computers(&pool).await.unwrap();
    assert!(waiting.iter().any(|(id, (wait, limit))| *id == computers[2]
        && wait.reason == WaitReason::SlowDown
        && limit.is_none()));

    // The next ones wait 16 and 24 hours. The fourth stops until the owner goes on.
    for (round, hours) in [(1, 8), (2, 16)] {
        pass(&pool, hours * HOUR).await;
        let action = ask(shared, "action");
        let answer = pace.ask(computers[1], Uuid::new_v4(), &action).await;
        assert!(answer.unwrap().granted);
        let answer = pace
            .slow_down(computers[1], Uuid::new_v4(), &slow_down(shared, round))
            .await
            .unwrap();
        waits_for(&answer, WaitReason::SlowDown, (hours + 8) * HOUR);
    }
    pass(&pool, 24 * HOUR).await;
    let fourth = pace
        .slow_down(computers[2], Uuid::new_v4(), &slow_down(shared, 3))
        .await
        .unwrap();
    let wait = fourth.wait.unwrap();
    assert_eq!((wait.reason, wait.seconds), (WaitReason::Stopped, None));
    pass(&pool, 500 * HOUR).await;
    let action = ask(shared, "action");
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert_eq!(answer.unwrap().wait.unwrap().reason, WaitReason::Stopped);
    let go_on = PaceGoOnRequest::decode(json!({"login":shared,"round":4})).unwrap();
    let answer = pace.go_on(computers[0], Uuid::new_v4(), &go_on).await;
    assert_eq!(answer.unwrap().wait, None);
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert!(answer.unwrap().granted);

    // A record that cannot be read gives no permit, and hides nothing else on the screens.
    sqlx::query(
        "UPDATE library.settings SET document='{\"version\":2}' WHERE category='pace_together'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let answer = pace.ask(computers[0], Uuid::new_v4(), &action).await;
    assert!(answer.is_err());
    assert!(waiting_computers(&pool).await.unwrap().is_empty());
    assert!(library.speed().await.unwrap().used.is_empty());

    // An earlier server reads the copy of a login and its lists beside it.
    forget(&owner).await;
    let third = "71000000003";
    let computer = computers[0];
    let list = ask(third, "list");
    for _ in 0..84 {
        let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
        assert!(answer.granted && answer.use_within_seconds.is_some());
    }
    let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 310);
    let logins = records(&pool).await;
    let lists: Value = sqlx::query_scalar(
        "SELECT document FROM library.settings WHERE category='pace_lists' AND name=$1",
    )
    .bind(&logins.last().unwrap().1)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        logins
            .iter()
            .all(|(.., login)| login.get("lists").is_none())
    );

    assert_eq!(lists[0][1].as_i64().unwrap(), 84);

    // The owner's choice holds from the next question on, for every login.
    let speed = async |speed| {
        let change = SpeedChange {
            speed: Some(speed),
            ..SpeedChange::default()
        };
        library.change_speed(&change, "fixture").await.unwrap()
    };
    assert_eq!(library.speed().await.unwrap().speed, Speed::Fast);
    let page = ask(third, "action");
    assert_eq!(speed(Speed::Slow).await.speed, Speed::Slow);
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    assert_eq!((answer.granted, answer.factor), (true, 2));
    for _ in 0..2 {
        assert_eq!(speed(Speed::Fast).await.speed, Speed::Fast);
    }
    for _ in 0..34 {
        let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
        assert_eq!((answer.granted, answer.factor), (true, 1));
    }
    let now = speed(Speed::Normal).await;
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 640);
    let used = now.used.last().unwrap();
    assert_eq!((used.last_hour.posts, used.last_hour.lists), (35, 84));
    assert_eq!(used.busiest_hour, used.last_24_hours);

    // What was chosen with an earlier server keeps its 500 posts, and that one finds the
    // nearest to what is chosen here.
    let stored = async |document: Value| {
        sqlx::query(
            "UPDATE library.settings SET document=$1 WHERE category='speed' AND name='collection'",
        )
        .bind(document)
        .execute(&pool)
        .await
        .unwrap();
        library.speed().await.unwrap().speed
    };
    let here: Value = sqlx::query_scalar(
        "SELECT document FROM library.settings WHERE category='speed' AND name='collection'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(here, json!({"stage":"normal","speed":"normal"}));
    for (before, now) in [
        ("normal", Speed::Normal),
        ("fast", Speed::Normal),
        ("slow", Speed::Slow),
    ] {
        assert_eq!(stored(json!({"speed":before})).await, now);
    }
    assert_eq!(speed(Speed::Fast).await.speed, Speed::Fast);
    // The day begins anew. The ten minutes and what was opened stay.
    let counted = library.speed().await.unwrap().counted.unwrap();
    assert_eq!(
        (counted.posts, counted.lists, counted.since),
        (35, 84, None)
    );
    // Its group of ten seconds counts, so that nothing slips through.
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    let anew = SpeedChange {
        count: Some(CountChange::Anew),
        ..SpeedChange::default()
    };
    let now = library.change_speed(&anew, "fixture").await.unwrap();
    let counted = now.counted.unwrap();
    assert_eq!((counted.posts, counted.lists), (0, 0));
    assert!(counted.since.is_some());
    assert_eq!(now.used[0].last_24_hours.posts, 35);
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 640);
    sqlx::query("DELETE FROM library.settings WHERE category='speed' AND name='counted'")
        .execute(&owner)
        .await
        .unwrap();

    // The owner's hours, half a day away from now.
    forget(&owner).await;
    let now: i64 =
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())::bigint+32400)%86400/60")
            .fetch_one(&pool)
            .await
            .unwrap();
    let from = if now < 720 { 1_380 } else { 0 };
    let window = Window {
        from,
        to: from + 60,
    };
    let closed = hours(true, vec![window]).await.hours.opens_at.unwrap();
    let list = ask("71000000009", "list");
    let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
    let wait = answer.wait.unwrap();
    assert_eq!(wait.reason, WaitReason::Limit);
    assert_eq!(wait.until, Some(closed.clone()));
    let free = async |free| {
        let change = SpeedChange {
            free: Some(free),
            ..SpeedChange::default()
        };
        let changed = library.change_speed(&change, "fixture").await;
        changed.unwrap().hours
    };
    assert_eq!(free(FreeChange::Once).await.free_until, Some(closed));
    let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
    assert!(answer.granted);
    assert!(free(FreeChange::End).await.opens_at.is_some());
    // The suites after this one use the same database at any time of the day.
    assert!(!hours(false, vec![window]).await.hours.on);
    forget(&owner).await;
    // What a long list still needs is kept for the next question of another computer.
    let ahead = async |computer, long_list: Option<i64>| {
        let question = PaceAskRequest {
            long_list,
            ..ask("71000000010", "nothing")
        };
        let answer = pace.ask(computer, Uuid::new_v4(), &question).await.unwrap();
        answer.lists_ahead.unwrap()[0].lists
    };
    let [mac, pc, _] = computers;
    let all = ahead(mac, Some(80)).await;
    assert_eq!(ahead(pc, None).await, all - 80);
    assert_eq!(ahead(mac, None).await, all);
    forget(&owner).await;
    // The owner takes back what a 429 left. The copies of the logins do not bring it back.
    // Only a login that asked for something in the last day is among those of the owner's page.
    let list = ask("71000000011", "list");
    let answer = pace.ask(mac, Uuid::new_v4(), &list).await.unwrap();
    assert!(answer.granted);
    let answer = pace
        .slow_down(mac, Uuid::new_v4(), &slow_down("71000000011", 0))
        .await
        .unwrap();
    waits_for(&answer, WaitReason::SlowDown, 28_800);
    assert!(library.speed().await.unwrap().lowered.unwrap().refused);
    let lift = SpeedChange {
        slowdown: Some(SlowdownChange::Lift),
        ..SpeedChange::default()
    };
    for _ in 0..2 {
        let now = library.change_speed(&lift, "fixture").await.unwrap();
        assert_eq!(now.lowered, None);
        let question = ask("71000000012", "nothing");
        let answer = pace.ask(pc, Uuid::new_v4(), &question).await.unwrap();
        waits_for(&answer, WaitReason::SlowDown, 28_800);
        assert_eq!(answer.factor, 1);
    }
    forget(&owner).await;
    // Developer mode is kept with the pace. The hours are told as set aside, a new start of the
    // server finds it, and the next 429 ends it for every computer.
    let develop = async |to| {
        let change = SpeedChange {
            developing: Some(to),
            ..SpeedChange::default()
        };
        library.change_speed(&change, "fixture").await
    };
    assert!(hours(true, vec![window]).await.hours.opens_at.is_some());
    let on = develop(DevelopingChange::Begin).await.unwrap();
    let until = on.developing.unwrap().until;
    assert_eq!(on.hours.free_until, Some(until.clone()));
    assert_eq!(on.hours.day_free_until, Some(until.clone()));
    assert_eq!(on.hours.opens_at, None);
    let page = ask("71000000010", "action");
    for _ in 0..40 {
        let answer = pace.ask(mac, Uuid::new_v4(), &page).await.unwrap();
        assert!(answer.granted);
    }
    let again = LibraryRepository::new(pool.clone()).speed().await.unwrap();
    assert_eq!(again.developing.unwrap().until, until);
    let off = develop(DevelopingChange::End).await.unwrap();
    assert_eq!((off.developing, off.hours.free_until), (None, None));
    let answer = pace.ask(mac, Uuid::new_v4(), &page).await.unwrap();
    assert_eq!(answer.wait.unwrap().reason, WaitReason::Limit);
    develop(DevelopingChange::Begin).await.unwrap();
    pace.slow_down(pc, Uuid::new_v4(), &slow_down("71000000010", 0))
        .await
        .unwrap();
    assert_eq!(library.speed().await.unwrap().developing, None);
    let refused = develop(DevelopingChange::Begin).await.unwrap_err();
    assert_eq!(refused.code, "developing_waits");
    assert!(!hours(false, vec![window]).await.hours.on);
    forget(&owner).await;
    apart(&pool, &pace, computers).await;
    forget(&owner).await;
    pool.close().await;
}

/// The logins were counted by themselves until now, or are again by an earlier server.
async fn apart(pool: &PgPool, pace: &PaceRepository, [mac, pc, _]: [Uuid; 3]) {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(pool)
            .await
            .unwrap();
    let used = |posts: i64, at: i64| {
        let mut one = LoginPace::new(at).with(Speed::Fast, Hours::off(), Default::default());
        for _ in 0..posts {
            let question = (mac, Uuid::new_v4());
            assert!(
                one.ask(at, question, Wanted::Action, false, Report::default())
                    .granted
            );
        }
        one
    };
    let refused = |mut one: LoginPace, at| {
        one.slow_down(at, (mac, Uuid::new_v4()), one.round(), None, false);
        one
    };
    let (first, second) = ("71000000011", "71000000012");
    let library = LibraryRepository::new(pool.clone());
    let posts = async || {
        let used = library.speed().await.unwrap().used;
        assert_eq!(used.len(), 1);
        used[0].last_24_hours
    };
    // One of them met its second 429 ten hours ago and still waits for six. The other worked.
    let slowed = refused(
        refused(used(20, now - 19 * HOUR), now - 19 * HOUR),
        now - 19 * HOUR,
    );
    let mut slowed = serde_json::to_value(slowed).unwrap();
    slowed["wait_until"] = json!(now + 6 * HOUR);
    let slowed: LoginPace = serde_json::from_value(slowed).unwrap();
    let lists = json!([[now - 2 * HOUR, 7]]);
    counted_apart(pool, first, &slowed, Some(json!([]))).await;
    counted_apart(pool, second, &used(30, now - 2 * HOUR), Some(lists)).await;
    // An old one says nothing any more.
    let old = refused(used(9, now - 800 * HOUR), now - 800 * HOUR);
    counted_apart(pool, "71000000013", &old, None).await;
    // It shows before anybody asked, and holds from the first question on.
    let opened = posts().await;
    assert_eq!((opened.posts, opened.lists), (50, 7));
    let asked = pace.ask(mac, Uuid::new_v4(), &ask(second, "nothing")).await;
    assert_eq!(asked.unwrap().round, slowed.round());
    // The 429 that an app met just before it could hear of the new count is a new one.
    let round = slowed.round();
    assert!(round > 0);
    let late = pace
        .slow_down(pc, Uuid::new_v4(), &slow_down(second, 0))
        .await
        .unwrap();
    assert_eq!((late.round, late.factor), (round + 1, FACTOR_AFTER_429));
    let again = pace
        .slow_down(mac, Uuid::new_v4(), &slow_down(second, 0))
        .await
        .unwrap();
    assert_eq!(again.round, round + 1);
    for login in [first, second, "71000000014"] {
        let wanted = ask(login, "action");
        let answer = pace.ask(pc, Uuid::new_v4(), &wanted).await.unwrap();
        assert_eq!(answer.wait.unwrap().reason, WaitReason::SlowDown);
        assert_eq!(answer.factor, FACTOR_AFTER_429);
    }
    assert_eq!(posts().await, opened);

    // Every login has the whole of it, also a new one, for an earlier server.
    let copies = records(pool).await;
    assert_eq!(copies.len(), 4);
    assert!(copies.iter().all(|copy| copy.3 == copies[0].3));
    // That one opens three more posts, and they are added once.
    let mut there: LoginPace = serde_json::from_value(copies[0].3.clone()).unwrap();
    let later = there.seen_at() + 1;
    let by_hand = Report {
        by_hand: 3,
        ..Report::default()
    };
    there.ask(
        later,
        (mac, Uuid::new_v4()),
        Wanted::Nothing,
        false,
        by_hand,
    );
    counted_apart(pool, second, &there, Some(json!([[now - 2 * HOUR, 7]]))).await;
    assert_eq!((posts().await.posts, posts().await.lists), (53, 7));
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let wanted = ask(first, "action");
    let answer = pace.ask(mac, Uuid::new_v4(), &wanted).await.unwrap();
    assert_eq!(answer.wait.unwrap().reason, WaitReason::SlowDown);
    assert_eq!((posts().await.posts, posts().await.lists), (53, 7));

    // A login that is new there knows no wait. The copies beside it do.
    let fresh = used(4, now - HOUR);
    counted_apart(pool, "71000000015", &fresh, Some(json!([]))).await;
    let answer = pace.ask(mac, Uuid::new_v4(), &wanted).await.unwrap();
    assert_eq!(answer.wait.unwrap().reason, WaitReason::SlowDown);
    assert_eq!((answer.factor, posts().await.posts), (FACTOR_AFTER_429, 57));

    // The clock of the database was set back before that server met a 429.
    let copies = records(pool).await;
    let mut back: LoginPace = serde_json::from_value(copies[0].3.clone()).unwrap();
    let (round, earlier) = (back.round(), back.seen_at() - HOUR);
    back.slow_down(earlier, (pc, Uuid::new_v4()), round, None, false);
    assert_eq!(back.round(), round + 1);
    // The longest of the waits: this one, or the one from before in the copies.
    let ends = |pace: &LoginPace| serde_json::to_value(pace).unwrap()["wait_until"].as_i64();
    let ends = ends(&back).max(copies[0].3["wait_until"].as_i64());
    counted_apart(pool, first, &back, Some(json!([]))).await;
    let answer = pace.ask(mac, Uuid::new_v4(), &wanted).await.unwrap();
    assert_eq!(answer.round, round + 1);
    let until = answer.wait.unwrap().until.unwrap();
    let until = serde_json::to_value(until).unwrap();
    let until = chrono::DateTime::parse_from_rfc3339(until.as_str().unwrap());
    assert_eq!(Some(until.unwrap().timestamp()), ends);
    assert!(posts().await.posts >= 57);
}
