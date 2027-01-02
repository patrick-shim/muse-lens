//! The owner removes and adds slides of a post that was collected before. A record keeps its
//! number and its photo, and a wider photo takes the place of a narrower one.
use super::*;
use crate::support::wide_png;
use muselens_postgres::screens::progress::ProgressRepository;

/// Number, state, width, whether it left the post, and the version of the app.
type Record = (i32, String, Option<i32>, bool, Option<String>);

const CODE: &str = "CHANGES";

fn slide(number: usize, path: &str, photo: &[u8]) -> Value {
    let mut slide = Harness::descriptor(CODE, photo);
    slide["slide_index"] = json!(number);
    slide["stable_key"] = json!(format!("instagram:{CODE}:{number:04}"));
    slide["source_path"] = json!(path);
    slide["carousel_complete"] = json!(false);
    slide["expected_assets"] = Value::Null;
    slide
}
impl Nas {
    async fn known(&self, job: &Job) -> Value {
        let path = format!("posts/{CODE}/resume");
        let ask = json!({"post_skips":true,"identities":true});
        self.call(job, &path, ask).await
    }
    async fn seal(&self, job: &Job, there: &[i64], gone: &[i64]) -> (StatusCode, Value) {
        let mut request = lease(&job.claim);
        request["slides"] = there
            .iter()
            .map(|number| json!({"kind":"photo","slide_index":number,"stable_key":format!("instagram:{CODE}:{number:04}")}))
            .collect();
        if !gone.is_empty() {
            request["absent"] = json!(gone);
        }
        let id = job.claim["job_id"].as_str().unwrap();
        let path = format!("/api/v1/jobs/{id}/posts/{CODE}/seal");
        let token = Some(self.client.token.as_str());
        let reply = self
            .h
            .api("POST", &path, token, Some(Uuid::new_v4()), Some(request));
        let reply = reply.await;
        (reply.status, reply.json())
    }
    /// A run that opens the post, whatever is known of it.
    async fn opens(&self) -> Job {
        let job = self.begin().await;
        self.h.discover(&self.client, &job.claim, &[CODE]).await;
        sqlx::query(
            "UPDATE library.job_posts t SET job_state='discovered',date_action=NULL FROM library.posts p
             WHERE p.id=t.post_id AND p.shortcode=$1 AND t.job_id=$2::text::uuid",
        )
        .bind(CODE)
        .bind(job.claim["job_id"].as_str())
        .execute(&self.h.pool)
        .await
        .unwrap();
        self.h.inspect(&self.client, &job.claim, CODE).await;
        job
    }
    /// Number, state, width, the time it left the post, and the app that took it.
    async fn records(&self) -> Vec<Record> {
        sqlx::query_as(
            "SELECT s.slide_index,s.status,p.pixel_width,s.response_metadata ? 'left_post_at',s.response_metadata->>'app_version'
             FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id LEFT JOIN library.photos p ON p.id=s.file_id
             WHERE o.shortcode=$1 ORDER BY 1",
        )
        .bind(CODE)
        .fetch_all(&self.h.pool)
        .await
        .unwrap()
    }
    async fn place_of_the_last(&self) -> String {
        sqlx::query_scalar(
        "SELECT l.relative_path FROM library.photo_locations l JOIN library.post_photos s ON s.file_id=l.file_id
         JOIN library.posts p ON p.id=s.post_id WHERE p.shortcode=$1 AND s.slide_index=4 AND l.state='retained'",
    )
    .bind(CODE)
    .fetch_one(&self.h.pool)
    .await
    .unwrap()
    }
    async fn expected(&self) -> Option<i32> {
        sqlx::query_scalar("SELECT expected_assets FROM library.posts WHERE shortcode=$1")
            .bind(CODE)
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }
}

