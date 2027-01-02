//! Ignored, explicitly socket-gated. The gallery through the runtime account on invented
//! photos of one folder. Run by tests/compact-library.sh --typed.
use muselens_core::{
    archive::gallery::{CaptionOutcome, Gallery, GalleryQuestion},
    contracts::gallery::{CaptionAuthor, CaptionRequest, GalleryView, PhotoDetail},
};
use muselens_postgres::archive::gallery::GalleryRepository;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};

const FOLDER: &str = "갤러리";

async fn pool() -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("muselens_runtime")
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::query("UPDATE library.storage_roots SET archive_uuid=coalesce(archive_uuid,gen_random_uuid()) WHERE location_key='compact_fixture'")
        .execute(&pool)
        .await
        .unwrap();
    pool
}

/// A photo that came so many days ago.
async fn photo(pool: &PgPool, number: i64, days: i32, via: &str) -> i64 {
    photo_in(pool, FOLDER, number, days, via).await
}
async fn photo_in(pool: &PgPool, folder: &str, number: i64, days: i32, via: &str) -> i64 {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,
          pixel_width,pixel_height,added_at,added_via)
         SELECT $1,encode(sha256(('g'||$1)::bytea),'hex'),encode(sha512(('g'||$1)::bytea),'hex'),encode(sha256(('h'||$1)::bytea),'hex'),
          'complete_triple_hash','x','x',1440,1800,clock_timestamp()-make_interval(days=>$2),$3 RETURNING id",
    )
    .bind(number)
    .bind(days)
    .bind(via)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,verified_at,created_at,last_seen_at)
         VALUES($1,'compact_fixture',$2,$3,'retained','x','x','x')",
    )
    .bind(id)
    .bind(folder)
    .bind(format!("{number}.jpg"))
    .execute(pool)
    .await
    .unwrap();
    id
}

