//! An archive that is away, silent, busy or failing, and work that the owner stopped.
use super::*;

/// The archive goes away again and again, each time while the same photo is looked for or
/// written. The photo waits in its queue and is stored without another download.
pub(super) async fn outages_cost_no_tries(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 0, 0, 255]);
    let slide = h.start(client, OWNER, "FLAP", &photo, Human).await;
    for _ in 0..5 {
        archive.leaves.store(true, Ordering::Relaxed);
        worker.process_one().await.expect("a try in the outage");
        h.outage_ends(&archive, &mut worker, "verify").await;
    }
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    for _ in 0..5 {
        archive.leaves.store(true, Ordering::Relaxed);
        worker.process_one().await.expect("a try in the outage");
        h.outage_ends(&archive, &mut worker, "publish").await;
    }
    // Then it is full. The photo waits, and the archive still counts as there.
    archive.full.store(true, Ordering::Relaxed);
    h.drain(&mut worker).await;
    assert_eq!(h.copies(&photo), 0);
    assert_eq!(h.archive_health().await, "healthy");
    archive.full.store(false, Ordering::Relaxed);
    // Then it lets nobody write, and looks as before. It counts as away until it takes a file.
    archive.refuses.store(true, Ordering::Relaxed);
    for _ in 0..7 {
        // While it is away, a step of the worker ends with that error.
        let _ = worker.process_one().await;
        h.no_wait().await;
    }
    assert_eq!(h.copies(&photo), 0);
    assert_eq!(h.archive_health().await, "unavailable");
    archive.refuses.store(false, Ordering::Relaxed);
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
}

