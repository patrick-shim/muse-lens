//! Ignored, explicitly socket-gated. The archive writer with the real intents and a real
//! folder, both disposable.
use scrapper_core::limits::writer_retry;
use scrapper_media::{
    bytes::hash_bytes,
    mover::{DatabaseJournal, Mover, Outcome, Problem},
    storage::FilesystemArchive,
};
use scrapper_postgres::compact_moves::{ArchiveMoves, MoveRequest};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{path::Path, sync::Arc, time::Duration};
use uuid::Uuid;

const ROOT: &str = "compact_fixture";

async fn photo(pool: &PgPool, content: &str, complete: bool) -> i64 {
    let bytes = hash_bytes(content.as_bytes()).unwrap();
    sqlx::query_scalar(
        "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
         VALUES($1,$2,$3,$4,$5,'x','x',clock_timestamp(),'owner') RETURNING id",
    )
    .bind(i64::try_from(bytes.byte_size).unwrap())
    .bind(bytes.sha256)
    .bind(complete.then_some(bytes.sha512))
    .bind(bytes.blake3)
    .bind(if complete { "complete_triple_hash" } else { "legacy_dual_hash" })
    .fetch_one(pool)
    .await
    .unwrap()
}
async fn place(pool: &PgPool, root: &Path, photo: i64, name: &str, content: &str) -> i64 {
    std::fs::create_dir_all(root.join("사진")).unwrap();
    std::fs::write(root.join("사진").join(name), content).unwrap();
    sqlx::query_scalar(
        "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at)
         VALUES($1,$2,'사진',$3,'retained','x','x','x') RETURNING id",
    )
    .bind(photo)
    .bind(ROOT)
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap()
}
async fn recorded(pool: &PgPool, place: i64) -> (String, String) {
    sqlx::query_as("SELECT state,relative_path FROM library.photo_locations WHERE id=$1")
        .bind(place)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn moves_follow_the_intents_of_the_database() {
    let socket = std::env::var_os("SCRAPPER_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("instagram_runtime")
        .database("scrapper_u10_review")
        .ssl_mode(PgSslMode::Disable);
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .expect("Connect explicit fixture socket");
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let archive: Uuid = sqlx::query_scalar(
        "UPDATE library.storage_roots SET archive_uuid=coalesce(archive_uuid,gen_random_uuid()),enabled=true,
          verification_status='healthy' WHERE location_key=$1 RETURNING archive_uuid",
    )
    .bind(ROOT)
    .fetch_one(&pool)
    .await
    .unwrap();
    std::fs::write(root.join(".instagram-archive-id"), archive.to_string()).unwrap();
    let worker: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(kind,name,created_at) VALUES('worker','mover',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let moves = ArchiveMoves::new(pool.clone());
    let files = FilesystemArchive {
        staging_root: "/nonexistent".into(),
        archive_root: root.into(),
        archive_uuid: archive,
        require_mount: false,
    };
    let mover = Arc::new(Mover::new(
        files,
        DatabaseJournal::new(moves.clone(), worker),
    ));
    let text = |path: &str| std::fs::read_to_string(root.join(path)).ok();

    // An old record without SHA-512, renamed only in case.
    let first = photo(&pool, "first photo", false).await;
    let one = place(&pool, root, first, "ONE.jpg", "first photo").await;
    let rename = |name| MoveRequest::Rename {
        folder: "사진",
        name,
    };
    let id = moves
        .request(one, &rename("one.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Done(id));
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Idle);
    assert_eq!(
        recorded(&pool, one).await,
        ("retained".into(), "사진/one.jpg".into())
    );
    assert_eq!(
        (text("사진/one.jpg").as_deref(), text("사진/ONE.jpg")),
        (Some("first photo"), None)
    );

    // The trash needs a copy that is really there, and the restore brings the file back.
    let two = place(&pool, root, first, "two.jpg", "first photo").await;
    let trash = MoveRequest::Trash {
        also_the_last_copy: false,
    };
    std::fs::write(root.join("사진/one.jpg"), "edited by the owner").unwrap();
    let id = moves.request(two, &trash, "owner").await.unwrap().unwrap();
    assert_eq!(
        mover.clone().run().await.unwrap(),
        Outcome::Stopped(id, Problem::LastCopy)
    );
    std::fs::write(root.join("사진/one.jpg"), "first photo").unwrap();
    let id = moves.request(two, &trash, "owner").await.unwrap().unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Done(id));
    let kept = format!(".scrapper-trash/{two}");
    assert_eq!(recorded(&pool, two).await, ("trashed".into(), kept.clone()));
    assert_eq!(text(&kept).as_deref(), Some("first photo"));
    let restore = MoveRequest::Restore {
        folder: "새 폴더",
        name: "back.jpg",
    };
    let id = moves
        .request(two, &restore, "owner")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Done(id));
    assert_eq!(
        recorded(&pool, two).await,
        ("retained".into(), "새 폴더/back.jpg".into())
    );

    // A file that nobody registered has the wanted name.
    std::fs::write(root.join("사진/Taken.jpg"), "unknown").unwrap();
    let id = moves
        .request(one, &rename("taken.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        mover.clone().run().await.unwrap(),
        Outcome::Stopped(id, Problem::NameTaken)
    );
    assert_eq!(recorded(&pool, one).await.1, "사진/one.jpg");
    assert_eq!(text("사진/Taken.jpg").as_deref(), Some("unknown"));

    // While the archive is away the intent waits, and continues at once afterwards.
    let id = moves
        .request(one, &rename("three.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    let sentinel = root.join(".instagram-archive-id");
    std::fs::rename(&sentinel, root.join("away")).unwrap();
    assert!(mover.clone().run().await.is_err());
    assert!(mover.clone().run().await.is_err());
    assert_eq!(writer_retry().next_delay(), Duration::from_secs(2));
    std::fs::rename(root.join("away"), &sentinel).unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Done(id));

    // Another program stopped after it took the file. Its lease ends, and the next claim
    // finds the file in the working folder. A late probe and a late file go as well.
    let id = moves
        .request(one, &rename("four.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    let other = moves
        .claim(worker, Duration::from_secs(1))
        .await
        .unwrap()
        .unwrap();
    let step = r#"{"step":"take","at":["사진","three.jpg"],"problem":null,"photo":null}"#;
    assert!(moves.step(&other, step, Duration::ZERO).await.unwrap());
    let work = root.join(".scrapper-work");
    std::fs::rename(root.join("사진/three.jpg"), work.join(format!("{id}.1"))).unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Done(id));
    assert!(
        !moves
            .step(&other, step, Duration::from_secs(60))
            .await
            .unwrap()
    );
    assert_eq!(recorded(&pool, one).await.1, "사진/four.jpg");
    std::fs::write(root.join("사진/three.jpg"), "new file of the owner").unwrap();
    std::fs::rename(root.join("사진/three.jpg"), work.join(format!("{id}.1"))).unwrap();
    std::fs::hard_link(
        root.join("사진/four.jpg"),
        work.join(format!("{id}.1.probe")),
    )
    .unwrap();
    std::fs::write(work.join("not ours"), "x").unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Idle);
    assert_eq!(
        text("사진/three.jpg").as_deref(),
        Some("new file of the owner")
    );
    assert_eq!(text("사진/four.jpg").as_deref(), Some("first photo"));
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 1);

    // The photo itself is taken after its intent stopped. It returns to its recorded path,
    // but not while a publication writes. A file without an intent stays where it is.
    std::fs::write(root.join("사진/Busy.jpg"), "unknown").unwrap();
    let id = moves
        .request(one, &rename("busy.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        mover.clone().run().await.unwrap(),
        Outcome::Stopped(id, Problem::NameTaken)
    );
    std::fs::rename(root.join("사진/four.jpg"), work.join(format!("{id}.1"))).unwrap();
    std::fs::write(work.join(format!("{}.1", Uuid::new_v4())), "unknown").unwrap();
    let publication: Uuid = sqlx::query_scalar(
        "INSERT INTO library.processing_tasks(kind,state,upload_id)
         VALUES('publish','processing',gen_random_uuid()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Idle);
    assert_eq!(text("사진/four.jpg"), None);
    sqlx::query("UPDATE library.processing_tasks SET state='failed' WHERE id=$1")
        .bind(publication)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(mover.clone().run().await.unwrap(), Outcome::Idle);
    assert_eq!(text("사진/four.jpg").as_deref(), Some("first photo"));
    assert_eq!(recorded(&pool, one).await.1, "사진/four.jpg");
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 2);

    // The place changed before its intent began. The database ends it, although there is
    // nothing else to do.
    let id = moves
        .request(one, &rename("five.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    let set_name = "UPDATE library.photo_locations SET filename=$2 WHERE id=$1";
    for name in ["elsewhere.jpg", "four.jpg"] {
        sqlx::query(set_name)
            .bind(one)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(mover.clone().run().await.unwrap(), Outcome::Idle);
        let ended: (String, Option<String>) =
            sqlx::query_as("SELECT state,error_type FROM library.processing_tasks WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(ended, ("stopped".into(), Some("place_changed".into())));
    }

    // A folder took the old name just before the file was taken. It goes back whole.
    let id = moves
        .request(one, &rename("five.jpg"), "worker")
        .await
        .unwrap()
        .unwrap();
    let other = moves
        .claim(worker, Duration::from_secs(1))
        .await
        .unwrap()
        .unwrap();
    let step = r#"{"step":"take","at":["사진","four.jpg"],"problem":null,"photo":null}"#;
    assert!(moves.step(&other, step, Duration::ZERO).await.unwrap());
    std::fs::rename(root.join("사진/four.jpg"), root.join("four.jpg")).unwrap();
    let held = work.join(format!("{id}.1"));
    std::fs::create_dir(&held).unwrap();
    std::fs::write(held.join("inside.jpg"), "in a folder").unwrap();
    assert_eq!(
        mover.clone().run().await.unwrap(),
        Outcome::Stopped(id, Problem::OtherBytes)
    );
    assert_eq!(
        text("사진/four-2/four.jpg/inside.jpg").as_deref(),
        Some("in a folder")
    );
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 2);
    pool.close().await;
}
