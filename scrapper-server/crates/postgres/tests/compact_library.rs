//! Ignored, explicitly socket-gated. The typed access to the rules of the library. The
//! rules themselves are checked by tests/compact-rules.sh.
use scrapper_core::{ErrorKind, names::trash_path, web_views::LibraryOverview};
use scrapper_postgres::{
    caption_claims::CaptionClaim,
    compact_captions::OwnerCaptions,
    compact_connections::{ComputerFacts, ConnectionAnswer, ConnectionRequests},
    compact_moves::{ArchiveMoves, ArchivePath, MoveReason, MoveRequest},
    compact_photos::{NewPath, link_edited, presence, record_paths},
    web_library::LibraryRepository,
};
use serde_json::json;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::time::Duration;
use uuid::Uuid;

const LEASE: Duration = Duration::from_secs(60);

async fn photo(pool: &PgPool, number: i64, name: &str) -> (i64, i64) {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
         SELECT $1,encode(sha256($1::text::bytea),'hex'),encode(sha512($1::text::bytea),'hex'),encode(sha256(('b'||$1)::bytea),'hex'),
          'complete_triple_hash','x','x',clock_timestamp(),'owner' RETURNING id",
    )
    .bind(number)
    .fetch_one(pool)
    .await
    .unwrap();
    let place = sqlx::query_scalar(
        "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
         VALUES($1,'compact_fixture','사진',$2,'retained','x','x') RETURNING id",
    )
    .bind(id)
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap();
    (id, place)
}
async fn fixture() -> PgPool {
    let socket = std::env::var_os("SCRAPPER_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("instagram_runtime")
        .database("scrapper_u10_review")
        .ssl_mode(PgSslMode::Disable);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .expect("Connect explicit fixture socket");
    sqlx::query(
        "UPDATE library.storage_roots SET archive_uuid=coalesce(archive_uuid,gen_random_uuid()),enabled=true,
          verification_status='healthy' WHERE location_key='compact_fixture'",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}
fn path(folder: &str, name: &str) -> ArchivePath {
    ArchivePath {
        folder: folder.into(),
        name: name.into(),
    }
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn compact_library_rules_through_typed_access() {
    let pool = fixture().await;
    let (a, a_place) = photo(&pool, 900_001, "a.jpg").await;
    let (b, b_place) = photo(&pool, 900_002, "b.jpg").await;
    // What a worker records about a file it could not use. Only a missing one is absent.
    let state = "SELECT state='retained' AND absent_at='2026-01-02 00:00+00',verified_at IS NULL
      FROM library.photo_locations WHERE id=$1";
    sqlx::query("UPDATE library.photo_locations SET last_seen_at='2026-01-02T00:00:00+00:00',verified_at='x' WHERE id=$1")
        .bind(b_place)
        .execute(&pool)
        .await
        .unwrap();
    for (statement, expected) in [
        (
            include_str!("../sql/compact/worker/receipts/unverified_catalog_file.sql"),
            (None, true),
        ),
        (
            include_str!("../sql/compact/worker/receipts/missing_catalog_file.sql"),
            (Some(true), true),
        ),
    ] {
        let mut change = sqlx::query(statement);
        if statement.contains("$2") {
            change = change.bind("2026-01-05T00:00:00+00:00");
        }
        change.bind(b_place).execute(&pool).await.unwrap();
        let found: (Option<bool>, bool) = sqlx::query_as(state)
            .bind(b_place)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(found, expected);
    }
    sqlx::query("UPDATE library.photo_locations SET absent_at=NULL,verified_at='x' WHERE id=$1")
        .bind(b_place)
        .execute(&pool)
        .await
        .unwrap();
    let captions = OwnerCaptions::new(pool.clone());
    let first = captions
        .save(a, None, "첫 줄\n둘째 줄")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(captions.save(a, None, "late").await.unwrap(), None);
    assert_eq!(
        captions.save(a, Some(first), " ").await.unwrap_err().kind,
        ErrorKind::Invalid
    );
    let second = captions
        .save(a, Some(first), "second")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        captions.choose(a, Some(second), first).await.unwrap(),
        Some(first)
    );
    let request = captions.regenerate(a, "owner").await.unwrap().unwrap();
    assert!(captions.cancel(request).await.unwrap());
    assert!(!captions.cancel(request).await.unwrap());

    // Links and paths in one transaction of the caller.
    let mut change = pool.begin().await.unwrap();
    assert!(link_edited(&mut change, b, a).await.unwrap());
    assert!(!link_edited(&mut change, b, a).await.unwrap());
    let paths = [(a_place, "b.jpg"), (b_place, "a.jpg")].map(|(place, name)| NewPath {
        place,
        folder: "사진",
        name,
        conflicting: false,
    });
    record_paths(&mut change, &paths, "scanner").await.unwrap();
    let seen = presence(&mut change, &[a, b]).await.unwrap();
    assert_eq!(
        seen.iter()
            .map(|p| (p.present, p.shown_file_id, p.removed))
            .collect::<Vec<_>>(),
        [(true, Some(a), false), (true, Some(b), false)]
    );
    change.commit().await.unwrap();

    let moves = ArchiveMoves::new(pool.clone());
    let worker: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(kind,name,created_at) VALUES('worker','moves',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let trash = MoveRequest::Trash {
        also_the_last_copy: false,
    };
    assert_eq!(moves.request(a_place, &trash, "owner").await.unwrap(), None);
    let rename = MoveRequest::Rename {
        folder: "사진",
        name: "c.jpg",
    };
    let id = moves
        .request(a_place, &rename, "worker")
        .await
        .unwrap()
        .unwrap();
    let claim = moves.claim(worker, LEASE).await.unwrap().unwrap();
    assert_eq!(
        (
            claim.id,
            claim.photo,
            claim.place,
            claim.reason,
            claim.step.as_str()
        ),
        (id, a, a_place, MoveReason::StandardName, "intent")
    );
    assert_eq!(
        (&claim.from, &claim.to),
        (&path("사진", "b.jpg"), &path("사진", "c.jpg"))
    );
    assert_eq!(moves.claim(worker, LEASE).await.unwrap(), None);
    assert!(moves.step(&claim, "named", LEASE).await.unwrap());
    assert!(moves.finish(&claim, &claim.to).await.unwrap());
    assert!(!moves.finish(&claim, &claim.to).await.unwrap());
    let last = MoveRequest::Trash {
        also_the_last_copy: true,
    };
    moves
        .request(a_place, &last, "owner")
        .await
        .unwrap()
        .unwrap();
    let claim = moves.claim(worker, LEASE).await.unwrap().unwrap();
    assert_eq!(
        format!("{}/{}", claim.to.folder, claim.to.name),
        trash_path(a_place)
    );
    assert!(moves.stop(&claim, "changed", None).await.unwrap());
    let restore = MoveRequest::Restore {
        folder: "사진",
        name: "c.jpg",
    };
    assert_eq!(
        moves
            .request(a_place, &restore, "owner")
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Conflict
    );

    let requests = ConnectionRequests::new(pool.clone());
    let capabilities = json!({});
    let computer = ComputerFacts {
        name: "맥북\u{202e}",
        os: "macos",
        app_version: "1",
        protocol_version: 2,
        capabilities: &capabilities,
    };
    let (one, two) = (Uuid::new_v4(), Uuid::new_v4());
    for (request, key) in [(one, [1; 32]), (two, [2; 32]), (one, [1; 32])] {
        assert_eq!(
            requests.ask(request, &key, &computer).await.unwrap(),
            ConnectionAnswer::Waiting
        );
    }
    let accepted = requests.accept(one, None).await.unwrap().unwrap();
    assert_eq!(requests.accept(one, None).await.unwrap(), Some(accepted));
    assert_eq!(
        requests.state(one, &[1; 32]).await.unwrap(),
        ConnectionAnswer::Accepted
    );
    assert!(requests.decline(two).await.unwrap());
    assert_eq!(
        requests.state(two, &[2; 32]).await.unwrap(),
        ConnectionAnswer::Declined
    );
    let name: String = sqlx::query_scalar("SELECT name FROM library.clients WHERE id=$1")
        .bind(accepted)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "맥북");
    pool.close().await;
}

/// A photo without a person, one whose caption was refused and one that the owner asked for:
/// every answer ends the claim at once, and only the caption work changes.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_answer_of_a_caption_computer_ends_its_claim() {
    let pool = fixture().await;
    let client: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(kind,name,os_name,protocol_version,enabled,created_at)
         VALUES('desktop','captions','macos',1,true,now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let archive: Uuid = sqlx::query_scalar(
        "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut photos = Vec::new();
    for (number, name) in [(910_001, "x.jpg"), (910_002, "y.jpg"), (910_003, "z.jpg")] {
        let (id, place) = photo(&pool, number, name).await;
        sqlx::query(
            "UPDATE library.photo_locations SET verified_at='x',observed_byte_size=$2 WHERE id=$1",
        )
        .bind(place)
        .bind(number)
        .execute(&pool)
        .await
        .unwrap();
        photos.push(id);
    }
    let claim = async |photo: i64| {
        sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT library.claim_caption($1,$2,'ollama','fixture','r')",
        )
        .bind(photo)
        .bind(client)
        .fetch_one(&pool)
        .await
        .unwrap()
        .map(|ticket| CaptionClaim {
            photo,
            client,
            ticket,
        })
    };
    // Whether the photo is offered, and whether a person check is needed.
    let offered = async |photo: i64| {
        sqlx::query_as::<_, (i64, bool)>(&format!(
            "SELECT id,person_checked FROM ({}) offers WHERE id=$4",
            include_str!("../sql/compact/caption_offers.sql")
        ))
        .bind(i64::MAX)
        .bind(archive)
        .bind(client)
        .bind(photo)
        .fetch_optional(&pool)
        .await
        .unwrap()
        .map(|(_, checked)| checked)
    };
    let job = async |ticket: Uuid| {
        sqlx::query_as::<_, (String, Option<String>, Option<i32>)>(
            "SELECT state,error_type,attempt_number FROM library.processing_tasks WHERE attempt=$1",
        )
        .bind(ticket)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let library = LibraryRepository::new(pool.clone());
    let waiting = async || library.caption_counts().await.unwrap().waiting;
    let place = async |photo: i64| {
        sqlx::query_scalar::<_, String>(
            "SELECT to_jsonb(l)::text||(SELECT present::text FROM library.photo_presence WHERE file_id=$1)
             FROM library.photo_locations l WHERE file_id=$1",
        )
        .bind(photo)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let [empty, refused, asked] = photos[..] else {
        unreachable!()
    };

    let (before, there) = (waiting().await, place(empty).await);
    let first = claim(empty).await.unwrap();
    assert!(claim(empty).await.is_none());
    let policy = "a".repeat(64);
    assert!(first.no_person(&pool, &policy, Some(0.1)).await.unwrap());
    assert!(!first.no_person(&pool, &policy, Some(0.1)).await.unwrap());
    assert_eq!(job(first.ticket).await.0, "cancelled");
    assert_eq!(job(first.ticket).await.1.as_deref(), Some("no_person"));
    assert_eq!(waiting().await, before - 1);
    assert_eq!(
        (offered(empty).await, claim(empty).await.is_none()),
        (None, true)
    );
    assert_eq!(place(empty).await, there);
    let seen: (String, f64, String) = sqlx::query_as(
        "SELECT person_result,person_confidence,person_policy FROM library.photos WHERE id=$1",
    )
    .bind(empty)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(seen, ("no_human".into(), 0.1, policy.clone()));

    // A refused one is free again at once, and an old ticket ends nothing.
    let first = claim(refused).await.unwrap();
    assert!(first.release(&pool, "format_long").await.unwrap());
    assert_eq!(
        job(first.ticket).await,
        ("waiting".into(), Some("format_long".into()), Some(1))
    );
    assert_eq!(offered(refused).await, Some(false));
    let second = claim(refused).await.unwrap();
    assert!(!first.release(&pool, "late").await.unwrap());
    assert!(!first.no_person(&pool, &policy, None).await.unwrap());
    assert_eq!(first.complete(&pool, "Late.").await.unwrap(), None);
    assert!(
        second
            .complete(&pool, "A blue wall.")
            .await
            .unwrap()
            .is_some()
    );

    // The owner may ask for a caption of a photo without a person. No check ends that.
    let captions = OwnerCaptions::new(pool.clone());
    for photo in [empty, asked] {
        captions.regenerate(photo, "owner").await.unwrap().unwrap();
        assert_eq!(offered(photo).await, Some(true));
        let request = claim(photo).await.unwrap();
        assert!(!request.no_person(&pool, &policy, None).await.unwrap());
        assert_eq!(offered(photo).await, Some(true));
        let request = claim(photo).await.unwrap();
        assert!(
            request
                .complete(&pool, "A blue wall.")
                .await
                .unwrap()
                .is_some()
        );
    }
    let result: Option<String> =
        sqlx::query_scalar("SELECT person_result FROM library.photos WHERE id=$1")
            .bind(asked)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(result, None);
    pool.close().await;
}
