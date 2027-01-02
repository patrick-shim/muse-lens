//! Ignored, explicitly socket-gated. The typed access to the rules of the library. The
//! rules themselves are checked by tests/compact-rules.sh.
mod caption_storm;

use muselens_core::{
    ErrorKind,
    captions::training::{Outcome, REVISION},
    contracts::captions::{CaptionClaimWish, CaptionEnd},
    contracts::web::{PhotoChoice, PhotoChoiceChange},
    names::photo_names::trash_path,
    services::{
        control::Configurations,
        web_views::{CaptionWork, LibraryOverview},
    },
    setup::configuration::{OWNER_UNCERTAIN_THRESHOLD, default_configuration},
};
use muselens_postgres::{
    archive::{
        moves::{ArchiveMoves, ArchivePath, MoveReason, MoveRequest},
        places::{NewPath, link_edited, presence, record_paths},
    },
    captions::{
        caption_claims::{self, CaptionClaim, CaptionRepository},
        owner_captions::OwnerCaptions,
    },
    profiles::configurations::ConfigurationRepository,
    screens::library::LibraryRepository,
};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::time::Duration;
use uuid::Uuid;

/// Held by every test: they count the photos of the whole library, and one takes the archive away
/// for a moment.
static COUNTED: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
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
    fixture_for(2).await
}
async fn fixture_for(connections: u32) -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("muselens_runtime")
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    let pool = PgPoolOptions::new()
        .max_connections(connections)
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
    let _counted = COUNTED.lock().await;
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
            include_str!("../../sql/compact/worker/receipts/unverified_catalog_file.sql"),
            (None, true),
        ),
        (
            include_str!("../../sql/compact/worker/receipts/missing_catalog_file.sql"),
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
    assert!(captions.cancel(a, request).await.unwrap());
    assert!(!captions.cancel(a, request).await.unwrap());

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

    pool.close().await;
}

/// A photo without a person, one whose caption was refused and one that the owner asked for:
/// every answer ends the claim at once, and only the caption work changes.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_answer_of_a_caption_computer_ends_its_claim() {
    let _counted = COUNTED.lock().await;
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
            "SELECT id,person_checked FROM ({}) offers WHERE id=$5",
            include_str!("../../sql/compact/caption_offers.sql")
        ))
        .bind(i64::MAX)
        .bind(archive)
        .bind(client)
        .bind(false)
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
    // The answer may have been lost on its way.
    assert!(first.no_person(&pool, &policy, Some(0.1)).await.unwrap());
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
    // Also of one that has a caption, whatever its person check said. In two places it is one offer.
    sqlx::query("UPDATE library.photos SET person_result='error' WHERE id=$1")
        .bind(empty)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,observed_byte_size,created_at,verified_at,last_seen_at)
         SELECT file_id,storage_location_key,'second','again.jpg','retained',observed_byte_size,created_at,verified_at,last_seen_at
         FROM library.photo_locations WHERE file_id=$1",
    )
    .bind(empty)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(offered(empty).await, None);
    captions.regenerate(empty, "owner").await.unwrap().unwrap();
    let asked_for = async |asked| {
        caption_claims::waiting(&pool, client, archive, i64::MAX, asked)
            .await
            .unwrap()
    };
    let only = asked_for(true).await;
    assert!(only.iter().any(|(offer, _)| offer.photo == empty));
    assert!(only.iter().all(|(offer, _)| offer.request.is_some()));
    let offers = asked_for(false).await;
    let mut offers = offers.iter().filter(|(offer, _)| offer.photo == empty);
    let (offer, kept) = offers.next().unwrap();
    assert!(offer.person_checked && offer.request.is_some() && offers.next().is_none());
    assert_eq!(kept.places.len(), 2);
    let result: Option<String> =
        sqlx::query_scalar("SELECT person_result FROM library.photos WHERE id=$1")
            .bind(asked)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(result, None);
    pool.close().await;
}

