//! Ignored, explicitly socket-gated. The settings of the apps through the runtime account.
//! Run by tests/compact-library.sh --typed.
use muselens_core::{
    ErrorKind,
    computers::app_settings::{AppSettingsStore, Place},
    contracts::app_settings::{AppSettingFrom, AppSettingWish, AppSettings, AppSettingsChange},
};
use muselens_postgres::computers::app_settings::AppSettingsRepository;
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::collections::BTreeMap;
use uuid::Uuid;

async fn pool_as(role: &str) -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username(role)
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await
        .unwrap()
}

async fn computer(name: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at)
         VALUES($1,'desktop',$2,'macos',1,true,clock_timestamp())",
    )
    .bind(id)
    .bind(name)
    .execute(&pool_as("postgres").await)
    .await
    .unwrap();
    id
}

type Wishes = BTreeMap<String, Option<Value>>;

fn wishes(settings: Value) -> Wishes {
    serde_json::from_value(settings).unwrap()
}
/// Each one is a change of its own.
fn sent(settings: Value) -> AppSettingsChange {
    let wish = |value| AppSettingWish {
        request_id: Uuid::new_v4(),
        value,
    };
    AppSettingsChange {
        settings: wishes(settings)
            .into_iter()
            .map(|(name, value)| (name, wish(value)))
            .collect(),
        first: false,
    }
}
fn held(settings: &AppSettings, name: &str) -> (Value, AppSettingFrom) {
    let held = &settings.settings[name];
    (held.value.clone(), held.from)
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn every_change_is_kept_and_what_repeats_is_not() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let mac = computer("Mac of the settings").await;
    let of = || settings.of(mac);
    assert_eq!(
        held(&of().await.unwrap(), "theme"),
        (json!("system"), AppSettingFrom::Default)
    );
    let answer = settings
        .sent(
            mac,
            &sent(json!({"theme":"dark","auto_minimize":10,"later":[1]})),
        )
        .await
        .unwrap();
    assert_eq!(
        held(&answer, "theme"),
        (json!("dark"), AppSettingFrom::Computer)
    );
    assert_eq!(answer.refused, ["auto_minimize", "later"]);
    // Its answer was lost, so it comes again.
    settings
        .sent(mac, &sent(json!({"theme":"dark"})))
        .await
        .unwrap();
    // Back to the default, twice as well, and one that was never set.
    for _ in 0..2 {
        let change = sent(json!({"theme":null,"ticker":null}));
        let answer = settings.sent(mac, &change).await.unwrap();
        assert_eq!(
            held(&answer, "theme"),
            (json!("system"), AppSettingFrom::Default)
        );
    }
    let place = Place::Computer(mac);
    let changes = settings.history(place, "theme").await.unwrap();
    let told: Vec<_> = changes
        .iter()
        .map(|change| (change.number, change.value.clone(), change.by.clone()))
        .collect();
    let by = mac.to_string();
    assert_eq!(told, [(2, None, by.clone()), (1, Some(json!("dark")), by)]);
    assert!(settings.history(place, "ticker").await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn what_an_app_had_before_counts_only_where_nothing_was_set() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let mac = computer("Mac with settings of its own").await;
    let had = AppSettingsChange {
        first: true,
        ..sent(json!({"theme":"light","notify":true,"auto_resume":true}))
    };
    let answer = settings.sent(mac, &had).await.unwrap();
    assert_eq!(held(&answer, "theme").1, AppSettingFrom::Computer);
    // It is the default, so a later default reaches this computer too.
    assert_eq!(held(&answer, "notify").1, AppSettingFrom::Default);
    settings
        .set(
            Place::Computer(mac),
            &wishes(json!({"theme":"dark","auto_resume":null})),
            Uuid::new_v4(),
            "fixture-admin",
        )
        .await
        .unwrap();
    // The app lost its files and tells once more what it had.
    let answer = settings.sent(mac, &had).await.unwrap();
    assert_eq!(held(&answer, "theme").0, json!("dark"));
    assert_eq!(
        held(&answer, "auto_resume"),
        (json!(true), AppSettingFrom::Default)
    );
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_change_that_comes_again_does_not_undo_a_newer_one() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let mac = computer("Mac that got no answer").await;
    let place = Place::Computer(mac);
    let admin = async |value: &str, request| {
        let wishes = wishes(json!({"theme":value}));
        let done = settings.set(place, &wishes, request, "fixture-admin");
        done.await.unwrap();
    };
    let (dark, request) = (sent(json!({"theme":"dark"})), Uuid::new_v4());
    settings.sent(mac, &dark).await.unwrap();
    admin("light", request).await;
    let answer = settings.sent(mac, &dark).await.unwrap();
    assert_eq!(held(&answer, "theme").0, json!("light"));
    // The administrator's may be repeated too.
    let system = sent(json!({"theme":"system"}));
    settings.sent(mac, &system).await.unwrap();
    admin("light", request).await;
    assert_eq!(
        held(&settings.of(mac).await.unwrap(), "theme").0,
        json!("system")
    );
    assert_eq!(settings.history(place, "theme").await.unwrap().len(), 3);
    // One that found its value there already counted as well.
    let again = sent(json!({"theme":"system"}));
    settings.sent(mac, &again).await.unwrap();
    admin("dark", Uuid::new_v4()).await;
    let answer = settings.sent(mac, &again).await.unwrap();
    assert_eq!(held(&answer, "theme").0, json!("dark"));
    assert_eq!(settings.history(place, "theme").await.unwrap().len(), 4);
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_value_for_all_reaches_every_computer_without_one_of_its_own() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let (old, new) = (computer("Mac before").await, computer("Mac after").await);
    let all = async |value: Value| {
        let wishes = wishes(json!({"ticker":value}));
        let done = settings.set(Place::All, &wishes, Uuid::new_v4(), "fixture-admin");
        done.await.unwrap()
    };
    settings
        .sent(old, &sent(json!({"ticker":true})))
        .await
        .unwrap();
    let overview = all(json!(false)).await;
    assert_eq!(overview.all["ticker"].from, AppSettingFrom::All);
    assert_eq!(
        held(&settings.of(old).await.unwrap(), "ticker"),
        (json!(true), AppSettingFrom::Computer)
    );
    // What it had is what holds for all, so it goes on following them.
    let had = AppSettingsChange {
        first: true,
        ..sent(json!({"ticker":false}))
    };
    let answer = settings.sent(new, &had).await.unwrap();
    assert_eq!(answer.computer, new);
    assert_eq!(held(&answer, "ticker"), (json!(false), AppSettingFrom::All));
    all(Value::Null).await;
    assert_eq!(
        held(&settings.of(new).await.unwrap(), "ticker"),
        (json!(true), AppSettingFrom::Default)
    );
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_administrator_changes_a_known_computer_or_nothing() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let mac = computer("Mac of the administrator").await;
    let good = wishes(json!({"theme":"dark"}));
    let set = async |place, wishes: &Wishes| {
        let done = settings
            .set(place, wishes, Uuid::new_v4(), "fixture-admin")
            .await;
        done.map_err(|error| error.kind)
    };
    let nobody = Place::Computer(Uuid::new_v4());
    assert_eq!(set(nobody, &good).await, Err(ErrorKind::NotFound));
    let place = Place::Computer(mac);
    for wrong in [
        json!({}),
        json!({"theme":"sepia"}),
        // The good half is not taken either.
        json!({"theme":"dark","later":1}),
    ] {
        assert_eq!(set(place, &wishes(wrong)).await, Err(ErrorKind::Invalid));
    }
    assert!(settings.history(place, "theme").await.unwrap().is_empty());
    let overview = set(place, &good).await.unwrap();
    let row = |id| overview.computers.iter().find(|row| row.id == id);
    assert_eq!(row(mac).unwrap().settings["theme"].value, json!("dark"));
    // Replaced: it stays in the list because of its settings.
    sqlx::query(
        "UPDATE library.clients SET enabled=false,revoked_at=clock_timestamp() WHERE id=$1",
    )
    .bind(mac)
    .execute(&pool_as("postgres").await)
    .await
    .unwrap();
    let overview = settings.overview().await.unwrap();
    let row = overview.computers.iter().find(|row| row.id == mac);
    assert!(!row.unwrap().connected);
}

/// Computers and the administrator change the same settings at the same moment, and some of
/// the apps go away before the answer.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_language_from_before_there_was_a_choice_never_undoes_one() {
    let settings = AppSettingsRepository::new(pool_as("muselens_runtime").await);
    let all = || async {
        let changes = settings.history(Place::All, "language").await.unwrap();
        changes
            .iter()
            .map(|change| change.value.clone())
            .collect::<Vec<_>>()
    };
    assert!(all().await.is_empty());
    // Every program of the server settles it when it starts.
    let ko = json!("ko");
    let mut starts = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let (settings, ko) = (settings.clone(), ko.clone());
        starts.spawn(async move { settings.settle("language", &ko, "server").await });
    }
    for settled in starts.join_all().await {
        settled.unwrap();
    }
    assert_eq!(all().await, [Some(json!("ko"))]);
    for chosen in [json!({"language":"en"}), json!({"language":null})] {
        let before = all().await;
        settings
            .set(Place::All, &wishes(chosen), Uuid::new_v4(), "fixture-admin")
            .await
            .unwrap();
        settings.settle("language", &ko, "server").await.unwrap();
        assert_eq!(all().await.len(), before.len() + 1);
    }
    assert_eq!(all().await[0], None);
}

