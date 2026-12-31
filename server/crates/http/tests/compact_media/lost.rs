//! A job stored a photo and goes on later. Meanwhile the NAS lost the photo. If the job still has
//! the post open, it takes the photo again, as the photo of any other job, and stores it once. A
//! post that it had whole is left to the next job.
use super::{super::arrivals::Disturbed, *};
use std::sync::atomic::Ordering;

/// The app opens the post again and hears whether it has to bring the photo.
impl Nas {
    async fn back(&self, job: &Job, code: &str) -> Job {
        let job = self.goes_on(job).await;
        // The run before ended when the photo was stored and the post was not closed yet.
        sqlx::query(
            "UPDATE library.job_posts t SET job_state='actionable' FROM library.posts p
             WHERE p.id=t.post_id AND p.shortcode=$1 AND t.job_id=$2::text::uuid",
        )
        .bind(code)
        .bind(job.claim["job_id"].as_str())
        .execute(&self.h.pool)
        .await
        .unwrap();
        self.h.discover(&self.client, &job.claim, &[code]).await;
        assert_eq!(self.work(&job).await, [code]);
        job
    }
    async fn asks(&self, job: &Job, code: &str) -> (Value, Value) {
        let told = self.resume(job, code).await;
        (
            told["slides"][0]["state"].clone(),
            told["terminal_for_job"].clone(),
        )
    }
    /// The state of the post in its job, and how many receipts and uploads the photo has.
    async fn record(&self, job: &Job, code: &str) -> (String, i64, i64) {
        sqlx::query_as(
            "SELECT t.job_state,(SELECT count(*) FROM library.receipts r WHERE r.kind='asset' AND r.job_id=t.job_id AND r.asset_id=s.id),
              (SELECT count(*) FROM library.processing_tasks u WHERE u.kind='upload' AND u.job_id=t.job_id AND u.asset_id=s.id)
             FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id JOIN library.post_photos s ON s.post_id=p.id
             WHERE t.job_id=$1::text::uuid AND p.shortcode=$2",
        )
        .bind(job.claim["job_id"].as_str())
        .bind(code)
        .fetch_one(&self.h.pool)
        .await
        .unwrap()
    }
    async fn there_once(&self, code: &str, photo: &[u8]) {
        let place = self.path_of(code).await;
        let places = self.h.places(self.h.photo(code).await).await;
        let there = places.iter().filter(|(_, state)| state == "retained");
        assert_eq!(there.count(), 1, "{places:?}");
        assert_eq!(self.h.copies(photo), 1, "{place}");
        self.h.keeps_its_promises(code).await;
    }
    async fn lose(&self, code: &str) {
        let places = self.h.places(self.h.photo(code).await).await;
        let (path, _) = places
            .iter()
            .find(|(_, state)| state == "retained")
            .unwrap();
        std::fs::remove_file(self.h.file(path)).unwrap();
    }
}