/// The same by the routes of the apps: what waits, a claim, and what became of it.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_caption_computer_works_through_the_server() {
    let _counted = COUNTED.lock().await;
    let pool = fixture().await;
    let computer: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(kind,name,os_name,protocol_version,enabled,created_at)
         VALUES('desktop','caption routes','windows',1,true,now()) RETURNING id",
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
    for (number, name) in [(920_001, "r.jpg"), (920_002, "s.jpg")] {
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
    let captions = CaptionRepository::new(pool.clone());
    let offer = async |photo: i64| {
        captions
            .waiting(computer, archive, photo + 1, false)
            .await
            .unwrap()
            .into_iter()
            .find(|offer| offer.photo == photo)
    };
    let writer = CaptionClaimWish {
        provider: "ollama".into(),
        model: "fixture".into(),
        recipe: REVISION.into(),
    };
    let [first, second] = photos[..] else {
        unreachable!()
    };
    let waits = offer(first).await.unwrap();
    assert_eq!((waits.person_checked, waits.request), (false, None));
    assert_eq!(waits.identity.byte_size, 920_001);
    let ticket = captions.claim(computer, first, &writer).await.unwrap();
    let ticket = ticket.unwrap();
    assert_eq!(
        captions.claim(computer, first, &writer).await.unwrap(),
        None
    );
    // What may not be stored ends the claim all the same.
    let wrong = Outcome::Caption("Blue wall.".into());
    let ended = captions.finish(computer, first, ticket, &wrong).await;
    assert_eq!(ended.unwrap(), CaptionEnd::Rejected);

    let text = "Two people in blue coats stand beside a green bicycle on a narrow path. Soft light falls across the path behind them.";
    let text = Outcome::Caption(text.into());
    let ticket = captions.claim(computer, first, &writer).await.unwrap();
    let ticket = ticket.unwrap();
    // Said twice, it is one caption.
    for _ in 0..2 {
        let ended = captions.finish(computer, first, ticket, &text).await;
        assert_eq!(ended.unwrap(), CaptionEnd::Saved);
    }
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM library.captions WHERE file_id=$1")
        .bind(first)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((written, offer(first).await), (1, None));

    let ticket = captions.claim(computer, second, &writer).await.unwrap();
    let nobody = Outcome::NoPerson {
        policy_sha256: "a".repeat(64),
        confidence: Some(0.1),
    };
    let ended = captions.finish(computer, second, ticket.unwrap(), &nobody);
    assert_eq!(ended.await.unwrap(), CaptionEnd::Noted);
    assert_eq!(offer(second).await, None);
    let owner = OwnerCaptions::new(pool.clone());
    let request = owner.regenerate(second, "owner").await.unwrap();
    let again = offer(second).await.unwrap();
    assert_eq!((again.person_checked, again.request), (true, request));

    let elsewhere = captions
        .waiting(computer, Uuid::new_v4(), i64::MAX, false)
        .await;
    assert_eq!(elsewhere.unwrap_err().kind, ErrorKind::Unavailable);
    pool.close().await;
}

