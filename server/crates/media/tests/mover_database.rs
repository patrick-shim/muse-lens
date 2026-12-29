//! Ignored, explicitly socket-gated. The archive writer with the real intents and a real
//! folder, both disposable.
use muselens_core::{
    archive::cleanup::Cleanup, base::limits::writer_retry, contracts::cleanup::DeleteForGood,
};
use muselens_media::{
    base::bytes::hash_bytes,
    mover::{DatabaseJournal, Mover, Outcome, Problem},
    storage::FilesystemArchive,
};
use muselens_postgres::archive::{
    cleanup::CleanupRepository,
    moves::{ArchiveMoves, MoveRequest},
};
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

struct Rig {
    pool: PgPool,
    folder: tempfile::TempDir,
    worker: Uuid,
    moves: ArchiveMoves,
    mover: Arc<Mover<FilesystemArchive, DatabaseJournal>>,
}
/// An archive in a new folder, and a writer of this name.
async fn rig(name: &str) -> Rig {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("muselens_runtime")
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .expect("Connect explicit fixture socket");
    let folder = tempfile::tempdir().unwrap();
    let archive: Uuid = sqlx::query_scalar(
        "UPDATE library.storage_roots SET archive_uuid=coalesce(archive_uuid,gen_random_uuid()),enabled=true,
          verification_status='healthy' WHERE location_key=$1 RETURNING archive_uuid",
    )
    .bind(ROOT)
    .fetch_one(&pool)
    .await
    .unwrap();
    std::fs::write(
        folder.path().join(".instagram-archive-id"),
        archive.to_string(),
    )
    .unwrap();
    let worker: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(kind,name,created_at) VALUES('worker',$1,now()) RETURNING id",
    )
    .bind(name)
    .fetch_one(&pool)
    .await
    .unwrap();
    let moves = ArchiveMoves::new(pool.clone());
    let files = FilesystemArchive {
        staging_root: "/nonexistent".into(),
        archive_root: folder.path().into(),
        archive_uuid: archive,
        require_mount: false,
    };
    let mover = Arc::new(Mover::new(
        files,
        DatabaseJournal::new(moves.clone(), worker),
    ));
    Rig {
        pool,
        folder,
        worker,
        moves,
        mover,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn moves_follow_the_intents_of_the_database() {
    let Rig {
        pool,
        folder,
        worker,
        moves,
        mover,
    } = rig("mover").await;
    let root = folder.path();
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
    let kept = format!(".muselens-trash/{two}");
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

    // It is asked for again, but not at once.
    assert_eq!(moves.kept_names().await.unwrap(), 1);
    assert_eq!(moves.ask_again().await.unwrap(), 0);
    std::fs::remove_file(root.join("사진/Taken.jpg")).unwrap();
    let later = "UPDATE library.processing_tasks SET finished_at=finished_at-interval '11 minutes' WHERE id=$1";
    sqlx::query(later).bind(id).execute(&pool).await.unwrap();
    assert_eq!(moves.ask_again().await.unwrap(), 1);
    assert_eq!(moves.ask_again().await.unwrap(), 0);
    assert!(matches!(
        mover.clone().run().await.unwrap(),
        Outcome::Done(_)
    ));
    assert_eq!(recorded(&pool, one).await.1, "사진/taken.jpg");
    assert_eq!(moves.kept_names().await.unwrap(), 0);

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
    let work = root.join(".muselens-work");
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

/// Sends copies away and takes them back through the commands of the owner's page.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn the_owner_tidies_up_and_takes_it_back() {
    let Rig {
        pool,
        folder,
        moves,
        mover,
        ..
    } = rig("cleanup").await;
    let root = folder.path();
    let text = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    let cleanup = CleanupRepository::new(pool.clone());
    let same = async |photo: i64| {
        let page = cleanup.same(Some(photo + 1), 1).await.unwrap();
        page.photos.into_iter().find(|one| one.id == photo)
    };
    let trashed = async |place: i64| {
        let page = cleanup.trash(0, 100).await.unwrap();
        page.photos.into_iter().find(|one| one.place == place)
    };
    let code = |result: muselens_core::Result<u64>| result.unwrap_err().code;

    // The one with the standard name is suggested, although it is the newest.
    let photo_id = photo(&pool, "three times", true).await;
    let standard = "2025-01-02_demo_haru_Code1_01.jpg";
    let a = place(&pool, root, photo_id, "IMG_1.jpg", "three times").await;
    let b = place(&pool, root, photo_id, "IMG_2.jpg", "three times").await;
    let c = place(&pool, root, photo_id, standard, "three times").await;
    let shown = same(photo_id).await.unwrap();
    let places: Vec<_> = shown.copies.iter().map(|copy| copy.place).collect();
    assert_eq!(places, [c, a, b]);
    assert!(shown.copies[0].standard_name && !shown.copies[1].moving);
    // The plan is only shown.
    let plan = cleanup.same_plan(None, 100).await.unwrap();
    let planned = plan.photos.iter().find(|one| one.id == photo_id).unwrap();
    let away: Vec<_> = planned.trash.iter().map(|copy| copy.place).collect();
    assert_eq!((planned.keep.place, away), (c, vec![a, b]));
    let asked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.processing_tasks WHERE kind='move' AND file_id=$1",
    )
    .bind(photo_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(asked, 0);

    // What does not fit to the files changes nothing.
    let other = photo(&pool, "another photo", true).await;
    let single = place(&pool, root, other, "single.jpg", "another photo").await;
    for (photo, keep, away) in [
        (photo_id, c, vec![a, single]),
        (photo_id, single, vec![a]),
        (other, c, vec![a]),
    ] {
        let refused = cleanup.keep_one(photo, keep, &away, "owner").await;
        assert_eq!(code(refused), "copies_changed");
    }
    for away in [vec![], vec![c]] {
        let refused = cleanup.keep_one(photo_id, c, &away, "owner").await;
        assert_eq!(code(refused), "invalid_request");
    }
    assert!(!same(photo_id).await.unwrap().copies[1].moving);

    // Two pages that keep different files never send all of them away.
    assert_eq!(
        cleanup
            .keep_one(photo_id, c, &[a, b], "owner")
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        cleanup
            .keep_one(photo_id, c, &[a, b], "owner")
            .await
            .unwrap(),
        2
    );
    let refused = cleanup.keep_one(photo_id, a, &[c], "owner").await;
    assert_eq!(code(refused), "copies_changed");
    let last = cleanup.to_trash(photo_id, c, false, "owner").await;
    assert_eq!(last.unwrap_err().code, "last_place");
    let moving: Vec<_> = same(photo_id)
        .await
        .unwrap()
        .copies
        .iter()
        .map(|one| one.moving)
        .collect();
    assert_eq!(moving, [false, true, true]);

    // The archive has the last word: the file that should stay is another one by now.
    std::fs::write(root.join("사진").join(standard), "edited").unwrap();
    for _ in 0..2 {
        assert!(matches!(
            mover.clone().run().await.unwrap(),
            Outcome::Done(_) | Outcome::Stopped(_, Problem::LastCopy)
        ));
    }
    let left = ["IMG_1.jpg", "IMG_2.jpg"].map(|name| text(&format!("사진/{name}")));
    assert_eq!(left.iter().flatten().count(), 1, "{left:?}");
    let stopped = same(photo_id).await.unwrap();
    assert!(
        stopped
            .copies
            .iter()
            .any(|copy| copy.problem.as_deref() == Some("last_copy"))
    );
    std::fs::write(root.join("사진").join(standard), "three times").unwrap();
    // One is there already, so only the other is asked for.
    assert_eq!(
        cleanup
            .keep_one(photo_id, c, &[a, b], "owner")
            .await
            .unwrap(),
        1
    );
    assert!(matches!(
        mover.clone().run().await.unwrap(),
        Outcome::Done(_)
    ));
    assert!(same(photo_id).await.is_none());
    assert_eq!(
        cleanup
            .keep_one(photo_id, c, &[a, b], "owner")
            .await
            .unwrap(),
        0
    );

    // Both are in the trash under the names that they had, and come back beside a new file.
    let one = trashed(a).await.unwrap();
    assert_eq!(
        (one.folder.as_str(), one.name.as_str()),
        ("사진", "IMG_1.jpg")
    );
    assert!(!one.only_here && one.trashed_at.is_some());
    let page = cleanup.trash(0, 1).await.unwrap();
    assert_eq!(
        (page.photos.len(), page.next_cursor.as_deref()),
        (1, Some("1"))
    );
    assert!(page.total >= 2 && page.bytes >= 22);
    let taken = photo(&pool, "a newer file", true).await;
    place(&pool, root, taken, "img_1.JPG", "a newer file").await;
    cleanup.restore(a, "owner").await.unwrap();
    cleanup.restore(a, "owner").await.unwrap();
    assert!(trashed(a).await.unwrap().moving);
    cleanup.restore(b, "owner").await.unwrap();
    while mover.clone().run().await.unwrap() != Outcome::Idle {}
    cleanup.restore(a, "owner").await.unwrap();
    assert_eq!(
        recorded(&pool, a).await,
        ("retained".into(), "사진/IMG_1-2.jpg".into())
    );
    assert_eq!(
        recorded(&pool, b).await,
        ("retained".into(), "사진/IMG_2.jpg".into())
    );
    assert_eq!(text("사진/IMG_1-2.jpg").as_deref(), Some("three times"));
    assert_eq!(text("사진/img_1.JPG").as_deref(), Some("a newer file"));
    assert!(trashed(a).await.is_none());

    // All stay, until there is one more.
    cleanup
        .keep_all(photo_id, &[a, b, c], "owner")
        .await
        .unwrap();
    cleanup
        .keep_all(photo_id, &[c, b, a], "owner")
        .await
        .unwrap();
    assert!(same(photo_id).await.is_none());
    place(&pool, root, photo_id, "IMG_4.jpg", "three times").await;
    assert_eq!(same(photo_id).await.unwrap().copies.len(), 4);
    let refused = cleanup.keep_all(photo_id, &[a, single], "owner").await;
    assert_eq!(refused.unwrap_err().code, "copies_changed");

    // The last file of a photo goes only when the owner was told so, and comes back.
    let refused = cleanup.to_trash(other, single, false, "owner").await;
    assert_eq!(refused.unwrap_err().code, "last_place");
    cleanup
        .to_trash(other, single, true, "owner")
        .await
        .unwrap();
    assert!(matches!(
        mover.clone().run().await.unwrap(),
        Outcome::Done(_)
    ));
    assert!(trashed(single).await.unwrap().only_here);
    assert_eq!(
        text(&format!(".muselens-trash/{single}")).as_deref(),
        Some("another photo")
    );
    cleanup.restore(single, "owner").await.unwrap();
    assert!(matches!(
        mover.clone().run().await.unwrap(),
        Outcome::Done(_)
    ));
    assert_eq!(text("사진/single.jpg").as_deref(), Some("another photo"));
    for unknown in [-1, i64::MAX] {
        assert!(cleanup.restore(unknown, "owner").await.is_err());
        assert!(
            cleanup
                .to_trash(other, unknown, true, "owner")
                .await
                .is_err()
        );
    }

    // Photos that look alike are shown until the owner tells them apart.
    for (id, hash) in [(photo_id, 1_i64), (other, 3), (taken, -2)] {
        sqlx::query(
            "INSERT INTO library.photo_hashes(file_id,phash,dhash,ahash,hash_profile) VALUES($1,$2::bit(64),$2::bit(64),$2::bit(64),'cleanup')",
        )
        .bind(id)
        .bind(hash)
        .execute(&pool)
        .await
        .unwrap();
    }
    let similar = async || {
        let page = cleanup.similar(None, 100).await.unwrap();
        let mut found: Vec<Vec<i64>> = page
            .groups
            .iter()
            .map(|group| group.photos.iter().map(|one| one.id).collect())
            .collect();
        found.iter_mut().for_each(|group| group.sort_unstable());
        found
    };
    assert!(similar().await.contains(&vec![photo_id, other]));
    cleanup.not_similar(&[photo_id, other]).await.unwrap();
    cleanup.not_similar(&[other, photo_id]).await.unwrap();
    assert!(!similar().await.iter().any(|group| group.contains(&other)));
    let again = CleanupRepository::new(pool.clone());
    let page = again.similar(None, 100).await.unwrap();
    assert!(
        page.groups
            .iter()
            .all(|group| group.photos.iter().all(|one| one.id != other))
    );
    for wrong in [&[photo_id][..], &[photo_id, photo_id], &[photo_id, -1]] {
        assert!(cleanup.not_similar(wrong).await.is_err());
    }
    assert!(
        !moves
            .claim(Uuid::new_v4(), Duration::from_secs(1))
            .await
            .is_ok_and(|one| one.is_some())
    );
    pool.close().await;
}

/// Files leave the trash for good, only those that the owner was shown and only the photo itself.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_owner_empties_the_trash() {
    let Rig {
        pool,
        folder,
        mover,
        ..
    } = rig("empties").await;
    let root = folder.path();
    let cleanup = CleanupRepository::new(pool.clone());
    let run = async || {
        let mut ends = Vec::new();
        loop {
            match mover.clone().run().await.unwrap() {
                Outcome::Idle => return ends,
                end => ends.push(end),
            }
        }
    };
    let trashed = async |place: i64| {
        let page = cleanup.trash(0, 100).await.unwrap();
        page.photos.into_iter().find(|one| one.place == place)
    };
    let twice = photo(&pool, "gone twice", true).await;
    let (a, b) = (
        place(&pool, root, twice, "gone_1.jpg", "gone twice").await,
        place(&pool, root, twice, "gone_2.jpg", "gone twice").await,
    );
    let last = photo(&pool, "the last one", true).await;
    let c = place(&pool, root, last, "gone_3.jpg", "the last one").await;
    let ask = async |places: &[i64], files: u64, bytes: u64| {
        let wanted = DeleteForGood {
            request_id: Uuid::new_v4(),
            places: places.to_vec(),
            files,
            bytes,
        };
        let answer = cleanup.delete_for_good(&wanted, "owner").await;
        answer.map_err(|error| error.code)
    };
    // Nothing outside the trash, whatever else is asked for with it.
    cleanup.to_trash(twice, a, true, "owner").await.unwrap();
    cleanup.to_trash(last, c, true, "owner").await.unwrap();
    assert_eq!(ask(&[a], 1, 10).await.unwrap_err(), "copies_changed");
    run().await;
    for (places, files, bytes) in [
        (&[a, b][..], 2, 20),
        (&[a, c], 2, 21),
        (&[a, c], 1, 22),
        (&[a, a], 2, 20),
        (&[a, -1], 2, 10),
    ] {
        let refused = ask(places, files, bytes).await;
        assert_eq!(refused.unwrap_err(), "copies_changed", "{places:?}");
    }
    cleanup.restore(a, "owner").await.unwrap();
    assert_eq!(ask(&[a, c], 2, 22).await.unwrap_err(), "copies_changed");
    assert!(!trashed(c).await.unwrap().deleting);
    run().await;
    cleanup.to_trash(twice, a, true, "owner").await.unwrap();
    run().await;

    // Another file under the name in the trash stays, and the owner reads why.
    let held = |place: i64| root.join(".muselens-trash").join(place.to_string());
    std::fs::write(held(c), "not the last").unwrap();
    assert_eq!(ask(&[c, a], 2, 22).await, Ok(2));
    assert_eq!(ask(&[a, c], 2, 22).await, Ok(2));
    let shown = trashed(a).await.unwrap();
    assert!(shown.deleting && !shown.moving);
    let back = cleanup.restore(a, "owner").await.unwrap_err();
    assert_eq!(back.code, "copies_changed");
    let mut ends = run().await;
    ends.sort_by_key(|end| matches!(end, Outcome::Stopped(..)));
    assert!(matches!(
        ends[..],
        [
            Outcome::Deleted(_),
            Outcome::Stopped(_, Problem::OtherBytes)
        ]
    ));
    assert!(!held(a).exists() && root.join("사진/gone_2.jpg").exists());
    assert_eq!(std::fs::read_to_string(held(c)).unwrap(), "not the last");
    let shown = trashed(c).await.unwrap();
    assert_eq!(
        (shown.deleting, shown.problem.as_deref()),
        (false, Some("other_bytes"))
    );
    std::fs::write(held(c), "the last one").unwrap();
    // The answer to the first request was lost, so the page sends all again.
    assert_eq!(ask(&[a, c], 2, 22).await, Ok(1));
    assert_eq!(run().await.len(), 1);
    assert_eq!(ask(&[a, c], 2, 22).await, Ok(0));
    assert!(!held(c).exists() && trashed(c).await.is_none());
    let (state, history, known): (String, i64, bool) = sqlx::query_as(
        "SELECT l.state,(SELECT count(*) FROM library.events e WHERE e.location_id=l.id AND e.event_type='archive_move'
           AND e.actor='owner' AND e.detail->>'reason'='delete' AND e.detail->>'problem' IS NULL),
          p.removed_at IS NOT NULL FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.id=$1",
    )
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((state.as_str(), history, known), ("deleted", 1, true));
    let work = std::fs::read_dir(root.join(".muselens-work")).unwrap();
    assert_eq!(work.count(), 0);
    pool.close().await;
}