async fn at_once(apps: usize) {
    let pool = pool_as("muselens_runtime").await;
    let settings = AppSettingsRepository::new(pool.clone());
    let mut computers = Vec::new();
    for number in 0..apps {
        computers.push(computer(&format!("{number} of {apps}")).await);
    }
    let mut running = Vec::new();
    for (at, mac) in computers.iter().copied().enumerate() {
        for step in 0..12_usize {
            let settings = settings.clone();
            let minutes = [0, 1, 3, 5][(at + step) % 4];
            running.push(tokio::spawn(async move {
                let change = sent(json!({"auto_minimize":minutes,"notify":step % 2 == 0}));
                let asked = settings.sent(mac, &change);
                if step % 5 == 4 {
                    // Gone in the middle of it.
                    let soon = std::time::Duration::from_millis(step as u64);
                    let _ = tokio::time::timeout(soon, asked).await;
                } else {
                    asked.await.unwrap();
                }
                if step % 3 == 0 {
                    let wishes = wishes(json!({"auto_minimize":minutes}));
                    let place = Place::Computer(mac);
                    settings
                        .set(place, &wishes, Uuid::new_v4(), "fixture-admin")
                        .await
                        .unwrap();
                }
            }));
        }
    }
    for each in running {
        each.await.unwrap();
    }
    for mac in computers {
        let answer = settings
            .sent(mac, &sent(json!({"notify":false})))
            .await
            .unwrap();
        assert_eq!(answer, settings.of(mac).await.unwrap());
        for name in ["auto_minimize", "notify"] {
            let changes = settings.history(Place::Computer(mac), name).await.unwrap();
            // The newest change holds, and no number is missing or there twice.
            assert_eq!(
                changes[0].value.as_ref(),
                Some(&answer.settings[name].value)
            );
            let numbers: Vec<_> = changes.iter().rev().map(|change| change.number).collect();
            assert_eq!(numbers, Vec::from_iter(1..=numbers.len() as i64));
            // Each one is another value than the one before it.
            assert!(changes.windows(2).all(|two| two[0].value != two[1].value));
        }
    }
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn two_and_four_apps_change_at_once_and_go_away() {
    at_once(2).await;
    at_once(4).await;
}
