//! Photos that the owner took out of the archive, and that a collection brings again.
use super::{FOLDER, Uuid};
use crate::support::{Client, Harness, png};
use muselens_core::{archive::cleanup::Cleanup, contracts::cleanup::DeleteForGood};
use muselens_media::worker::ArchiveWorker;
use muselens_postgres::archive::cleanup::CleanupRepository;

/// One that is only in the trash is not on the NAS, and neither is one that the owner deleted
/// for good. What was known about it stays, and so does the caption that the owner wrote.
pub(super) async fn a_photo_out_of_the_archive_is_the_same_one_when_it_comes_back(
    h: &Harness,
    client: &Client,
) {
    let cleanup = CleanupRepository::new(h.pool.clone());
    let mut worker = h.worker().with_moves(h.archive());
    worker.start().await.unwrap();
    for (code, for_good) in [("BINNED", false), ("DELETED", true)] {
        let photo = png([7, 1, u8::from(for_good), 255]);
        let before = h.owned(FOLDER, &format!("{code}.png"), &photo, true).await;
        let place: i64 = sqlx::query_scalar(
            "WITH said AS (INSERT INTO library.captions(file_id,origin,caption,details) VALUES($1,'human','By the owner','{}') RETURNING id),
              shown AS (UPDATE library.photos SET current_caption_id=(SELECT id FROM said) WHERE id=$1)
             SELECT id FROM library.photo_locations WHERE file_id=$1",
        )
        .bind(before)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        cleanup
            .to_trash(before, place, true, "owner")
            .await
            .unwrap();
        h.drain(&mut worker).await;
        let trash = format!(".muselens-trash/{place}");
        h.holds(&trash, &photo);
        if for_good {
            let wanted = DeleteForGood {
                request_id: Uuid::new_v4(),
                places: vec![place],
                files: 1,
                bytes: photo.len() as u64,
            };
            assert_eq!(cleanup.delete_for_good(&wanted, "owner").await.unwrap(), 1);
            h.drain(&mut worker).await;
            assert!(!h.file(&trash).exists());
        }
        assert!(h.collect(client, &mut worker, code, &photo).await);
        assert_eq!(h.photo(code).await, before);
        // The one in the trash and the new one.
        assert_eq!(h.copies(&photo), 2 - usize::from(for_good));
        let caption: String = sqlx::query_scalar(
            "SELECT c.caption FROM library.photos p JOIN library.captions c ON c.id=p.current_caption_id WHERE p.id=$1",
        )
        .bind(before)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        assert_eq!(caption, "By the owner");
    }
    a_photo_that_could_not_be_stored_comes_back(h, &cleanup, &mut worker).await;
}

/// The trash says of a photo that a collection brings again, also when its slide was left at an
/// error, as long as no upload of it is under way.
async fn a_photo_that_could_not_be_stored_comes_back(
    h: &Harness,
    cleanup: &CleanupRepository,
    worker: &mut ArchiveWorker,
) {
    let photo = h.photo("BINNED").await;
    let place: i64 = sqlx::query_scalar(
        "SELECT id FROM library.photo_locations WHERE file_id=$1 AND state='retained'",
    )
    .bind(photo)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    cleanup.to_trash(photo, place, true, "owner").await.unwrap();
    h.drain(worker).await;
    for (status, comes) in [("error", true), ("filtered", false), ("saved", true)] {
        sqlx::query("UPDATE library.post_photos SET status=$2 WHERE file_id=$1")
            .bind(photo)
            .bind(status)
            .execute(&h.pool)
            .await
            .unwrap();
        let page = cleanup.trash(0, 100).await.unwrap();
        let of = page.photos.iter().find(|one| one.place == place).unwrap();
        assert_eq!(of.comes_back, comes, "{status}");
    }
}
