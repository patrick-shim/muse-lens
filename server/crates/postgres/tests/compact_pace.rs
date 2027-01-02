//! The shared pace on the disconnected compact fixture, with invented logins only.
use muselens_core::{
    base::hours::{BY_DAY, Hours, Window},
    collection::pace::{Limited, Speed},
    contracts::web::{
        BeginChange, BeginsLater, CountChange, DevelopingChange, FreeChange, HoursChange,
        SlowdownChange, SpeedChange, SpeedState,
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
/// The clock of the database, which is the only one of the pace, as it goes in these tests: by day
/// and at night whenever they run.
struct Clock<'a>(&'a PgPool);
impl<'a> Clock<'a> {
    async fn new(owner: &'a PgPool) -> Self {
        sqlx::raw_sql(
            "DROP SCHEMA IF EXISTS fixture_clock CASCADE;
             CREATE SCHEMA fixture_clock;
             CREATE TABLE fixture_clock.ahead AS SELECT 0::bigint AS seconds;
             CREATE FUNCTION fixture_clock.clock_timestamp() RETURNS timestamptz LANGUAGE sql VOLATILE
              AS 'SELECT pg_catalog.clock_timestamp()+make_interval(secs=>seconds) FROM fixture_clock.ahead';
             GRANT USAGE ON SCHEMA fixture_clock TO muselens_runtime;
             GRANT SELECT ON fixture_clock.ahead TO muselens_runtime;",
        )
        .execute(owner)
        .await
        .unwrap();
        Self(owner)
    }
    async fn now(&self) -> i64 {
        sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM fixture_clock.clock_timestamp()))::bigint",
        )
        .fetch_one(self.0)
        .await
        .unwrap()
    }
    /// It goes on until the clock on the wall shows this the next time.
    async fn goes_on_until(&self, hour: i64, minute: i64) -> i64 {
        let from = hour * 60 + minute;
        let then = Hours {
            windows: vec![Window { from, to: from + 1 }],
            ..Hours::default()
        };
        let now = self.now().await;
        let then = then.opens(now);
        sqlx::query("UPDATE fixture_clock.ahead SET seconds=seconds+$1")
            .bind(then - now)
            .execute(self.0)
            .await
            .unwrap();
        then
    }
    async fn goes_on(&self, seconds: i64) {
        sqlx::query("UPDATE fixture_clock.ahead SET seconds=seconds+$1")
            .bind(seconds)
            .execute(self.0)
            .await
            .unwrap();
    }
    async fn ends(self) {
        sqlx::raw_sql("DROP SCHEMA fixture_clock CASCADE")
            .execute(self.0)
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
                // Before the clock is there, and after, it is the one of the database.
                .options([("search_path", "fixture_clock,pg_catalog")])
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
    let clock = Clock::new(&owner).await;
    clock.goes_on_until(12, 0).await;
    let computers = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let (shared, other) = ("71000000001", "71000000002");

    // By day. The hours have their own part at the end.
    let library = LibraryRepository::new(pool.clone());
    let hours = async |on, windows| {
        let change = SpeedChange {
            hours: Some(HoursChange {
                on,
                windows: Some(windows),
            }),
            ..SpeedChange::default()
        };
        library
            .change_speed(&change, "fixture", None)
            .await
            .unwrap()
    };
    let first = library.speed(None).await.unwrap();
    // The owner chose nothing yet.
    assert_eq!(first.speed, Speed::Normal);
    let fast = SpeedChange {
        speed: Some(Speed::Fast),
        ..SpeedChange::default()
    };
    library.change_speed(&fast, "fixture", None).await.unwrap();
    let first = first.hours;
    // The whole day, and an older screen that turns them off is told the same.
    assert_eq!((first.on, &first.windows[..]), (true, &[BY_DAY][..]));
    assert_eq!(hours(false, first.windows.clone()).await.hours, first);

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
    let limit = muselens_core::collection::pace::POSTS_AT_ONCE;
    let granted: Vec<_> = answers.iter().filter(|a| a.granted).collect();
    assert_eq!(granted.len() as i64, limit);
    for answer in granted {
        assert_eq!(answer.use_within_seconds, Some(30));
        assert!(answer.rest_in_seconds.unwrap() <= 50 * 60);
    }
    for answer in answers.iter().filter(|a| !a.granted) {
        waits_for(answer, WaitReason::Limit, 49);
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
    waits_for(&answer, WaitReason::Limit, 49);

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
    for (round, hours, to) in [(1, 8, (20, 5)), (2, 16, (12, 10))] {
        clock.goes_on_until(to.0, to.1).await;
        let action = ask(shared, "action");
        let answer = pace.ask(computers[1], Uuid::new_v4(), &action).await;
        assert!(answer.unwrap().granted);
        let answer = pace
            .slow_down(computers[1], Uuid::new_v4(), &slow_down(shared, round))
            .await
            .unwrap();
        waits_for(&answer, WaitReason::SlowDown, (hours + 8) * HOUR);
    }
    // On the next day.
    clock.goes_on_until(0, 0).await;
    clock.goes_on_until(12, 15).await;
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
    assert!(library.speed(None).await.unwrap().used.is_empty());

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
        library
            .change_speed(&change, "fixture", None)
            .await
            .unwrap()
    };
    assert_eq!(library.speed(None).await.unwrap().speed, Speed::Fast);
    let page = ask(third, "action");
    assert_eq!(speed(Speed::Slow).await.speed, Speed::Slow);
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    assert_eq!((answer.granted, answer.factor), (true, 2));
    for _ in 0..2 {
        assert_eq!(speed(Speed::Fast).await.speed, Speed::Fast);
    }
    for _ in 0..4 {
        let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
        assert_eq!((answer.granted, answer.factor), (true, 1));
    }
    let now = speed(Speed::Normal).await;
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 69);
    let used = now.used.last().unwrap();
    assert_eq!((used.last_hour.posts, used.last_hour.lists), (5, 84));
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
        library.speed(None).await.unwrap().speed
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
    // The day begins anew. What was opened stays.
    let counted = library.speed(None).await.unwrap().counted.unwrap();
    assert_eq!((counted.posts, counted.lists, counted.since), (5, 84, None));
    // Its group of ten seconds counts, so that nothing slips through.
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    let anew = SpeedChange {
        count: Some(CountChange::Anew),
        ..SpeedChange::default()
    };
    let now = library.change_speed(&anew, "fixture", None).await.unwrap();
    let counted = now.counted.unwrap();
    assert_eq!((counted.posts, counted.lists), (0, 0));
    assert!(counted.since.is_some());
    assert_eq!(now.used[0].last_24_hours.posts, 5);
    let answer = pace.ask(computer, Uuid::new_v4(), &page).await.unwrap();
    waits_for(&answer, WaitReason::Limit, 49);
    sqlx::query("DELETE FROM library.settings WHERE category='speed' AND name='counted'")
        .execute(&owner)
        .await
        .unwrap();

    // The owner's hours, some hours away from now.
    forget(&owner).await;
    clock.goes_on_until(12, 30).await;
    let window = Window {
        from: 1_020,
        to: 1_080,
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
        let changed = library.change_speed(&change, "fixture", None).await;
        changed.unwrap().hours
    };
    assert_eq!(free(FreeChange::Once).await.free_until, Some(closed));
    let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
    assert!(answer.granted);
    assert!(free(FreeChange::End).await.opens_at.is_some());
    assert_eq!(hours(false, vec![window]).await.hours.windows, [BY_DAY]);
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
    // What holds for a login is shown once it opened something.
    let post = ask("71000000011", "action");
    assert!(pace.ask(mac, Uuid::new_v4(), &post).await.unwrap().granted);
    let answer = pace
        .slow_down(mac, Uuid::new_v4(), &slow_down("71000000011", 0))
        .await
        .unwrap();
    waits_for(&answer, WaitReason::SlowDown, 28_800);
    assert!(library.speed(None).await.unwrap().lowered.unwrap().refused);
    let lift = SpeedChange {
        slowdown: Some(SlowdownChange::Lift),
        ..SpeedChange::default()
    };
    for _ in 0..2 {
        let now = library.change_speed(&lift, "fixture", None).await.unwrap();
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
        library.change_speed(&change, "fixture", None).await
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
    let again = LibraryRepository::new(pool.clone())
        .speed(None)
        .await
        .unwrap();
    assert_eq!(again.developing.unwrap().until, until);
    let off = develop(DevelopingChange::End).await.unwrap();
    assert_eq!((off.developing, off.hours.free_until), (None, None));
    let answer = pace.ask(mac, Uuid::new_v4(), &page).await.unwrap();
    assert_eq!(answer.wait.unwrap().reason, WaitReason::Limit);
    develop(DevelopingChange::Begin).await.unwrap();
    pace.slow_down(pc, Uuid::new_v4(), &slow_down("71000000010", 0))
        .await
        .unwrap();
    assert_eq!(library.speed(None).await.unwrap().developing, None);
    let refused = develop(DevelopingChange::Begin).await.unwrap_err();
    assert_eq!(refused.code, "developing_waits");
    assert_eq!(hours(false, vec![window]).await.hours.windows, [BY_DAY]);
    forget(&owner).await;
    clock.goes_on_until(13, 0).await;
    apart(&pool, &pace, computers).await;
    forget(&owner).await;
    after_fifty(&pool, &clock).await;
    forget(&owner).await;
    at_night(&pool, &clock).await;
    forget(&owner).await;
    begins_at_once(&pool, &owner, &clock, computers).await;
    forget(&owner).await;
    clock.ends().await;
    pool.close().await;
}