/// Every photo of a list, read in pages of this size.
async fn all(gallery: &GalleryRepository, mut question: GalleryQuestion, limit: u16) -> Vec<i64> {
    question.limit = limit;
    let mut found = Vec::new();
    loop {
        let page = gallery.page(&question).await.unwrap();
        assert!(page.photos.len() <= limit.into());
        found.extend(page.photos.iter().map(|photo| photo.id));
        match page.next_cursor {
            Some(next) => question.cursor = Some(next.parse().unwrap()),
            None => return found,
        }
    }
}
fn of(view: GalleryView) -> GalleryQuestion {
    GalleryQuestion {
        view,
        folder: Some(FOLDER.into()),
        ..GalleryQuestion::default()
    }
}
fn done(outcome: Option<CaptionOutcome>) -> PhotoDetail {
    match outcome {
        Some(CaptionOutcome::Done(photo)) => *photo,
        other => panic!("{other:?}"),
    }
}
fn changed(outcome: Option<CaptionOutcome>) -> PhotoDetail {
    match outcome {
        Some(CaptionOutcome::Changed(photo)) => *photo,
        other => panic!("{other:?}"),
    }
}
async fn model_writes(pool: &PgPool, photo: i64, text: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO library.captions(file_id,origin,caption,details,provider,model,prompt_revision)
         VALUES($1,'model',$2,'{}','ollama','fixture','r') RETURNING id",
    )
    .bind(photo)
    .bind(text)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn photos_without_a_caption_are_told_by_their_reason() {
    let pool = pool().await;
    let gallery = GalleryRepository::new(pool.clone());
    let folder = "캡션 없음";
    let mut photos = Vec::new();
    for number in 920_101..=920_104 {
        photos.push(photo_in(&pool, folder, number, 0, "collected").await);
    }
    let [a, b, c, d] = photos[..] else {
        unreachable!()
    };
    let missing = async || {
        let all = gallery.missing().await.unwrap();
        assert_eq!(
            all.photos,
            all.reasons.iter().map(|one| one.photos).sum::<u64>()
        );
        move |reason: &str| {
            let found = all.reasons.iter().find(|one| one.reason == reason);
            found.map_or(0, |one| one.photos)
        }
    };
    let earlier = missing().await;
    for (id, result) in [(a, "no_human"), (b, "error"), (c, "human")] {
        sqlx::query("UPDATE library.photos SET person_result=$2 WHERE id=$1")
            .bind(id)
            .bind(result)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO library.processing_tasks(kind,state,file_id,error_type) VALUES('caption','waiting',$1,'format_short')")
        .bind(d)
        .execute(&pool)
        .await
        .unwrap();
    let now = missing().await;
    assert_eq!(now("waiting") + 3, earlier("waiting"));
    for (reason, photo) in [
        ("no_person", a),
        ("analysis_error", b),
        ("format_short", d),
        ("waiting", c),
    ] {
        let question = GalleryQuestion {
            reason: Some(reason.into()),
            view: GalleryView::WithoutCaption,
            folder: Some(folder.into()),
            ..GalleryQuestion::default()
        };
        let found = all(&gallery, question, 1).await;
        assert!(found.contains(&photo), "{reason}");
        assert_eq!(found, [photo], "{reason}");
        assert!(reason == "waiting" || now(reason) == earlier(reason) + 1);
    }
    sqlx::query("UPDATE library.processing_tasks SET state='cancelled' WHERE file_id=$1")
        .bind(d)
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn lists_hold_every_photo_once_in_their_order() {
    let pool = pool().await;
    let gallery = GalleryRepository::new(pool.clone());
    let before = gallery.counts().await.unwrap();
    let mut photos = Vec::new();
    for (number, days, via) in [
        (920_001, 0, "collected"),
        (920_002, 0, "owner"),
        (920_003, 5, "collected"),
        (920_004, 20, "collected"),
        (920_005, 90, "collected"),
        (920_006, 1, "collected"),
    ] {
        photos.push(photo(&pool, number, days, via).await);
    }
    let [a, b, c, d, e, gone] = photos[..] else {
        unreachable!()
    };
    // An older post with two slides, a newer one, and photos of no post.
    let profile: i64 = sqlx::query_scalar(
        "INSERT INTO library.profiles(username,download_folder_name,created_at,updated_at) VALUES('demo_gallery',$1,'x','x') RETURNING id",
    )
    .bind(FOLDER)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (code, day, slides) in [
        ("Old", "2025-01-02", vec![(1, d), (2, a)]),
        ("New", "2025-03-04", vec![(1, c)]),
    ] {
        let post: i64 = sqlx::query_scalar(
            "INSERT INTO library.posts(profile_id,shortcode,canonical_url,published_at_utc,publication_calendar_date,discovery_order,
              source,status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
             VALUES($1,$2,'https://demo.invalid/'||$2,$3||'T01:02:03Z',$3,1,'x','completed',true,false,0,'x','x','x') RETURNING id",
        )
        .bind(profile)
        .bind(code)
        .bind(day)
        .fetch_one(&pool)
        .await
        .unwrap();
        for (slide, id) in slides {
            sqlx::query(
                "INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,attempts,discovered_at,updated_at)
                 VALUES($1,$2,$2::text,'image','saved',false,$3,0,'x','x')",
            )
            .bind(post)
            .bind(slide)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    sqlx::query("UPDATE library.photo_locations SET state='missing' WHERE file_id=$1")
        .bind(gone)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE library.photos SET removed_at=clock_timestamp() WHERE id=$1")
        .bind(gone)
        .execute(&pool)
        .await
        .unwrap();

    for limit in [1, 2, 3, 200] {
        for (view, wanted) in [
            (GalleryView::Today, vec![b, a]),
            (GalleryView::Week, vec![b, a, c]),
            (GalleryView::Month, vec![b, a, c, d]),
            (GalleryView::All, vec![c, d, a, e, b]),
            (GalleryView::WithoutCaption, vec![c, d, a, e, b]),
            (GalleryView::Corrected, vec![]),
            (GalleryView::Added, vec![b]),
            (GalleryView::Removed, vec![gone]),
        ] {
            let found = all(&gallery, of(view), limit).await;
            assert_eq!(found, wanted, "{view:?} by {limit}");
        }
        // Without a folder the newest number is first, and other folders are there too.
        let every = all(&gallery, GalleryQuestion::default(), limit.max(3)).await;
        assert!(every.is_sorted_by(|a, b| a > b));
        assert!(photos[..5].iter().all(|id| every.contains(id)) && !every.contains(&gone));
        assert!(limit < 200 || every.len() as u64 == gallery.counts().await.unwrap().all);
    }
    let page = gallery
        .page(&GalleryQuestion {
            limit: 1,
            ..of(GalleryView::All)
        })
        .await
        .unwrap();
    let first = &page.photos[0];
    assert_eq!(
        (first.width, first.height, first.folder.as_str()),
        (Some(1440), Some(1800), FOLDER)
    );
    assert_eq!(first.username.as_deref(), Some("demo_gallery"));
    assert_eq!(first.posted_on.as_deref(), Some("2025-03-04"));

    // Words of captions, with letters that mean something to the search itself.
    gallery
        .save_caption(a, None, "A Red dress, 100% silk")
        .await
        .unwrap();
    gallery
        .save_caption(d, None, "빨간 드레스 red")
        .await
        .unwrap();
    for (words, wanted) in [
        ("red", vec![d, a]),
        ("DRESS red", vec![a]),
        ("드레스", vec![d]),
        ("0%", vec![a]),
        ("a%d", vec![]),
        ("_", vec![]),
        ("\\", vec![]),
    ] {
        let question = GalleryQuestion {
            words: GalleryQuestion::words(words).unwrap(),
            ..of(GalleryView::All)
        };
        assert_eq!(all(&gallery, question, 1).await, wanted, "{words}");
    }
    assert_eq!(all(&gallery, of(GalleryView::Corrected), 1).await, [d, a]);

    let now = gallery.counts().await.unwrap();
    for (was, is, more) in [
        (before.today, now.today, 2),
        (before.week, now.week, 3),
        (before.month, now.month, 4),
        (before.all, now.all, 5),
        (before.corrected, now.corrected, 2),
        (before.added, now.added, 1),
        (before.removed, now.removed, 1),
        (before.without_caption, now.without_caption, 3),
    ] {
        assert_eq!(is - was, more);
    }
    let folders = gallery.folders().await.unwrap().folders;
    let folder = folders.iter().find(|one| one.folder == FOLDER).unwrap();
    assert_eq!(
        (folder.photos, &folder.usernames[..]),
        (5, &["demo_gallery".to_owned()][..])
    );

    // One photo, and the file of it.
    let shown = gallery.photo(a).await.unwrap().unwrap();
    assert_eq!(
        (shown.places[0].name.as_str(), shown.posts[0].slide),
        ("920001.jpg", 2)
    );
    assert_eq!(shown.posts[0].url, "https://demo.invalid/Old");
    let file = gallery.file(a).await.unwrap().unwrap();
    assert_eq!(file.places, [(FOLDER.to_owned(), "920001.jpg".to_owned())]);
    assert_eq!(file.identity.unwrap().byte_size, 920_001);
    let removed = gallery.photo(gone).await.unwrap().unwrap();
    assert!(removed.places.is_empty() && removed.removed_at.is_some());
    assert!(gallery.file(gone).await.unwrap().unwrap().places.is_empty());
    assert!(gallery.photo(-1).await.unwrap().is_none());
    assert!(gallery.file(-1).await.unwrap().is_none());

    // A photo with three files is one photo of each folder that holds it.
    for (folder, name) in [
        (FOLDER, "again"),
        (FOLDER, "again-2"),
        ("갤러리 둘", "again"),
    ] {
        sqlx::query(
            "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,verified_at,created_at,last_seen_at)
             VALUES($1,'compact_fixture',$2,$3,'retained','x','x','x')",
        )
        .bind(a)
        .bind(folder)
        .bind(format!("{name}.jpg"))
        .execute(&pool)
        .await
        .unwrap();
    }
    let folders = gallery.folders().await.unwrap().folders;
    let photos = |name| {
        folders
            .iter()
            .find(|one| one.folder == name)
            .unwrap()
            .photos
    };
    assert_eq!((photos(FOLDER), photos("갤러리 둘")), (5, 1));
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn an_edited_photo_stands_where_its_original_was() {
    let pool = pool().await;
    let gallery = GalleryRepository::new(pool.clone());
    let folder = "편집한 사진";
    let [old, one, edited, two, other] = {
        let mut made = [0; 5];
        for (place, id) in made.iter_mut().enumerate() {
            *id = photo_in(&pool, folder, 940_001 + place as i64, 100, "collected").await;
        }
        made
    };
    let post: i64 = sqlx::query_scalar(
        "WITH who AS (INSERT INTO library.profiles(username,download_folder_name,created_at,updated_at) VALUES('demo_edited',$1,'x','x') RETURNING id)
         INSERT INTO library.posts(profile_id,shortcode,canonical_url,published_at_utc,publication_calendar_date,discovery_order,
          source,status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
         SELECT id,'Edited','https://demo.invalid/Edited','2025-05-06T01:02:03Z','2025-05-06',1,'x','completed',true,false,0,'x','x','x' FROM who RETURNING id",
    )
    .bind(folder)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (slide, id) in [(1, one), (2, old), (3, two)] {
        sqlx::query(
            "INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,attempts,discovered_at,updated_at)
             VALUES($1,$2,$2::text,'image','saved',false,$3,0,'x','x')",
        )
        .bind(post)
        .bind(slide)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO library.photo_links(file_id,related_file_id,reason) VALUES($1,$2,'edited')",
    )
    .bind(edited)
    .bind(old)
    .execute(&pool)
    .await
    .unwrap();
    let list = || GalleryQuestion {
        folder: Some(folder.into()),
        ..GalleryQuestion::default()
    };
    // Both are there: the post shows its own photo, and each leads to the other.
    assert_eq!(
        all(&gallery, list(), 2).await,
        [one, old, two, other, edited]
    );
    for (id, beside, original) in [(old, edited, false), (edited, old, true)] {
        let shown = gallery.photo(id).await.unwrap().unwrap();
        let [found] = shown.edited[..] else {
            panic!("{:?}", shown.edited)
        };
        assert_eq!((found.id, found.original), (beside, original));
    }
    // The original is gone, so the edited one takes its place.
    sqlx::query("UPDATE library.photo_locations SET state='missing' WHERE file_id=$1")
        .bind(old)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(all(&gallery, list(), 1).await, [one, edited, two, other]);
    let page = gallery
        .page(&GalleryQuestion { limit: 9, ..list() })
        .await
        .unwrap();
    assert_eq!(page.photos[1].username.as_deref(), Some("demo_edited"));
    let shown = gallery.photo(edited).await.unwrap().unwrap();
    assert!(shown.edited.is_empty() && shown.posts[0].slide == 2);
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn it_is_told_why_no_caption_came() {
    let pool = pool().await;
    let gallery = GalleryRepository::new(pool.clone());
    let id = photo_in(&pool, "캡션 이유", 950_001, 100, "collected").await;
    let why = async || {
        let shown = gallery.photo(id).await.unwrap().unwrap();
        shown.unwritten.map(|why| (why.reason, why.tries))
    };
    assert_eq!(why().await, None);
    sqlx::query("UPDATE library.photos SET person_result='no_human' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(why().await, Some(("no_person".into(), 0)));
    // The owner wants one all the same.
    done(gallery.ask_caption(id, "owner").await.unwrap());
    assert_eq!(why().await, None);
    sqlx::query("UPDATE library.processing_tasks SET error_type='format_long',attempt_number=2 WHERE file_id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(why().await, Some(("format_long".into(), 2)));
    done(gallery.call_off_caption(id).await.unwrap());
    done(gallery.save_caption(id, None, "mine").await.unwrap());
    assert_eq!(why().await, None);
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_owner_decides_which_caption_counts() {
    let pool = pool().await;
    let gallery = GalleryRepository::new(pool.clone());
    let id = photo_in(&pool, "캡션 고르기", 930_001, 100, "collected").await;
    let written = done(gallery.save_caption(id, None, "mine").await.unwrap());
    let mine = written.caption.unwrap();
    assert_eq!(
        (mine.text.as_str(), mine.by),
        ("mine", CaptionAuthor::Owner)
    );
    // The answer was lost, so the page says it once more. Nothing is written twice.
    let again = done(gallery.save_caption(id, None, "mine").await.unwrap());
    assert_eq!(
        (again.caption.unwrap().id, again.earlier.len()),
        (mine.id, 0)
    );
    // Another page still shows no caption. It overwrites nothing.
    let refused = changed(gallery.save_caption(id, None, "late").await.unwrap());
    assert_eq!(refused.caption.unwrap().id, mine.id);

    // A model writes a new one, which is offered until the owner answers.
    let asked = done(gallery.ask_caption(id, "owner").await.unwrap());
    assert_eq!(asked.request, Some(CaptionRequest::Waiting));
    let asked = done(gallery.ask_caption(id, "owner").await.unwrap());
    assert_eq!(asked.request, Some(CaptionRequest::Waiting));
    let off = done(gallery.call_off_caption(id).await.unwrap());
    assert_eq!(off.request, None);
    let off = done(gallery.call_off_caption(id).await.unwrap());
    assert_eq!(off.request, None);
    // A computer that went away in the middle writes no more, and the request can be called off.
    done(gallery.ask_caption(id, "owner").await.unwrap());
    let computer: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at)
         VALUES(gen_random_uuid(),'desktop','writes','macos',1,true,clock_timestamp()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for (since, request) in [
        ("1 minute", CaptionRequest::Writing),
        ("-1 minute", CaptionRequest::Waiting),
    ] {
        sqlx::query(
            "UPDATE library.processing_tasks SET state='leased',attempt=gen_random_uuid(),client_id=$3,provider='ollama',model='m',
              prompt_revision='r',lease_expires_at=clock_timestamp()+$2::interval
              WHERE file_id=$1 AND kind='caption' AND state IN ('waiting','leased')",
        )
        .bind(id)
        .bind(since)
        .bind(computer)
        .execute(&pool)
        .await
        .unwrap();
        let shown = gallery.photo(id).await.unwrap().unwrap();
        assert_eq!(shown.request, Some(request));
    }
    let off = done(gallery.call_off_caption(id).await.unwrap());
    assert_eq!(off.request, None);
    let first = model_writes(&pool, id, "of the model").await;
    let open = gallery.photo(id).await.unwrap().unwrap();
    assert_eq!(open.caption.unwrap().id, mine.id);
    assert_eq!(open.offered.unwrap().id, first);
    // The present one is kept, and that answers the offer.
    let kept = done(
        gallery
            .choose_caption(id, Some(mine.id), mine.id)
            .await
            .unwrap(),
    );
    assert_eq!(kept.caption.unwrap().id, mine.id);
    assert!(kept.offered.is_none() && kept.earlier[0].id == first);
    // The next one is taken, and the earlier ones stay to go back to.
    let second = model_writes(&pool, id, "better").await;
    let open = gallery.photo(id).await.unwrap().unwrap();
    assert_eq!(open.offered.unwrap().id, second);
    let taken = done(
        gallery
            .choose_caption(id, Some(mine.id), second)
            .await
            .unwrap(),
    );
    let now = taken.caption.unwrap();
    assert_eq!(
        (now.id, now.by, now.model.as_deref()),
        (second, CaptionAuthor::Model, Some("fixture"))
    );
    assert!(taken.offered.is_none());
    let earlier: Vec<_> = taken.earlier.iter().map(|caption| caption.id).collect();
    assert_eq!(earlier, [first, mine.id]);
    // A page that shows the old one changes nothing.
    changed(
        gallery
            .choose_caption(id, Some(mine.id), first)
            .await
            .unwrap(),
    );
    // Nor does a caption of another photo.
    let other = photo_in(&pool, "캡션 고르기", 930_002, 100, "collected").await;
    changed(gallery.choose_caption(other, None, second).await.unwrap());
    for missing in [
        gallery.save_caption(-1, None, "x").await.unwrap(),
        gallery.choose_caption(-1, None, 1).await.unwrap(),
        gallery.ask_caption(-1, "owner").await.unwrap(),
        gallery.call_off_caption(-1).await.unwrap(),
    ] {
        assert!(missing.is_none());
    }
}