pub(super) async fn changed_posts_keep_their_photos(nas: &mut Nas) {
    let photos: Vec<_> = (0..5).map(|n| wide_png(8, [90, n, 0, 255])).collect();
    let path = |n: usize| format!("/v/t51/{n}_n.jpg");
    let job = nas.opens().await;
    for n in 1..=3 {
        let photo = &photos[n - 1];
        assert!(
            nas.take(&job, slide(n, &path(n), photo), photo, Human)
                .await
                .uploaded
        );
    }
    assert_eq!(nas.seal(&job, &[1, 2, 3], &[]).await.0, StatusCode::OK);
    nas.end(&job).await;
    let kept = |n: i32| (n, "saved".to_owned(), Some(8), false);
    let known = |rows: Vec<Record>| -> Vec<_> {
        assert!(
            rows.iter().all(|row| row.4.is_some() || row.2.is_none()),
            "{rows:?}"
        );
        rows.into_iter()
            .map(|(a, b, c, d, _)| (a, b, c, d))
            .collect()
    };
    assert_eq!(known(nas.records().await), [kept(1), kept(2), kept(3)]);

    // The second one was removed and a new one added at the end.
    let job = nas.opens().await;
    let told = nas.known(&job).await;
    for n in 1..=3 {
        let one = &told["slides"][n - 1];
        assert_eq!(
            (&one["source_path"], &one["width"], &one["state"]),
            (&json!(path(n)), &json!(8), &json!("retained"))
        );
    }
    // The app of before is not told what it does not know.
    assert!(
        nas.resume(&job, CODE).await["slides"][0]
            .get("width")
            .is_none()
    );
    nas.take(&job, slide(4, &path(4), &photos[3]), &photos[3], Human)
        .await;
    assert_eq!(nas.expected().await, Some(4));
    // Whoever does not tell of the removed one saw another post than the records.
    assert_eq!(
        nas.seal(&job, &[1, 3, 4], &[]).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        nas.seal(&job, &[1, 2, 3], &[]).await.0,
        StatusCode::CONFLICT
    );
    let (status, sealed) = nas.seal(&job, &[1, 3, 4], &[2]).await;
    assert_eq!(
        (status, &sealed["expected_assets"]),
        (StatusCode::OK, &json!(4))
    );
    nas.end(&job).await;
    let mut gone = kept(2);
    gone.3 = true;
    assert_eq!(
        known(nas.records().await),
        [kept(1), gone, kept(3), kept(4)]
    );
    for photo in &photos[..4] {
        assert_eq!(nas.h.copies(photo), 1);
    }

    // The page offers the first one wider. The narrower file stays where it is.
    let wider = wide_png(12, [90, 0, 0, 255]);
    let job = nas.opens().await;
    assert!(
        nas.take(&job, slide(1, &path(1), &wider), &wider, Human)
            .await
            .uploaded
    );
    // It is not told again as one to take wider.
    let one = &nas.known(&job).await["slides"][0];
    assert_eq!(
        (&one["state"], one.get("width")),
        (&json!("retained"), None)
    );
    // The removed one is back.
    assert_eq!(nas.seal(&job, &[1, 2, 3, 4], &[]).await.0, StatusCode::OK);
    nas.end(&job).await;
    let mut first = kept(1);
    first.2 = Some(12);
    assert_eq!(
        known(nas.records().await),
        [first.clone(), kept(2), kept(3), kept(4)]
    );
    assert_eq!((nas.h.copies(&wider), nas.h.copies(&photos[0])), (1, 1));

    // A narrower one never takes the place of a wider one, and nothing that the owner brought
    // is replaced.
    sqlx::query("UPDATE library.photos SET added_via='owner' WHERE id=(SELECT s.file_id FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1 AND s.slide_index=3)")
        .bind(CODE)
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let job = nas.opens().await;
    let told = nas.known(&job).await;
    assert_eq!(told["slides"][0]["width"], 12);
    assert!(told["slides"][2].get("width").is_none());
    let (narrower, other) = (wide_png(5, [90, 0, 0, 255]), wide_png(12, [90, 2, 0, 255]));
    nas.take(&job, slide(1, &path(1), &narrower), &narrower, Human)
        .await;
    nas.take(&job, slide(3, &path(3), &other), &other, Human)
        .await;
    assert_eq!(nas.seal(&job, &[1, 2, 3, 4], &[]).await.0, StatusCode::OK);
    nas.end(&job).await;
    assert_eq!(
        known(nas.records().await),
        [first, kept(2), kept(3), kept(4)]
    );
}