/// After fifty posts a computer rests, also with a server that was started anew meanwhile, and only
/// that one. Every place names the same time.
async fn after_fifty(pool: &PgPool, clock: &Clock<'_>) {
    let [mac, pc] = [Uuid::new_v4(), Uuid::new_v4()];
    let library = LibraryRepository::new(pool.clone());
    clock.goes_on_until(12, 0).await;
    let asks = async |computer, wants| {
        let pace = PaceRepository::new(pool.clone(), KEY.to_vec()).unwrap();
        let request = ask("71000000030", wants);
        pace.ask(computer, Uuid::new_v4(), &request).await.unwrap()
    };
    let (mut posts, mut rest) = (0, None);
    while rest.is_none() {
        let answer = asks(mac, "action").await;
        posts += i64::from(answer.granted);
        clock.goes_on(90).await;
        rest = answer.wait.filter(|wait| wait.seconds.unwrap() > 600);
    }
    let rest = rest.unwrap();
    let until = rest.until;
    assert_eq!((posts, rest.reason), (50, WaitReason::Rest));
    assert!((60 * 60..=120 * 60).contains(&rest.seconds.unwrap()));
    for wants in ["action", "list", "nothing"] {
        let wait = asks(mac, wants).await.wait.unwrap();
        assert_eq!((wait.reason, &wait.until), (WaitReason::Rest, &until));
    }
    // To begin the day at once takes nothing of it away.
    let begin = SpeedChange {
        begin_now: Some(BeginChange::Here),
        ..SpeedChange::default()
    };
    let told = library.change_speed(&begin, "fixture", Some(mac)).await;
    let told = told.unwrap();
    assert!(!asks(mac, "action").await.granted);
    assert_eq!((&told.posts_from, told.posts_limit), (&until, None));
    let waiting = waiting_computers(pool).await.unwrap();
    let (_, (wait, _)) = waiting.iter().find(|(id, _)| *id == mac).unwrap();
    assert_eq!(wait.until, until.as_ref().map(|at| at.utc().timestamp()));

    assert_ne!(library.speed(Some(pc)).await.unwrap().posts_from, until);
    assert!(asks(pc, "list").await.granted);
    clock.goes_on(rest.seconds.unwrap()).await;
    assert!(asks(mac, "action").await.granted);
}