/// The NAS restarts and the server waits inside of a file operation. Everybody is told so, and
/// the photo goes on where it was as soon as there is an answer.
pub(super) async fn a_silent_archive_is_waited_for(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 2, 0, 255]);
    let slide = h.start(client, OWNER, "SILENT", &photo, Human).await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    archive.silent.store(true, Ordering::Relaxed);
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let soon = Duration::from_millis(50);
    let watch = worker.archive_watch().paced(soon, soon);
    let becomes = async |wanted: &str| {
        while h.archive_health().await != wanted {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let told = async {
        while !archive.asked.load(Ordering::Relaxed) {
            tokio::time::sleep(soon).await;
        }
        let watch = tokio::spawn(watch.serve(stopped));
        becomes("unavailable").await;
        archive.silent.store(false, Ordering::Relaxed);
        becomes("healthy").await;
        Some(watch)
    };
    let both = async { tokio::join!(worker.process_one(), told) };
    let both = tokio::time::timeout(Duration::from_secs(60), both).await;
    let (worked, watch) = both.expect("the archive is told of");
    assert!(worked.unwrap());
    stop.send_replace(true);
    watch.unwrap().await.unwrap();
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
}

/// The copy of a stored photo could not be removed at that moment. The server clears it while it
/// goes on, and not only when it starts again.
pub(super) async fn a_copy_that_stayed_is_cleared(h: &Harness) {
    let mut worker = h.worker_with(Arc::new(h.archive()));
    worker.start().await.unwrap();
    let key: String = sqlx::query_scalar(
        "SELECT details->>'staging_object_key' FROM library.processing_tasks
          WHERE kind='upload' AND state='retained' LIMIT 1",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    let copy = h.staging_root.join(key);
    assert!(!copy.exists());
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, b"copy").unwrap();
    h.drain(&mut worker).await;
    assert!(!copy.exists());
}

/// The owner stops all work, restarts the NAS and starts again. What has begun is finished, and
/// nothing begins until the archive proved that it can be written.
pub(super) async fn the_owner_lets_all_work_stand_still(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let desk = MaintenanceRepository::new(h.pool.clone());
    let state = async || desk.maintenance().await.unwrap().state;
    let photo = png([24, 3, 0, 255]);
    let slide = h.start(client, OWNER, "STILL", &photo, Human).await;
    h.drain(&mut worker).await;
    assert_eq!(state().await, MaintenanceState::Working);
    desk.start("fixture").await.unwrap();
    assert_eq!(state().await, MaintenanceState::Working, "nothing to start");
    desk.stop("fixture").await.unwrap();
    assert_eq!(state().await, MaintenanceState::Stopping);
    let refused = async || {
        let wish = json!({"campaign_id":Uuid::new_v4(),"profile_username":OWNER,
            "capabilities":client.capabilities});
        let key = Some(Uuid::new_v4());
        let claim = h.api(
            "POST",
            "/api/v1/jobs/claim",
            Some(&client.token),
            key,
            Some(wish),
        );
        claim.await.json()["code"] == "server_updating"
    };
    assert!(refused().await);
    // The photo on its way is still taken and stored.
    assert!(h.send(client, &slide).await.uploaded);
    let photos = async || desk.maintenance().await.unwrap().left.photos;
    assert_eq!(photos().await, 1);
    // It waits in its queue while the archive is away, and holds up nobody who repairs that.
    archive.away.store(true, Ordering::Relaxed);
    let _ = worker.process_one().await;
    assert_eq!(photos().await, 0);
    archive.away.store(false, Ordering::Relaxed);
    worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    assert_eq!(photos().await, 1);
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
    assert_eq!(state().await, MaintenanceState::Stopped);

    archive.away.store(true, Ordering::Relaxed);
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let soon = Duration::from_millis(50);
    let watch = worker.archive_watch().paced(soon, Duration::from_secs(20));
    let watch = tokio::spawn(watch.serve(stopped));
    desk.start("fixture").await.unwrap();
    tokio::time::sleep(soon * 10).await;
    assert_eq!(state().await, MaintenanceState::Starting);
    assert!(refused().await);
    // Another stop takes the wish back, also when the archive is there again.
    desk.stop("fixture").await.unwrap();
    tokio::time::sleep(soon * 10).await;
    archive.away.store(false, Ordering::Relaxed);
    tokio::time::sleep(soon * 10).await;
    assert_eq!(state().await, MaintenanceState::Stopped);
    desk.start("fixture").await.unwrap();
    let works = async {
        while state().await != MaintenanceState::Working {
            tokio::time::sleep(soon).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), works)
        .await
        .expect("the work goes on");
    // The next collection of this test shows that the computers get work again.
    stop.send_replace(true);
    watch.await.unwrap();
}

/// A database that is busy for a while costs a photo no try, neither when it is looked for nor
/// when it is written.
pub(super) async fn a_busy_database_costs_no_tries(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 14, 0, 255]);
    let slide = h.start(client, OWNER, "BUSY", &photo, Human).await;
    let busy = async |worker: &mut ArchiveWorker| {
        archive.busy.store(true, Ordering::Relaxed);
        for _ in 0..5 {
            h.drain(worker).await;
            h.no_wait().await;
        }
        archive.busy.store(false, Ordering::Relaxed);
    };
    busy(&mut worker).await;
    h.drain(&mut worker).await;
    let ended = h.send(client, &slide).await;
    assert!(ended.uploaded, "{}", ended.receipt);
    busy(&mut worker).await;
    assert_eq!(h.copies(&photo), 0);
    assert_eq!(h.archive_health().await, "healthy");
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
}

