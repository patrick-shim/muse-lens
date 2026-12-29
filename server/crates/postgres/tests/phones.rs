//! Ignored, explicitly socket-gated. The notified phones through the runtime account.
//! Run by tests/compact-library.sh --typed.
use muselens_core::computers::phone_alarms::{Browser, PhoneBook, Told};
use muselens_postgres::computers::phones::PhoneRepository;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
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
    PgPoolOptions::new().connect_with(options).await.unwrap()
}
fn browser(name: &str) -> Browser {
    Browser {
        endpoint: format!("https://push.invalid/{name}"),
        p256dh: "public".into(),
        auth: "secret".into(),
    }
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL"]
async fn phones_outlast_a_restart_and_leave_nothing_behind() {
    let runtime = pool_as("muselens_runtime").await;
    let book = PhoneRepository::new(runtime.clone());
    assert_eq!(book.signing_key("first").await.unwrap(), "first");
    assert_eq!(book.signing_key("second").await.unwrap(), "first");

    let (one, two) = (Uuid::new_v4(), Uuid::new_v4());
    book.add(one, "아이폰", &browser("one"), "owner")
        .await
        .unwrap();
    book.add(two, "휴대폰", &browser("two"), "owner")
        .await
        .unwrap();
    book.add(one, "새 이름", &browser("one"), "owner")
        .await
        .unwrap();
    book.reached(one, true).await.unwrap();
    book.reached(two, false).await.unwrap();
    let phones = book.phones().await.unwrap();
    assert_eq!(phones.len(), 2);
    let of = |id| phones.iter().find(|phone| phone.phone.id == id).unwrap();
    assert_eq!(of(one).phone.name, "새 이름");
    assert_eq!(of(one).browser, browser("one"));
    assert!(of(one).phone.reached_at.is_some() && !of(one).phone.failed);
    assert!(of(two).phone.reached_at.is_none() && of(two).phone.failed);

    assert!(book.remove(one, "owner").await.unwrap());
    assert!(!book.remove(one, "owner").await.unwrap());
    // One that is gone is not brought back by a late answer of its service.
    book.reached(one, true).await.unwrap();
    assert_eq!(book.phones().await.unwrap().len(), 1);
    let kept: serde_json::Value = sqlx::query_scalar(
        "SELECT document FROM library.settings WHERE category='phones' AND name=$1",
    )
    .bind(one.to_string())
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(kept, serde_json::json!({}));
    book.add(one, "아이폰", &browser("one"), "owner")
        .await
        .unwrap();
    assert_eq!(book.phones().await.unwrap().len(), 2);

    assert_eq!(book.told().await.unwrap(), Told::default());
    let told: Told = serde_json::from_str(r#"{"archive":1800000000}"#).unwrap();
    book.keep(&told).await.unwrap();
    assert_eq!(book.told().await.unwrap(), told);
}