/// Whatever is stored, nothing but photos is allowed, and every answer says the same time: the one
/// at which this computer begins its day.
async fn at_night(pool: &PgPool, clock: &Clock<'_>) {
    // These two begin at other minutes on every day near this one, or the test says nothing.
    let computers = [Uuid::from_u128(1), Uuid::from_u128(2)];
    let login = "71000000020";
    let library = LibraryRepository::new(pool.clone());
    let pace = || PaceRepository::new(pool.clone(), KEY.to_vec()).unwrap();
    for stored in [
        // Nothing was ever chosen.
        None,
        // As a server of before wrote them, which reads the new ones too.
        Some(json!({"on":false,"windows":[{"from":600,"to":780},{"from":1020,"to":1320}]})),
        Some(
            json!({"on":true,"windows":[{"from":420,"to":600},{"from":780,"to":900},
            {"from":1080,"to":1440}],"free_until":4_000_000_000_i64,"day_free_until":null}),
        ),
    ] {
        sqlx::query("UPDATE library.settings SET document=coalesce($1,'null'::jsonb) WHERE category='speed' AND name='hours'")
            .bind(stored)
            .execute(pool)
            .await
            .unwrap();
        for (hour, minute) in [(22, 0), (23, 59), (0, 0), (7, 58)] {
            let now = clock.goes_on_until(hour, minute).await;
            let all = library.speed(None).await.unwrap().hours.opens_at.unwrap();
            let first = Hours::off().by_day().opens(now);
            assert_eq!(all.utc().timestamp(), first);
            for computer in computers {
                // A server that was started anew says the same.
                let begins = Hours::off().of(computer).opens(now);
                for wants in ["list", "action", "nothing"] {
                    let answer = pace()
                        .ask(computer, Uuid::new_v4(), &ask(login, wants))
                        .await;
                    let answer = answer.unwrap();
                    let wait = answer.wait.unwrap();
                    assert_eq!((answer.granted, wait.reason), (false, WaitReason::Limit));
                    assert_eq!(wait.until.unwrap().utc().timestamp(), begins);
                }
                let photos = ask(login, "photos");
                let answer = pace().ask(computer, Uuid::new_v4(), &photos).await.unwrap();
                assert!(answer.granted);
                let nothing = ask(login, "nothing");
                let question = pace().ask(computer, Uuid::new_v4(), &nothing).await;
                let until = question.unwrap().wait.unwrap().until;
                let told: SpeedState = library.speed(Some(computer)).await.unwrap();
                assert_eq!(told.hours.opens_at, until);
                assert_eq!(told.posts_from, until);
                assert_eq!(told.posts_limit, Some(Limited::Hours));
            }
            let waiting = waiting_computers(pool).await.unwrap();
            for computer in computers {
                let (_, (wait, limit)) = waiting.iter().find(|(id, _)| *id == computer).unwrap();
                let begins = Hours::off().of(computer).opens(now);
                assert_eq!((wait.until, *limit), (Some(begins), Some(Limited::Hours)));
            }
        }
    }
    // Developer mode does not open the night, and the day begins for each at its own time.
    let develop = SpeedChange {
        developing: Some(DevelopingChange::Begin),
        ..SpeedChange::default()
    };
    let now = clock.goes_on_until(23, 0).await;
    let [mac, pc] = computers;
    let on = library.change_speed(&develop, "fixture", Some(mac)).await;
    let on = on.unwrap();
    assert!(on.developing.is_some());
    let begins = [mac, pc].map(|computer| Hours::off().of(computer).opens(now));
    assert_ne!(begins[0], begins[1]);
    assert_eq!(on.hours.opens_at.unwrap().utc().timestamp(), begins[0]);
    let list = ask(login, "list");
    let answer = pace().ask(mac, Uuid::new_v4(), &list).await.unwrap();
    assert!(!answer.granted);
    for (hour, granted) in [(7, false), (10, true), (21, true)] {
        clock.goes_on_until(hour, 1).await;
        for computer in computers {
            let answer = pace().ask(computer, Uuid::new_v4(), &list).await.unwrap();
            assert_eq!(answer.granted, granted);
        }
    }
}