/// A job found the post whole and had nothing to bring. Before it went on, the owner removed a
/// photo from the NAS. The job does not open the post for it, however many there are. The next
/// one does, within its number and after the new posts, and brings no other photo twice.
pub(super) async fn a_photo_lost_while_the_job_waited(nas: &mut Nas) {
    let all = [1, 2, 3, 4];
    let job = nas.opens().await;
    assert_eq!(nas.seal(&job, &all, &[]).await.0, StatusCode::OK);
    assert_eq!(nas.known(&job).await["terminal_for_job"], true);
    let place = nas.place_of_the_last().await;
    let photo = std::fs::read(nas.h.file(&place)).unwrap();
    std::fs::remove_file(nas.h.file(&place)).unwrap();

    let job = nas.goes_on(&job).await;
    nas.h.discover(&nas.client, &job.claim, &[CODE]).await;
    let states = |told: &Value| [0, 1, 2, 3].map(|n| told["slides"][n]["state"].clone());
    let bring = async |nas: &mut Nas, job: &Job| {
        nas.h.inspect(&nas.client, &job.claim, CODE).await;
        let again = slide(4, "/v/t51/4_n.jpg", &photo);
        assert!(nas.take(job, again, &photo, Human).await.uploaded);
        assert_eq!(nas.seal(job, &all, &[]).await.0, StatusCode::OK);
        let told = nas.known(job).await;
        assert_eq!(told["terminal_for_job"], true);
        assert_eq!(states(&told), ["retained"; 4]);
    };
    let told = nas.known(&job).await;
    assert_eq!(told["terminal_for_job"], true);
    assert_eq!(states(&told), ["retained"; 4]);
    for code in nas.work(&job).await {
        if code != CODE {
            nas.skip(&job, &code, "download", "download_failed").await;
        }
    }
    nas.end(&job).await;
    assert_eq!(nas.listed(CODE).await["next"], json!("next_run"));

    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["NEWER"]).await;
    let work = nas.work(&job).await;
    assert_eq!(work.first().unwrap(), "NEWER");
    assert!(work.iter().any(|code| code == CODE), "{work:?}");
    let newer = wide_png(8, [90, 77, 0, 255]);
    assert!(nas.download(&job, "NEWER", &newer, Human).await.uploaded);
    for code in &work[1..] {
        if code != CODE {
            nas.skip(&job, code, "download", "download_failed").await;
        }
    }
    let told = nas.known(&job).await;
    assert_eq!(told["terminal_for_job"], false);
    assert_eq!(
        states(&told),
        ["retained", "retained", "retained", "redeclare"]
    );
    bring(nas, &job).await;

    // The NAS loses it once more before this job ends. No later job would come for it by itself.
    std::fs::remove_file(nas.h.file(&nas.place_of_the_last().await)).unwrap();
    let job = nas.goes_on(&job).await;
    nas.h.discover(&nas.client, &job.claim, &["NEWER"]).await;
    assert_eq!(nas.known(&job).await["slides"][3]["state"], "redeclare");
    bring(nas, &job).await;
    nas.end(&job).await;
    assert_eq!(nas.h.copies(&photo), 1);
}

/// A photo that the app of before stored twice, because the numbers had moved: the record of a
/// slide that its owner had removed got the photo of its neighbour. The owner of the archive threw
/// that file away. The post is opened once for it, and then never by itself again.
pub(super) async fn a_photo_stored_twice_stays_thrown_away(nas: &mut Nas) {
    sqlx::query("UPDATE library.post_photos s SET source_path=n.source_path FROM library.post_photos n,library.posts o WHERE o.shortcode=$1 AND s.post_id=o.id AND n.post_id=o.id AND s.slide_index=2 AND n.slide_index=3")
        .bind(CODE)
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let thrown: String = sqlx::query_scalar("UPDATE library.photo_locations l SET state='trashed' FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1 AND s.slide_index=2 AND l.file_id=s.file_id RETURNING l.relative_path")
        .bind(CODE)
        .fetch_one(&nas.h.pool)
        .await
        .unwrap();
    std::fs::remove_file(nas.h.file(&thrown)).unwrap();
    let before = nas.library().await;
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    let mut work = nas.work(&job).await;
    assert!(work.iter().any(|code| code == CODE), "{work:?}");
    work.retain(|code| code != CODE);
    for code in &work {
        nas.skip(&job, code, "download", "download_failed").await;
    }
    nas.h.inspect(&nas.client, &job.claim, CODE).await;
    // The app chooses the record that has the photo, of two of the same name.
    let told = nas.known(&job).await;
    let (thrown, kept) = (&told["slides"][1], &told["slides"][2]);
    assert_eq!(thrown["source_path"], kept["source_path"]);
    assert_eq!(
        (&thrown["state"], &kept["state"]),
        (&json!("redeclare"), &json!("retained"))
    );
    assert_eq!(nas.seal(&job, &[1, 3, 4], &[2]).await.0, StatusCode::OK);
    nas.end(&job).await;
    assert_eq!(nas.library().await, before);
    let post = nas.listed(CODE).await;
    assert_eq!(
        (&post["next"], &post["reason"]),
        (&json!("on_request"), &json!("nothing_more"))
    );
    for _ in 0..2 {
        let opened = nas.in_vain().await;
        assert!(!opened.iter().any(|code| code == CODE), "{opened:?}");
    }
}