pub(super) async fn a_job_takes_again_what_it_stored_itself(nas: &mut Nas) {
    const RETAINED: &str = "retained";
    let code = "LOSTAGAIN";
    let photo = png([7, 7, 7, 255]);
    let mut job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &[code]).await;
    for other in nas.work(&job).await {
        if other != code {
            nas.skip(&job, &other, "download", "download_failed").await;
        }
    }
    assert!(nas.download(&job, code, &photo, Human).await.uploaded);
    assert_eq!(nas.asks(&job, code).await, (json!(RETAINED), json!(true)));

    // More often than the worker tries a photo that fails: each time begins anew.
    for round in 2..=6 {
        nas.lose(code).await;
        job = nas.back(&job, code).await;
        // The app is asked for the photo, and the post is open until it came.
        assert_eq!(
            nas.asks(&job, code).await,
            (json!("redeclare"), json!(false))
        );
        assert_eq!(nas.record(&job, code).await.0, "actionable");
        let ended = nas.download(&job, code, &photo, Human).await;
        assert!(ended.uploaded, "round {round}");
        assert_eq!(nas.asks(&job, code).await, (json!(RETAINED), json!(true)));
        assert_eq!(
            nas.record(&job, code).await,
            ("accepted".into(), 1, round),
            "round {round}"
        );
        nas.there_once(code, &photo).await;
    }

    // Nothing is lost: nothing is brought, and other bytes are not taken for it.
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await, (json!(RETAINED), json!(true)));

    // The run ends after it announced the photo and before it sent it.
    nas.lose(code).await;
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    nas.h.inspect(&nas.client, &job.claim, code).await;
    let descriptor = Harness::descriptor(code, &photo);
    let (receipt, descriptor, report) = nas
        .h
        .analyze_descriptor(&nas.client, &job.claim, descriptor, &photo, Human)
        .await;
    nas.h.drain(&mut nas.worker).await;
    let mut slide = Started {
        claim: job.claim.clone(),
        receipt,
        descriptor,
        report: report.report_id,
        payload: photo.clone(),
    };
    let upload = nas.h.announce(&nas.client, &slide, Uuid::new_v4()).await;
    assert_eq!(upload["disposition"], "upload_required");
    // The clock of the database was hours ahead when the photo before was stored. Now it is right.
    sqlx::query("UPDATE library.processing_tasks SET created_at=created_at-interval '9 hours' WHERE kind='upload' AND id=$1::text::uuid")
        .bind(upload["upload_id"].as_str())
        .execute(&nas.h.pool)
        .await
        .unwrap();
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    nas.h.declare(&nas.client, &job.claim, code, &photo).await;
    nas.h.drain(&mut nas.worker).await;
    slide.claim = job.claim.clone();
    assert!(nas.h.send(&nas.client, &slide).await.uploaded);
    nas.h.drain(&mut nas.worker).await;
    assert_eq!(nas.asks(&job, code).await, (json!(RETAINED), json!(true)));
    nas.there_once(code, &photo).await;

    // The owner put it back elsewhere just before the app brought it.
    nas.lose(code).await;
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    nas.h.write("Photos/put back.png", &photo);
    assert!(!nas.download(&job, code, &photo, Human).await.uploaded);
    assert_eq!(nas.asks(&job, code).await, (json!(RETAINED), json!(true)));
    nas.there_once(code, &photo).await;

    // Instagram gives another file of it now.
    nas.lose(code).await;
    job = nas.back(&job, code).await;
    let other = png([8, 8, 8, 255]);
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    assert!(nas.download(&job, code, &other, Human).await.uploaded);
    nas.there_once(code, &other).await;
    assert_eq!(nas.h.copies(&photo), 0);

    // Nobody is on it by the rules of today: it ends as not wanted, and nothing is stored.
    nas.lose(code).await;
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    assert!(!nas.download(&job, code, &other, NoHuman).await.uploaded);
    assert_eq!(nas.asks(&job, code).await, (json!("filtered"), json!(true)));
    assert_eq!(nas.h.copies(&other), 0);
    nas.end(&job).await;
    nas.h.keeps_its_promises("after the job").await;
}

/// The run ended while it took a lost photo again, and then the photo is back on the NAS. It is
/// the one to keep: nothing is brought, also when Instagram gives another file of it now.
pub(super) async fn a_photo_that_is_back_is_not_taken(nas: &mut Nas) {
    let code = "BACKAGAIN";
    let (photo, other) = (png([17, 7, 7, 255]), png([18, 8, 8, 255]));
    let mut job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &[code]).await;
    for left in nas.work(&job).await {
        if left != code {
            nas.skip(&job, &left, "download", "download_failed").await;
        }
    }
    assert!(nas.download(&job, code, &photo, Human).await.uploaded);
    let path = nas.path_of(code).await;
    // How far the run came: the bytes named, judged, or announced.
    for steps in 1..=3 {
        nas.lose(code).await;
        job = nas.back(&job, code).await;
        assert_eq!(nas.asks(&job, code).await.0, "redeclare");
        nas.h.inspect(&nas.client, &job.claim, code).await;
        if steps == 1 {
            nas.h.declare(&nas.client, &job.claim, code, &other).await;
        } else {
            let descriptor = Harness::descriptor(code, &other);
            let (receipt, descriptor, report) = nas
                .h
                .analyze_descriptor(&nas.client, &job.claim, descriptor, &other, Human)
                .await;
            nas.h.drain(&mut nas.worker).await;
            if steps == 3 {
                let slide = Started {
                    claim: job.claim.clone(),
                    receipt,
                    descriptor,
                    report: report.report_id,
                    payload: other.clone(),
                };
                nas.h.announce(&nas.client, &slide, Uuid::new_v4()).await;
            }
        }
        nas.h.write(&path, &photo);
        job = nas.back(&job, code).await;
        assert_eq!(
            nas.asks(&job, code).await,
            (json!("retained"), json!(true)),
            "after {steps} steps"
        );
        nas.there_once(code, &photo).await;
        assert_eq!(nas.h.copies(&other), 0);
    }
    // Lost once more, it is taken as ever.
    nas.lose(code).await;
    job = nas.back(&job, code).await;
    assert_eq!(nas.asks(&job, code).await.0, "redeclare");
    assert!(nas.download(&job, code, &other, Human).await.uploaded);
    nas.there_once(code, &other).await;
    nas.end(&job).await;
}

