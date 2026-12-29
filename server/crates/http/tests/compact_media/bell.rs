//! The worker hears at once that work waits for it, also after its connection was cut.
use super::*;
use muselens_postgres::base::bell::Bell;

const SOON: Duration = Duration::from_secs(10);

pub(super) async fn the_worker_hears_of_new_work(h: &Harness, client: &Client) {
    let (mut bell, listening) = Bell::new(h.pool.clone());
    let listening = tokio::spawn(listening);
    let rung = async |bell: &mut Bell| tokio::time::timeout(SOON, bell.rung()).await.is_ok();
    assert!(
        rung(&mut bell).await,
        "it looks once when it begins to listen"
    );
    let mut worker = h.worker();
    worker.start().await.unwrap();
    let photo = png([29, 0, 0, 255]);
    let slide = h.start(client, OWNER, "BELL", &photo, Human).await;
    assert!(rung(&mut bell).await, "a photo to look for");
    h.drain(&mut worker).await;
    // Work that is over rings no more, and a bell that nobody heard stays rung.
    let quiet = tokio::time::timeout(Duration::from_millis(300), bell.rung());
    assert!(quiet.await.is_err(), "nothing waits");
    assert!(h.send(client, &slide).await.uploaded);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rung(&mut bell).await, "a photo to store");
    let cut: i64 = sqlx::query_scalar(
        "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity
         WHERE datname=current_database() AND pid<>pg_backend_pid() AND query LIKE 'LISTEN %'",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(cut, 1);
    assert!(rung(&mut bell).await, "it looks again after a cut");
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
    listening.abort();
}