/// An app gets photos only through the server, which hands out what the archive should hold.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn apps_are_handed_kept_photos_only() {
    let _counted = COUNTED.lock().await;
    let pool = fixture().await;
    let library = LibraryRepository::new(pool.clone());
    let archive: Uuid = sqlx::query_scalar(
        "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let set = async |statement: &'static str, id: i64| {
        sqlx::query(statement)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    };
    let kept = async |photo: i64| library.kept_photo(archive, photo).await.unwrap();
    let (photo, place) = photo(&pool, 880_001, "내주는 사진.jpg").await;
    // Nobody has checked yet that it is there.
    assert_eq!(kept(photo).await, None);
    set(
        "UPDATE library.photo_locations SET verified_at='x',observed_byte_size=880001 WHERE id=$1",
        place,
    )
    .await;
    let found = kept(photo).await.unwrap();
    assert_eq!(
        (found.identity.byte_size, &found.places[..]),
        (880_001, &[("사진".into(), "내주는 사진.jpg".into())][..])
    );
    found.identity.validate().unwrap();
    // An archive that is away is not an archive without photos.
    let away = |error: muselens_core::Error| assert_eq!(error.kind, ErrorKind::Unavailable);
    away(library.kept_photo(Uuid::new_v4(), photo).await.unwrap_err());
    let health = async |status: &str| {
        sqlx::query("UPDATE library.storage_roots SET verification_status=$1 WHERE location_key='compact_fixture'")
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
    };
    health("unavailable").await;
    away(library.kept_photo(archive, photo).await.unwrap_err());
    away(library.photo_sample(archive, 1).await.unwrap_err());
    health("healthy").await;

    let sample = async |count| library.photo_sample(archive, count).await.unwrap().photos;
    let all = sample(3000).await;
    assert!(all.contains(&photo));
    let mut once = all.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), all.len());
    assert_eq!(sample(1).await.len(), 1);
    // Among four there is one in which a person was doubtful.
    for number in 880_002..880_006 {
        let (_, place) = self::photo(&pool, number, &format!("{number}.jpg")).await;
        sqlx::query(
            "UPDATE library.photo_locations SET verified_at='x',observed_byte_size=$2 WHERE id=$1",
        )
        .bind(place)
        .bind(number)
        .execute(&pool)
        .await
        .unwrap();
    }
    set(
        "UPDATE library.photos SET person_result='uncertain' WHERE id=$1",
        photo,
    )
    .await;
    let few = sample(4).await;
    assert_eq!(few.len(), 4);
    let doubtful: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.photos WHERE id=ANY($1) AND person_result IN ('no_human','uncertain'))",
    )
    .bind(&few)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(doubtful);
    set(
        "UPDATE library.photo_locations SET absent_at=clock_timestamp() WHERE id=$1",
        place,
    )
    .await;
    assert_eq!(kept(photo).await, None);
    assert!(!sample(3000).await.contains(&photo));
}