/// Somebody else holds what the worker has to write, for longer than the database waits. It is
/// not even told that the photo failed. Neither a photo to add nor one to look for loses a try.
pub(super) async fn a_long_lock_costs_no_tries(h: &Harness, client: &Client) {
    let impatient = (*h.pool.connect_options())
        .clone()
        .options([("lock_timeout", "200ms")]);
    let pool = sqlx::PgPool::connect_with(impatient).await.unwrap();
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_of(pool, archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 15, 0, 255]);
    let slide = h.start(client, OWNER, "LOCKED", &photo, Human).await;
    locked(h, &archive, &mut worker, &slide).await;
    h.drain(&mut worker).await;
    let ended = h.send(client, &slide).await;
    assert!(ended.uploaded, "{}", ended.receipt);
    locked(h, &archive, &mut worker, &slide).await;
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
}
/// More often than a photo has tries, somebody takes the receipt while the worker is at it.
async fn locked(h: &Harness, archive: &Disturbed, worker: &mut ArchiveWorker, slide: &Started) {
    let receipt: Uuid = slide.receipt["receipt_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    for _ in 0..4 {
        let (hold, held) = std::sync::mpsc::channel();
        let (pool, runtime) = (h.pool.clone(), tokio::runtime::Handle::current());
        *archive.before_work.lock().unwrap() = Some(Box::new(move || {
            let lock = runtime.block_on(async {
                let mut lock = pool.begin().await.unwrap();
                sqlx::query("SELECT FROM library.receipts WHERE id=$1 FOR UPDATE")
                    .bind(receipt)
                    .execute(&mut *lock)
                    .await
                    .unwrap();
                lock
            });
            hold.send(lock).unwrap();
        }));
        let refused = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Err(error) = worker.process_one().await {
                    break error;
                }
            }
        })
        .await
        .expect("nothing was held up");
        assert_eq!(refused.code, Error::DATABASE_AWAY);
        drop(held.recv().unwrap());
        h.drain(worker).await;
        let task: (String, i32) = sqlx::query_as(
            "SELECT t.state,t.attempt_number FROM library.processing_tasks t
             WHERE t.state NOT IN ('done','succeeded') AND (t.receipt_id=$1
               OR t.upload_id=(SELECT r.upload_id FROM library.receipts r WHERE r.id=$1))",
        )
        .bind(receipt)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        assert_eq!(task, ("retry_wait".into(), 0));
        h.no_wait().await;
    }
}

/// A photo failed while the clock of the database was nine hours ahead, as after a start with the
/// clock of the hardware. The worker of another one ended in its middle.
pub(super) async fn a_clock_set_back_holds_nothing_up(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 16, 0, 255]);
    let slide = h.start(client, OWNER, "CLOCK", &photo, Human).await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    archive.busy.store(true, Ordering::Relaxed);
    h.drain(&mut worker).await;
    archive.busy.store(false, Ordering::Relaxed);
    for (waits, set) in [
        ("processing_tasks WHERE state='retry_wait'", "not_before"),
        (
            "job_runs WHERE state IN ('leased','running')",
            "lease_expires_at",
        ),
    ] {
        let (table, open) = waits.split_once(" WHERE ").unwrap();
        let ahead =
            format!("UPDATE library.{table} SET {set}={set}+interval '9 hours' WHERE {open}");
        let moved = sqlx::query(&ahead).execute(&h.pool).await.unwrap();
        assert_eq!(moved.rows_affected(), 1, "{table}");
    }
    h.drain(&mut worker).await;
    assert_eq!(h.copies(&photo), 0);
    // The next one looks after it as soon as it has nothing to do, and later every ten minutes.
    let mut worker = h.worker_with(archive).with_moves(h.archive());
    worker.start().await.unwrap();
    h.drain(&mut worker).await;
    let left: f64 = sqlx::query_scalar(
        "SELECT max(extract(epoch FROM lease_expires_at-clock_timestamp()))::float8
         FROM library.job_runs WHERE state IN ('leased','running')",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert!((0.0..=60.0).contains(&left), "{left}");
    h.end(client, &mut worker, &slide).await;
    assert_eq!(h.copies(&photo), 1);
}

/// The archive is there, so it is perhaps the photo that fails, and its tries come to an end.
pub(super) async fn a_failing_photo_is_given_up(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();
    let photo = png([24, 1, 0, 255]);
    let slide = h.start(client, OWNER, "BROKEN", &photo, Human).await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    archive.broken.store(true, Ordering::Relaxed);
    for state in ["publishing", "publishing", "deferred_error"] {
        h.drain(&mut worker).await;
        let id = &slide.receipt["receipt_id"];
        let receipt = h.receipt(client, &slide.claim, id).await;
        assert_eq!(receipt["state"], state, "{receipt}");
        h.no_wait().await;
    }
}