/// Photos that the app of before took too small. Only the owner's command opens their posts
/// again, and once a run took what there was the posts are left alone.
pub(super) async fn small_photos_are_taken_larger(nas: &mut Nas) {
    let small: Vec<_> = (0..6).map(|n| wide_png(6, [91, n, 0, 255])).collect();
    let large: Vec<_> = (0..6).map(|n| wide_png(14, [91, n, 0, 255])).collect();
    let codes = ["SMALL0", "SMALL1", "SMALL2", "SMALL3", "SMALL4", "SMALL5"];
    let path = |n: usize| format!("/v/t51/9{n}_n.jpg");
    let other = wide_png(12, [91, 9, 0, 255]);
    let mut posts: Vec<(&str, &[u8])> = vec![("STAYS", &other)];
    posts.extend(codes.into_iter().zip(small.iter().map(Vec::as_slice)));
    nas.collect(&posts).await;
    let set = async |sql: &'static str, code: &str| {
        let done = sqlx::query(sql).bind(code).execute(&nas.h.pool).await;
        assert_eq!(done.unwrap().rows_affected(), 1, "{code}");
    };
    // One was brought by the owner, one edited, one collected long ago, and one is wide.
    for (sql, code) in [
        (
            "UPDATE library.photos SET added_via='owner' WHERE id=(SELECT s.file_id FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1)",
            "SMALL2",
        ),
        (
            "INSERT INTO library.photo_links(file_id,related_file_id,reason,created_at) SELECT (SELECT max(id) FROM library.photos WHERE id<>s.file_id),s.file_id,'edited',clock_timestamp() FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1",
            "SMALL3",
        ),
        (
            "UPDATE library.photos SET added_at=added_at-interval '60 days' WHERE id=(SELECT s.file_id FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1)",
            "SMALL4",
        ),
        (
            "UPDATE library.photos SET pixel_width=1440 WHERE id=(SELECT s.file_id FROM library.post_photos s JOIN library.posts o ON o.id=s.post_id WHERE o.shortcode=$1)",
            "SMALL5",
        ),
    ] {
        set(sql, code).await;
    }
    for code in codes {
        assert_eq!(nas.listed(code).await, Value::Null);
    }
    assert!(
        nas.in_vain().await.is_empty(),
        "nothing is opened by itself"
    );

    let yesterday = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    let larger =
        |posts: Value| json!({"posts":posts,"larger":{"narrower_than":7,"since":yesterday}});
    for code in &codes[2..] {
        assert_eq!(
            nas.ask_for(larger(json!([code]))).await,
            StatusCode::CONFLICT,
            "{code}"
        );
    }
    let mut before: Vec<_> = nas.library().await.into_iter().collect();
    assert_eq!(nas.ask_for(larger(json!([]))).await, StatusCode::OK);
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    let mut work = nas.work(&job).await;
    work.sort();
    assert_eq!(work, ["SMALL0", "SMALL1"]);
    for code in &work {
        let post = nas.listed(code).await;
        assert_eq!(
            (&post["next"], &post["missing_photos"]),
            (&json!("next_run"), &json!(1))
        );
        // The app takes a photo only when the page has it wider than this.
        nas.h.inspect(&nas.client, &job.claim, code).await;
        let ask = json!({"post_skips":true,"identities":true});
        let told = nas.call(&job, &format!("posts/{code}/resume"), ask).await;
        assert_eq!(told["terminal_for_job"], false, "{told}");
        let one = &told["slides"][0];
        assert_eq!(
            (&one["state"], &one["width"]),
            (&json!("retained"), &json!(6))
        );
    }
    // The page has the first one wider, and the second one as it is.
    let mut slide = Harness::descriptor("SMALL0", &large[0]);
    slide["source_path"] = json!(path(0));
    assert!(nas.take(&job, slide, &large[0], Human).await.uploaded);
    for code in &work {
        let mut request = lease(&job.claim);
        request["slides"] =
            json!([{"kind":"photo","slide_index":1,"stable_key":format!("{code}:1")}]);
        let id = job.claim["job_id"].as_str().unwrap();
        let path = format!("/api/v1/jobs/{id}/posts/{code}/seal");
        let token = Some(nas.client.token.as_str());
        let reply = nas
            .h
            .api("POST", &path, token, Some(Uuid::new_v4()), Some(request));
        reply.await.expect(StatusCode::OK);
    }
    nas.end(&job).await;
    // The small file stays, and one came.
    assert_eq!((nas.h.copies(&small[0]), nas.h.copies(&large[0])), (1, 1));
    let after = nas.library().await;
    before.retain(|place| !after.contains(place));
    assert_eq!(before, []);
    let shown: Option<i32> =
        sqlx::query_scalar("SELECT pixel_width FROM library.photos WHERE id=$1")
            .bind(nas.h.photo("SMALL0").await)
            .fetch_one(&nas.h.pool)
            .await
            .unwrap();
    assert_eq!(shown, Some(14));
    for code in codes {
        assert_eq!(nas.listed(code).await, Value::Null, "{code}");
    }
    // Nothing is left to ask for, unless the owner names the post.
    assert_eq!(nas.ask_for(larger(json!([]))).await, StatusCode::CONFLICT);
    assert_eq!(nas.ask_for(larger(json!(["SMALL1"]))).await, StatusCode::OK);
    assert_eq!(nas.in_vain().await, ["SMALL1"]);
    assert_eq!(nas.listed("SMALL1").await["tries"], json!(1));
}