/// The archive refused the new files until their tries came to an end: of a photo that was lost, of
/// one that the owner chose and of one that the owner wants larger. The next run takes them.
pub(super) async fn a_photo_that_could_not_be_stored_is_tried_again(nas: &mut Nas) {
    let codes = ["GIVENUP1", "GIVENUP2", "GIVENUP3"];
    let old: Vec<_> = (1..=3).map(|n| png([71, n, 0, 255])).collect();
    let new: Vec<_> = (1..=3).map(|n| png([72, n, 0, 255])).collect();
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &codes).await;
    for ((code, photo), decision) in codes.iter().zip(&old).zip([Human, NoHuman, Human]) {
        nas.download(&job, code, photo, decision).await;
    }
    nas.end(&job).await;
    nas.lose(codes[0]).await;
    assert_eq!(nas.want(codes[1], 1).await, StatusCode::OK);
    let yesterday = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    let larger = json!({"posts":[codes[2]],"larger":{"narrower_than":7,"since":yesterday}});
    assert_eq!(nas.ask_for(larger).await, StatusCode::OK);

    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    let mut work = nas.work(&job).await;
    work.sort();
    assert_eq!(work, codes);
    let mut slides = Vec::new();
    for (code, photo) in codes.iter().zip(&new) {
        nas.h.inspect(&nas.client, &job.claim, code).await;
        let descriptor = Harness::descriptor(code, photo);
        let (receipt, descriptor, report) = nas
            .h
            .analyze_descriptor(&nas.client, &job.claim, descriptor, photo, Human)
            .await;
        slides.push(Started {
            claim: job.claim.clone(),
            receipt,
            descriptor,
            report: report.report_id,
            payload: photo.clone(),
        });
    }
    nas.h.drain(&mut nas.worker).await;
    for (code, slide) in codes.iter().zip(&slides) {
        assert!(nas.h.send(&nas.client, slide).await.uploaded, "{code}");
        // It is on its way.
        assert_eq!(nas.listed(code).await, Value::Null, "{code}");
        assert_eq!(nas.want(code, 1).await, StatusCode::CONFLICT, "{code}");
    }
    nas.h.complete(&nas.client, &job.claim).await;
    let archive = Disturbed::new(nas.h.archive());
    archive.broken.store(true, Ordering::Relaxed);
    let mut worker = nas.h.worker_with(archive).with_moves(nas.h.archive());
    worker.start().await.unwrap();
    for _ in 0..3 {
        nas.h.drain(&mut worker).await;
        nas.h.no_wait().await;
    }
    let end = nas.h.terminal(&nas.client, &job.claim).await;
    assert_eq!(end["state"], "failed", "{end}");

    for code in codes {
        let post = nas.listed(code).await;
        assert_eq!(
            (&post["next"], &post["missing_photos"], &post["tries"]),
            (&json!("next_run"), &json!(1), &json!(1)),
            "{code}"
        );
    }
    assert_eq!(nas.retry(&codes).await, StatusCode::OK);
    let posts: Vec<(&str, &[u8])> = codes
        .into_iter()
        .zip(new.iter().map(Vec::as_slice))
        .collect();
    let (_, mut work) = nas.collect(&posts).await;
    work.sort();
    assert_eq!(work, codes);
    for (code, photo) in posts {
        assert_eq!(nas.h.copies(photo), 1, "{code}");
        assert_eq!(nas.listed(code).await, Value::Null, "{code}");
    }
    assert!(nas.in_vain().await.is_empty());
    nas.h.keeps_its_promises("after what was given up").await;
}