/// Every computer shows the same photo for a profile, and it stays while new ones come in.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_profile_has_its_clearest_photo_that_the_archive_holds_as_its_face() {
    let _counted = COUNTED.lock().await;
    let pool = fixture().await;
    let library = LibraryRepository::new(pool.clone());
    let archive: Uuid = sqlx::query_scalar(
        "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let post: i64 = sqlx::query_scalar(
        "WITH owner AS (INSERT INTO library.profiles(username,enabled,settings_updated_at,created_at,updated_at)
           VALUES('face.account',true,clock_timestamp(),'x','x') RETURNING id)
         INSERT INTO library.posts(profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,
           force_rescan,attempts,discovered_at,last_seen_at,updated_at)
         SELECT id,'Face_1','x',1,'x','completed',true,false,1,'x','x','x' FROM owner RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut slide = 0;
    let mut add = async |number: i64, clear: Option<f64>, status: &str| {
        slide += 1;
        let (photo, place) = photo(&pool, number, &format!("{number}.jpg")).await;
        sqlx::query(
            "UPDATE library.photo_locations SET verified_at='x',observed_byte_size=$2 WHERE id=$1",
        )
        .bind(place)
        .bind(number)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,
               discovered_at,updated_at,file_id,detection_confidence) VALUES($1,$2,$2::text,'photo',$3,false,1,'x','x',$4,$5)",
        )
        .bind(post)
        .bind(slide)
        .bind(status)
        .bind(photo)
        .bind(clear)
        .execute(&pool)
        .await
        .unwrap();
        (photo, place)
    };
    let face = async || {
        let faces = library.faces(archive).await.unwrap().faces;
        let mut mine = faces
            .into_iter()
            .filter(|one| one.username == "face.account");
        let face = mine.next();
        assert_eq!(mine.next(), None);
        face
    };
    assert_eq!(face().await, None);
    // Of an older photo nobody knows how clear it is. It is better than none.
    let (unknown, _) = add(890_001, None, "saved").await;
    assert_eq!(face().await.unwrap().photo, unknown);
    let (first, first_place) = add(890_002, Some(0.9), "saved").await;
    let found = face().await.unwrap();
    assert_eq!(found.photo, first);
    let kept = library.kept_photo(archive, first).await.unwrap().unwrap();
    assert_eq!(found.sha256, kept.identity.sha256);
    add(890_003, Some(0.9), "saved").await;
    add(890_004, Some(0.5), "saved").await;
    add(890_005, Some(0.99), "filtered").await;
    assert_eq!(face().await.unwrap().photo, first);
    let (clearer, _) = add(890_006, Some(0.95), "saved").await;
    assert_eq!(face().await.unwrap().photo, clearer);
    // Once it is gone the next one takes its place.
    for (place, photo) in [(None, clearer), (Some(first_place), first)] {
        sqlx::query("UPDATE library.photo_locations SET absent_at=clock_timestamp() WHERE file_id=$1 AND coalesce($2,id)=id")
            .bind(photo)
            .bind(place)
            .execute(&pool)
            .await
            .unwrap();
        assert_ne!(face().await.unwrap().photo, photo);
    }
    let away = library.faces(Uuid::new_v4()).await.unwrap_err();
    assert_eq!(away.kind, ErrorKind::Unavailable);
    pool.close().await;
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_line_of_the_owner_is_kept_while_only_sure_photos_are_saved() {
    let _counted = COUNTED.lock().await;
    let pool = fixture().await;
    let configurations = ConfigurationRepository::new(pool.clone());
    let base = configurations
        .create_config_revision(&default_configuration().unwrap(), "fixture", None)
        .await
        .unwrap();
    configurations
        .activate_config(base.id, "fixture")
        .await
        .unwrap();
    let library = LibraryRepository::new(pool.clone());
    let choose = async |choice, any_trace_from| {
        let change = PhotoChoiceChange {
            choice,
            any_trace_from,
        };
        library
            .choose_photos(&change, "fixture")
            .await
            .map(|state| (state.choice, state.any_trace_from))
    };
    use PhotoChoice::{AnyTrace, Person};
    choose(AnyTrace, Some(OWNER_UNCERTAIN_THRESHOLD))
        .await
        .unwrap();
    assert_eq!(
        choose(AnyTrace, Some(0.125)).await.unwrap(),
        (AnyTrace, 0.125)
    );
    assert_eq!(choose(AnyTrace, None).await.unwrap(), (AnyTrace, 0.125));
    assert_eq!(choose(Person, None).await.unwrap(), (Person, 0.125));
    assert_eq!(choose(AnyTrace, None).await.unwrap(), (AnyTrace, 0.125));
    // Back to a line that was used before.
    let first = Some(OWNER_UNCERTAIN_THRESHOLD);
    choose(AnyTrace, first).await.unwrap();
    assert_eq!(
        choose(Person, None).await.unwrap(),
        (Person, OWNER_UNCERTAIN_THRESHOLD)
    );
    // A lower sure score leaves no room for the line that was used last.
    choose(AnyTrace, Some(0.39)).await.unwrap();
    let mut lower = default_configuration().unwrap().into_value();
    lower["person_filter"]["confidence_threshold"] = serde_json::json!(0.35);
    let lower = configurations
        .create_config_revision(
            &muselens_core::setup::configuration::ValidatedConfiguration::new(lower).unwrap(),
            "fixture",
            None,
        )
        .await
        .unwrap();
    configurations
        .activate_config(lower.id, "fixture")
        .await
        .unwrap();
    assert_eq!(
        choose(AnyTrace, None).await.unwrap(),
        (AnyTrace, OWNER_UNCERTAIN_THRESHOLD)
    );
    for (choice, line) in [(Person, 0.2), (AnyTrace, 0.4), (AnyTrace, f64::NAN)] {
        assert_eq!(
            choose(choice, Some(line)).await.unwrap_err().kind,
            ErrorKind::Invalid
        );
    }
}