/// What the watch over the server knows of the time that a photo takes.
pub(super) async fn a_slow_archive_is_seen(nas: &mut Nas) {
    let photos: Vec<_> = (0..5).map(|n| wide_png(8, [92, n, 0, 255])).collect();
    let codes = ["SLOW0", "SLOW1", "SLOW2", "SLOW3", "SLOW4"];
    let photos = photos.iter().map(Vec::as_slice);
    let posts: Vec<_> = codes.into_iter().zip(photos).collect();
    nas.collect(&posts).await;
    let progress = ProgressRepository::new(nas.h.pool.clone());
    let (count, took) = progress.storing().await.unwrap();
    assert!(
        count >= 5 && took < Duration::from_secs(5),
        "{count} {took:?}"
    );
    let change = async |sql: &'static str| {
        sqlx::query(sql).execute(&nas.h.pool).await.unwrap();
    };
    change("UPDATE library.processing_tasks SET started_at=started_at-interval '20 seconds' WHERE kind='publish'").await;
    let (same, took) = progress.storing().await.unwrap();
    assert!(same == count && took >= Duration::from_secs(20), "{took:?}");
    // One that began again, because the archive was away, was not slow.
    change("UPDATE library.processing_tasks SET fence_generation=2 WHERE kind='publish'").await;
    assert_eq!(progress.storing().await.unwrap(), (0, Duration::ZERO));
}

/// A run ended while it brought new photos, each at another step before its first byte. Then
/// their owner removed them from the post: nobody can bring them any more, and the job ends.
pub(super) async fn a_photo_left_its_post_before_it_came(nas: &mut Nas) {
    let known = nas.records().await;
    let there: Vec<i64> = known
        .iter()
        .filter(|row| !row.3)
        .map(|row| row.0.into())
        .collect();
    let mut gone: Vec<i64> = known
        .iter()
        .filter(|row| row.3)
        .map(|row| row.0.into())
        .collect();
    let new = known.len() + 1..known.len() + 4;
    let job = nas.opens().await;
    let (h, client) = (&nas.h, &nas.client);
    for (step, n) in new.clone().enumerate() {
        let photo = wide_png(8, [40, n as u8, 0, 255]);
        let one = slide(n, &format!("/v/t51/new{n}_n.jpg"), &photo);
        if step == 0 {
            h.declare_descriptor(client, &job.claim, &one, &photo).await;
            continue;
        }
        let (receipt, descriptor, report) = h
            .analyze_descriptor(client, &job.claim, one, &photo, Human)
            .await;
        h.drain(&mut nas.worker).await;
        if step == 2 {
            let slide = Started {
                claim: job.claim.clone(),
                receipt,
                descriptor,
                report: report.report_id,
                payload: photo,
            };
            let upload = h.announce(client, &slide, Uuid::new_v4()).await;
            assert_eq!(upload["disposition"], "upload_required");
        }
    }
    let job = nas.goes_on(&job).await;
    nas.h.discover(&nas.client, &job.claim, &[CODE]).await;
    let told = nas.known(&job).await;
    for n in new.clone() {
        assert_eq!(told["slides"][n - 1]["state"], "redeclare");
    }
    for other in nas.work(&job).await {
        if other != CODE {
            nas.skip(&job, &other, "download", "download_failed").await;
        }
    }
    nas.h.inspect(&nas.client, &job.claim, CODE).await;
    gone.extend(new.map(|n| n as i64));
    let (status, sealed) = nas.seal(&job, &there, &gone).await;
    assert_eq!(status, StatusCode::OK, "{sealed}");
    nas.end(&job).await;
    nas.h
        .keeps_its_promises("after photos left their post")
        .await;
}