/// The owner lets one computer begin its day, which the others do at their own time.
async fn begins_at_once(pool: &PgPool, owner: &PgPool, clock: &Clock<'_>, computers: [Uuid; 3]) {
    let library = || LibraryRepository::new(pool.clone());
    let list = ask("71000000040", "list");
    let granted = async |computer| {
        let pace = PaceRepository::new(pool.clone(), KEY.to_vec()).unwrap();
        let answer = pace.ask(computer, Uuid::new_v4(), &list).await.unwrap();
        answer.granted
    };
    let begin = async |which, asking| {
        let change = SpeedChange {
            begin_now: Some(which),
            ..SpeedChange::default()
        };
        library().change_speed(&change, "fixture", asking).await
    };
    let off = SpeedChange {
        hours: Some(HoursChange {
            on: false,
            windows: None,
        }),
        free: Some(FreeChange::End),
        ..SpeedChange::default()
    };
    library().change_speed(&off, "fixture", None).await.unwrap();
    for (computer, name) in computers.into_iter().zip(["One", "Two", "Three"]) {
        sqlx::query(
            "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at,last_seen_at)
             VALUES($1,'desktop',$2,'macos',1,true,clock_timestamp(),clock_timestamp())",
        )
        .bind(computer)
        .bind(name)
        .execute(owner)
        .await
        .unwrap();
    }
    // At night nobody begins.
    clock.goes_on_until(7, 58).await;
    let [mac, pc, _] = computers;
    for which in [BeginChange::Here, BeginChange::Computer(mac)] {
        let told = begin(which, Some(mac)).await.unwrap().hours;
        assert!(told.opens_at.is_some() && !told.can_begin);
    }
    assert!(begin(BeginChange::Here, None).await.is_err());
    let now = clock.goes_on_until(8, 1).await;
    let own = |computer| Hours::off().of(computer).opens(now);
    let later = || async { library().speed(None).await.unwrap().hours.begin_later };
    let mut waiting: Vec<_> = computers
        .into_iter()
        .filter(|one| own(*one) > now)
        .collect();
    // Two may have begun at once by themselves. Then a later day says it.
    if waiting.len() < 2 {
        return Box::pin(begins_at_once(
            pool,
            owner,
            clock,
            [0; 3].map(|_| Uuid::new_v4()),
        ))
        .await;
    }
    let ours = |mut told: Vec<BeginsLater>| {
        told.retain(|one| computers.contains(&one.computer));
        told
    };
    let told = ours(later().await);
    assert_eq!(told.len(), waiting.len());
    for one in &told {
        assert!(!one.name.is_empty());
        assert_eq!(one.opens_at.utc().timestamp(), own(one.computer));
    }
    let (first, second) = (waiting.remove(0), waiting.remove(0));
    assert!(library().speed(Some(first)).await.unwrap().hours.can_begin);
    for _ in 0..2 {
        let told = begin(BeginChange::Here, Some(first)).await.unwrap().hours;
        assert_eq!((told.opens_at, told.can_begin), (None, false));
        assert!(granted(first).await && !granted(second).await);
    }
    assert_eq!(ours(later().await).len(), told.len() - 1);
    // From the page of the server, for another one.
    begin(BeginChange::Computer(second), None).await.unwrap();
    assert!(granted(first).await && granted(second).await);
    // Only on this day.
    let now = clock.goes_on_until(8, 0).await;
    for computer in [mac, pc] {
        let began = Hours::off().of(computer).opens(now) == now;
        assert_eq!(granted(computer).await, began);
    }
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
        let opened = Report {
            by_hand: posts,
            ..Report::default()
        };
        let question = (mac, Uuid::new_v4());
        one.ask(at, question, Wanted::Nothing, false, opened);
        one
    };
    let refused = |mut one: LoginPace, at| {
        one.slow_down(at, (mac, Uuid::new_v4()), one.round(), None, false);
        one
    };
    let (first, second) = ("71000000011", "71000000012");
    let library = LibraryRepository::new(pool.clone());
    let posts = async || {
        let used = library.speed(None).await.unwrap().used;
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
