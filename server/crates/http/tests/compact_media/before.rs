//! Before a collection the profile's folder and the database are compared, and finished
//! posts with a missing photo are opened again: real requests, a real worker and real files.
use super::{
    arrivals::{Ended, Started},
    support::{Client, Harness, lease, png},
};
use axum::http::StatusCode;
use muselens_core::control::{NewProfile, Profiles};
use muselens_core::media::AnalysisDecision::{self, Human, NoHuman};
use muselens_media::{checks::Checks, worker::ArchiveWorker};
use muselens_postgres::jobs::JobRepository;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs::Permissions, os::unix::fs::PermissionsExt, time::Duration};
use uuid::Uuid;

const PROFILE: &str = "download_fixture";
const PUBLISHED: &str = "2026-10-01T00:00:00Z";

struct Nas {
    h: Harness,
    client: Client,
    worker: ArchiveWorker,
    checks: Checks,
    worker_id: Uuid,
}
/// A job that was handed out, with the last report of its check.
struct Job {
    claim: Value,
    report: Value,
}
impl Nas {
    async fn new() -> Self {
        let h = Harness::with_jobs(JobRepository::with_archive_check).await;
        let mut client = h.downloader().await;
        for (name, versions) in [
            ("claim_readiness_contracts", json!([1])),
            ("post_skip_contracts", json!([1, 2])),
        ] {
            client.capabilities[name] = versions;
        }
        let mut worker = h.worker().with_moves(h.archive());
        worker.start().await.unwrap();
        let worker_id = sqlx::query_scalar(
            "SELECT id FROM library.clients WHERE kind='worker' ORDER BY created_at DESC LIMIT 1",
        )
        .fetch_one(&h.pool)
        .await
        .unwrap();
        let checks = Checks::new(h.pool.clone(), h.archive()).settled_for(Duration::ZERO);
        Self {
            h,
            client,
            worker,
            checks,
            worker_id,
        }
    }
    async fn ask(&self, campaign: Uuid) -> Result<Value, String> {
        self.claim(json!({"campaign_id":campaign,"profile_username":PROFILE,"capabilities":self.client.capabilities})).await
    }
    async fn claim(&self, request: Value) -> Result<Value, String> {
        let path = "/api/v1/jobs/claim";
        let key = Some(Uuid::new_v4());
        let token = Some(self.client.token.as_str());
        let reply = self.h.api("POST", path, token, key, Some(request)).await;
        if reply.status == StatusCode::OK {
            return Ok(reply.json());
        }
        assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.json());
        Err(reply.json()["code"].as_str().unwrap().into())
    }
    /// Asks for a job. It is handed out only after the check.
    async fn begin(&self) -> Job {
        let campaign = Uuid::new_v4();
        for _ in 0..2 {
            assert_eq!(self.ask(campaign).await.unwrap_err(), "claim_processing");
        }
        assert!(self.checks.run(self.worker_id).await.unwrap());
        assert!(!self.checks.run(self.worker_id).await.unwrap());
        let claim = self.ask(campaign).await.expect("The check ended");
        let report: Option<Value> = sqlx::query_scalar(
            "SELECT result FROM library.processing_tasks WHERE kind='archive_scan' AND job_id=$1::text::uuid AND state='done'",
        )
        .bind(claim["job_id"].as_str())
        .fetch_one(&self.h.pool)
        .await
        .unwrap();
        Job {
            claim,
            report: report.unwrap(),
        }
    }
    async fn call(&self, job: &Job, path: &str, body: Value) -> Value {
        let mut request = lease(&job.claim);
        for (key, value) in body.as_object().unwrap() {
            request[key] = value.clone();
        }
        let path = format!(
            "/api/v1/jobs/{}/{path}",
            job.claim["job_id"].as_str().unwrap()
        );
        let token = Some(self.client.token.as_str());
        let reply = self
            .h
            .api("POST", &path, token, Some(Uuid::new_v4()), Some(request))
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    async fn worklist(&self, job: &Job) -> Value {
        let mut request = lease(&job.claim);
        request["post_skips"] = json!(true);
        let id = job.claim["job_id"].as_str().unwrap();
        let path = format!("/api/v1/jobs/{id}/worklist");
        let token = Some(self.client.token.as_str());
        let reply = self.h.api("POST", &path, token, None, Some(request)).await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    /// What the app opens, in its order. It reached the end of the grid, so it goes through
    /// the positions downwards.
    async fn work(&self, job: &Job) -> Vec<String> {
        let mut posts = self.worklist(job).await["posts"]
            .as_array()
            .unwrap()
            .clone();
        posts.retain(|post| post["acquisition_skipped"] != true);
        posts.sort_by_key(|post| {
            let number = |name: &str| post[name].as_i64().unwrap();
            std::cmp::Reverse((number("discovery_position"), number("post_id")))
        });
        let codes = posts.iter().map(|post| post["shortcode"].as_str().unwrap());
        codes.map(str::to_owned).collect()
    }
    async fn resume(&self, job: &Job, code: &str) -> Value {
        let path = format!("posts/{code}/resume");
        self.call(job, &path, json!({"post_skips":true})).await
    }
    async fn download(
        &mut self,
        job: &Job,
        code: &str,
        photo: &[u8],
        decision: AnalysisDecision,
    ) -> Ended {
        let (h, client) = (&self.h, &self.client);
        h.inspect(client, &job.claim, code).await;
        let (receipt, descriptor, report) =
            h.analyze(client, &job.claim, code, photo, decision).await;
        h.drain(&mut self.worker).await;
        let slide = Started {
            claim: job.claim.clone(),
            receipt,
            descriptor,
            report: report.report_id,
            payload: photo.to_vec(),
        };
        let ended = h.send(client, &slide).await;
        h.drain(&mut self.worker).await;
        ended
    }
    async fn end(&mut self, job: &Job) {
        self.h.complete(&self.client, &job.claim).await;
        self.h.drain(&mut self.worker).await;
        let end = self.h.terminal(&self.client, &job.claim).await;
        assert_eq!(end["state"], "succeeded", "{end}");
    }
    /// A run that sees these posts and downloads what is new. Returns what it opened.
    async fn collect(&mut self, posts: &[(&str, &[u8])]) -> (Job, Vec<String>) {
        let job = self.begin().await;
        let codes: Vec<&str> = posts.iter().map(|(code, _)| *code).collect();
        self.h.discover(&self.client, &job.claim, &codes).await;
        let work = self.work(&job).await;
        for code in &work {
            let photo = posts.iter().find(|(known, _)| known == code).unwrap().1;
            self.download(&job, code, photo, Human).await;
        }
        self.end(&job).await;
        (job, work)
    }
    async fn path_of(&self, code: &str) -> String {
        self.h.places(self.h.photo(code).await).await[0].0.clone()
    }
    /// Every place, to compare the whole library before and after.
    async fn library(&self) -> BTreeSet<(i64, i64, String, String)> {
        let rows: Vec<_> = sqlx::query_as(
            "SELECT id,file_id,relative_path,state||coalesce(absent_at::text,'') FROM library.photo_locations WHERE state<>'filtered'",
        )
        .fetch_all(&self.h.pool)
        .await
        .unwrap();
        rows.into_iter().collect()
    }
    async fn state(&self, path: &str) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT state FROM library.photo_locations WHERE relative_path=$1 ORDER BY id",
        )
        .bind(path)
        .fetch_all(&self.h.pool)
        .await
        .unwrap()
    }
    /// A finished post of this profile whose photo was missing before.
    async fn missing_post(&self, code: &str, number: u8) -> Vec<u8> {
        let photo = png([200, 0, number, 255]);
        let bytes = muselens_media::bytes::hash_bytes(&photo).unwrap();
        sqlx::query(
            "WITH photo AS (INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at)
              VALUES($1,$2,$3,$4,'complete_triple_hash','x','x') RETURNING id),
             place AS (INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at)
              SELECT id,'compact_fixture','Photos',$5||'.png','missing','x','x','x' FROM photo),
             post AS (INSERT INTO library.posts(profile_id,shortcode,canonical_url,published_at_utc,publication_calendar_date,publication_timezone,discovery_order,source,status,carousel_complete,expected_assets,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
              SELECT id,$5,'https://www.instagram.com/p/'||$5||'/',$6,'2026-10-01','Asia/Seoul',1,'scan','complete',true,1,false,0,'x','x','x' FROM library.profiles WHERE username=$7 RETURNING id)
             INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,attempts,discovered_at,updated_at)
             SELECT post.id,1,$5||':1','photo','saved',false,photo.id,1,'x','x' FROM post,photo",
        )
        .bind(i64::try_from(bytes.byte_size).unwrap())
        .bind(bytes.sha256)
        .bind(bytes.sha512)
        .bind(bytes.blake3)
        .bind(code)
        .bind(PUBLISHED)
        .bind(PROFILE)
        .execute(&self.h.pool)
        .await
        .unwrap();
        photo
    }
}

/// Skipped posts: what the owner sees and asks, and what the runs open.
impl Nas {
    async fn skip(&self, job: &Job, code: &str, stage: &str, reason: &str) {
        let skip = json!({"stage":stage,"reason":reason,"attempts":1});
        self.call(job, &format!("posts/{code}/skip"), skip).await;
    }
    async fn profile_id(&self) -> i64 {
        sqlx::query_scalar("SELECT id FROM library.profiles WHERE username=$1")
            .bind(PROFILE)
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }
    /// The post in the owner's list. Null when it is not there.
    async fn listed(&self, code: &str) -> Value {
        let path = format!("/api/v1/profiles/{}/skipped", self.profile_id().await);
        let token = Some(self.client.token.as_str());
        let reply = self.h.api("GET", &path, token, None, None).await;
        reply.expect(StatusCode::OK);
        let page = reply.json();
        let posts = page["posts"].as_array().unwrap();
        assert_eq!(page["total"], posts.len(), "{page}");
        let mut found = posts.iter().filter(|post| post["post"] == code);
        found.next().cloned().unwrap_or_default()
    }
    async fn retry(&self, codes: &[&str]) -> StatusCode {
        let id = self.profile_id().await;
        let path = format!("/api/v1/profiles/{id}/skipped/retry");
        let body = json!({"request_id":Uuid::new_v4(),"posts":codes});
        let token = Some(self.client.token.as_str());
        let reply = self.h.api("POST", &path, token, None, Some(body)).await;
        reply.status
    }
    async fn month_passes(&self) {
        sqlx::query("UPDATE library.job_posts SET deferred_at=deferred_at-interval '31 days'")
            .execute(&self.h.pool)
            .await
            .unwrap();
    }
    /// A run in which every post that it opens fails again.
    async fn in_vain(&mut self) -> Vec<String> {
        let job = self.begin().await;
        self.h.discover(&self.client, &job.claim, &["STAYS"]).await;
        let work = self.work(&job).await;
        for code in &work {
            self.skip(&job, code, "download", "download_failed").await;
        }
        self.end(&job).await;
        work
    }
    async fn cancel(&self, job: &Job) {
        self.call(job, "release", json!({"reason":"fixture"})).await;
        sqlx::query("UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE state='queued'")
            .execute(&self.h.pool)
            .await
            .unwrap();
    }
}

async fn skipped_posts_are_opened_again(nas: &mut Nas) {
    let job = nas.begin().await;
    let posts = ["LOADS", "UNREAD", "CLOSED", "FOREIGN"];
    nas.h.discover(&nas.client, &job.claim, &posts).await;
    nas.skip(&job, "LOADS", "download", "download_failed").await;
    nas.skip(&job, "UNREAD", "analysis", "analysis_failed")
        .await;
    for code in ["CLOSED", "FOREIGN"] {
        nas.skip(&job, code, "navigation", "navigation_failed")
            .await;
    }
    nas.end(&job).await;
    sqlx::query("UPDATE library.job_posts SET defer_stage='membership',defer_reason='membership_unavailable' WHERE post_id=(SELECT id FROM library.posts WHERE shortcode='FOREIGN')")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    for (code, next) in [
        ("LOADS", "next_run"),
        ("UNREAD", "next_run"),
        ("CLOSED", "on_request"),
        ("FOREIGN", "never"),
    ] {
        let post = nas.listed(code).await;
        assert_eq!((&post["next"], &post["tries"]), (&json!(next), &json!(1)));
    }

    // Five tries in a month, whatever the number of jobs that took over the skip.
    for _ in 0..4 {
        let work = nas.in_vain().await;
        assert_eq!(
            work.iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([&"LOADS".into(), &"UNREAD".into()])
        );
    }
    for _ in 0..2 {
        assert!(nas.in_vain().await.is_empty());
    }
    let post = nas.listed("LOADS").await;
    assert_eq!(
        (&post["next"], &post["tries"], &post["reason"]),
        (&json!("later"), &json!(5), &json!("download_failed"))
    );
    assert_eq!(nas.listed("CLOSED").await["tries"], 1);

    // One is there again, the other is given up after ten.
    nas.month_passes().await;
    let photo = png([40, 0, 0, 255]);
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    assert_eq!(nas.work(&job).await.len(), 2);
    nas.download(&job, "UNREAD", &photo, Human).await;
    nas.skip(&job, "LOADS", "download", "download_failed").await;
    nas.end(&job).await;
    assert_eq!(nas.h.copies(&photo), 1);
    assert_eq!(nas.listed("UNREAD").await, Value::Null);
    for _ in 0..4 {
        assert_eq!(nas.in_vain().await, ["LOADS"]);
    }
    nas.month_passes().await;
    assert!(nas.in_vain().await.is_empty());
    let post = nas.listed("LOADS").await;
    assert_eq!(
        (&post["next"], &post["tries"]),
        (&json!("on_request"), &json!(10))
    );

    // Only the owner goes on.
    for wrong in ["FOREIGN", "STAYS", "NOTHING"] {
        assert_eq!(nas.retry(&["LOADS", wrong]).await, StatusCode::CONFLICT);
    }
    assert!(nas.in_vain().await.is_empty());
    assert_eq!(nas.retry(&["LOADS", "CLOSED"]).await, StatusCode::OK);
    for code in ["LOADS", "CLOSED"] {
        let post = nas.listed(code).await;
        assert_eq!(
            (&post["next"], &post["tries"]),
            (&json!("next_run"), &json!(0))
        );
    }
    let photos = [png([41, 0, 0, 255]), png([42, 0, 0, 255])];
    let posts: Vec<(&str, &[u8])> = vec![("LOADS", &photos[0]), ("CLOSED", &photos[1])];
    let (_, work) = nas.collect(&posts).await;
    assert_eq!(work.len(), 2, "{work:?}");
    for code in ["LOADS", "CLOSED"] {
        assert_eq!(nas.listed(code).await, Value::Null);
    }
    // Without names: all that may be opened, which are none now.
    assert_eq!(nas.retry(&[]).await, StatusCode::OK);
    assert!(nas.in_vain().await.is_empty());
}

/// What else can become of a post that is opened again.
async fn no_post_is_opened_without_end(nas: &mut Nas) {
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["HANGS"]).await;
    nas.skip(&job, "HANGS", "download", "download_failed").await;
    nas.end(&job).await;

    // Its page was read, and the owner ended the job there.
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    nas.h.inspect(&nas.client, &job.claim, "HANGS").await;
    nas.cancel(&job).await;
    assert_eq!(nas.listed("HANGS").await["tries"], 2);

    // It fails for now. The job goes on without it and ends.
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    assert_eq!(nas.work(&job).await, ["HANGS"]);
    let later = json!({"stage":"navigation","reason":"navigation_failed"});
    nas.call(&job, "posts/HANGS/defer", later).await;
    let reason = json!({"reason":"deferred_acquisition_errors"});
    nas.call(&job, "release", reason).await;
    let campaign = Uuid::parse_str(job.claim["campaign_id"].as_str().unwrap()).unwrap();
    let job = Job {
        claim: nas.ask(campaign).await.unwrap(),
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    assert!(nas.work(&job).await.is_empty());
    nas.end(&job).await;
    let post = nas.listed("HANGS").await;
    assert_eq!(
        (&post["tries"], &post["reason"], &post["next"]),
        (&json!(3), &json!("download_failed"), &json!("next_run"))
    );

    // Outside the dates that the owner chose it waits, and is no try.
    let dates = async |dates: Value| {
        sqlx::query("UPDATE library.profiles SET overrides=$1 WHERE username=$2")
            .bind(dates)
            .bind(PROFILE)
            .execute(&nas.h.pool)
            .await
            .unwrap();
    };
    dates(json!({"selection":{"date_from":"2026-10-02","date_to":"2099-12-31"}})).await;
    assert_eq!(nas.listed("HANGS").await["next"], "outside_dates");
    assert_eq!(nas.retry(&["HANGS"]).await, StatusCode::CONFLICT);
    let job = nas.begin().await;
    assert_eq!(job.report["reopened"], json!([]));
    dates(json!({"selection":{"date_from":"2026-10-01","date_to":"2099-12-31"}})).await;
    nas.cancel(&job).await;
    let post = nas.listed("HANGS").await;
    assert_eq!(
        (&post["tries"], &post["next"]),
        (&json!(3), &json!("next_run"))
    );
    dates(json!({})).await;
    let photo = png([46, 0, 0, 255]);
    let (_, work) = nas.collect(&[("HANGS", &photo)]).await;
    assert_eq!(work, ["HANGS"]);
}

/// A finished post lost its photo, and the download fails once.
async fn a_missing_photo_is_tried_again(nas: &mut Nas) {
    let photo = png([43, 0, 0, 255]);
    let posts: Vec<(&str, &[u8])> = vec![("LOST", &photo)];
    nas.collect(&posts).await;
    std::fs::remove_file(nas.h.file(&nas.path_of("LOST").await)).unwrap();
    assert_eq!(nas.in_vain().await, ["LOST"]);
    let post = nas.listed("LOST").await;
    assert_eq!(
        (&post["next"], &post["missing_photos"], &post["reason"]),
        (&json!("next_run"), &json!(1), &json!("download_failed"))
    );
    let (_, work) = nas.collect(&posts).await;
    assert_eq!(work, ["LOST"]);
    assert_eq!(nas.h.copies(&photo), 1);
}

/// A job ended without success after it took a post. Nobody opens that post again.
async fn a_taken_post_is_finished(nas: &mut Nas) {
    let photos = [png([44, 0, 0, 255]), png([45, 0, 0, 255])];
    let posts: Vec<(&str, &[u8])> = vec![("TAKEN", &photos[0]), ("LEFT", &photos[1])];
    let job = nas.begin().await;
    nas.h
        .discover(&nas.client, &job.claim, &["TAKEN", "LEFT"])
        .await;
    nas.download(&job, "TAKEN", &photos[0], Human).await;
    nas.cancel(&job).await;

    let job = nas.begin().await;
    assert_eq!(job.report["finished"], 1);
    // As it was before the check did this: the job that waits has the post to open.
    sqlx::query("UPDATE library.posts SET status='discovered' WHERE shortcode='TAKEN'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    assert_eq!(nas.work(&job).await.len(), 2);
    nas.call(&job, "release", json!({"reason":"fixture"})).await;
    sqlx::query("UPDATE library.processing_tasks SET finished_at=finished_at-interval '11 minutes' WHERE kind='archive_scan'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let campaign = Uuid::parse_str(job.claim["campaign_id"].as_str().unwrap()).unwrap();
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    assert!(nas.checks.run(nas.worker_id).await.unwrap());
    let job = Job {
        claim: nas.ask(campaign).await.unwrap(),
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    assert_eq!(nas.work(&job).await, ["LEFT"]);
    nas.download(&job, "LEFT", &photos[1], Human).await;
    nas.end(&job).await;
    let (_, work) = nas.collect(&posts).await;
    assert!(work.is_empty(), "{work:?}");

    // An operator corrected the kind of a slide, so that a job reads the post again.
    for change in [
        "UPDATE library.posts SET status='discovered' WHERE shortcode='TAKEN'",
        "INSERT INTO library.events(event_type,source_key,occurred_at,actor,detail)
         SELECT 'audit','[\"kind\"]',clock_timestamp(),'fixture',jsonb_build_object('id',900000,'actor_type','operator',
          'action','post.carousel.kind.correct','target_type','post','target_id',id::text,'detail','{}'::jsonb)
         FROM library.posts WHERE shortcode='TAKEN'",
    ] {
        sqlx::query(change).execute(&nas.h.pool).await.unwrap();
    }
    let job = nas.begin().await;
    assert_eq!(job.report["finished"], 0);
    nas.cancel(&job).await;
    sqlx::query("UPDATE library.posts SET status='complete' WHERE shortcode='TAKEN'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
}

async fn the_folder_and_the_database_agree(nas: &mut Nas) {
    let photo = |number: u8| png([number, 0, 0, 255]);
    let (stays, renamed, moved, deleted) = (photo(1), photo(2), photo(3), photo(4));
    let replaced = photo(5);
    let posts: Vec<(&str, &[u8])> = vec![
        ("STAYS", &stays),
        ("RENAMED", &renamed),
        ("MOVED", &moved),
        ("DELETED", &deleted),
        ("REPLACED", &replaced),
    ];
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["files"], 0);
    assert_eq!(work.len(), 5);

    // Nothing changed, so nothing is read and nothing opened.
    let before = nas.library().await;
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(
        (&job.report["files"], &job.report["read"]),
        (&json!(5), &json!(0))
    );
    assert_eq!(job.report["searched"], Value::Null);
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(nas.library().await, before);

    // Everything at once, as the owner does it by hand.
    let h = &nas.h;
    let path = async |code: &str| nas.path_of(code).await;
    std::fs::rename(h.file(&path("RENAMED").await), h.file("Photos/my name.png")).unwrap();
    std::fs::create_dir_all(h.file("Friends/2026")).unwrap();
    std::fs::rename(
        h.file(&path("MOVED").await),
        h.file("Friends/2026/moved.png"),
    )
    .unwrap();
    let gone = path("DELETED").await;
    std::fs::remove_file(h.file(&gone)).unwrap();
    let edited = photo(6);
    let place = path("REPLACED").await;
    std::fs::write(h.file(&place), &edited).unwrap();
    let added = photo(7);
    h.write("Photos/사진 한 장.png", &added);
    let (job, work) = nas.collect(&posts).await;
    let report = &job.report;
    for (what, number) in [("moved", 2), ("missing", 1), ("edited", 1), ("added", 1)] {
        assert_eq!(report[what], number, "{what}: {report}");
    }
    // Only the photo that is nowhere came again, once.
    assert_eq!(work, ["DELETED"]);
    let h = &nas.h;
    h.holds(&gone, &deleted);
    assert_eq!(nas.path_of("RENAMED").await, "Photos/my name.png");
    assert_eq!(nas.path_of("MOVED").await, "Friends/2026/moved.png");
    assert_eq!(nas.state("Photos/사진 한 장.png").await, ["retained"]);
    assert_eq!(nas.state(&place).await, ["missing", "retained"]);
    h.holds(&place, &edited);
    for photo in [&stays, &renamed, &moved, &deleted, &added] {
        assert_eq!(h.copies(photo), 1);
    }
    let before = nas.library().await;
    let (_, work) = nas.collect(&posts).await;
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(nas.library().await, before);

    // The whole folder has another name. Nothing is downloaded.
    std::fs::rename(nas.h.file("Photos"), nas.h.file("Photos of her")).unwrap();
    let (job, work) = nas.collect(&posts).await;
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(
        (&job.report["moved"], &job.report["missing"]),
        (&json!(5), &json!(0))
    );
    std::fs::rename(nas.h.file("Photos of her"), nas.h.file("Photos")).unwrap();
    let (job, work) = nas.collect(&posts).await;
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(
        (&job.report["moved"], &job.report["missing"]),
        (&json!(5), &json!(0))
    );
}

/// While the NAS is away or is not the right one.
async fn a_disconnected_nas_changes_nothing(nas: &mut Nas) {
    let before = nas.library().await;
    let root = nas.h.archive_root.clone();
    let away = root.with_extension("away");
    let sentinel = root.join(".instagram-archive-id");
    let marker = std::fs::read(&sentinel).unwrap();
    for case in ["away", "empty", "no sentinel", "unreadable folder"] {
        match case {
            "away" => std::fs::rename(&root, &away).unwrap(),
            "empty" => {
                std::fs::rename(&root, &away).unwrap();
                std::fs::create_dir(&root).unwrap();
            }
            "no sentinel" => std::fs::remove_file(&sentinel).unwrap(),
            _ => {
                std::fs::rename(root.join("Photos"), &away).unwrap();
                std::fs::write(root.join("Photos"), b"x").unwrap();
            }
        }
        let campaign = Uuid::new_v4();
        assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
        assert!(nas.checks.run(nas.worker_id).await.unwrap());
        for _ in 0..2 {
            let refused = nas.ask(campaign).await.unwrap_err();
            assert_eq!(refused, "claim_archive_unavailable", "{case}");
        }
        assert!(!nas.checks.run(nas.worker_id).await.unwrap());
        assert_eq!(nas.library().await, before, "{case}");
        match case {
            "away" => std::fs::rename(&away, &root).unwrap(),
            "empty" => {
                std::fs::remove_dir(&root).unwrap();
                std::fs::rename(&away, &root).unwrap();
            }
            "no sentinel" => std::fs::write(&sentinel, &marker).unwrap(),
            _ => {
                std::fs::remove_file(root.join("Photos")).unwrap();
                std::fs::rename(&away, root.join("Photos")).unwrap();
            }
        }
        // After a while the same request is checked again and gets its job.
        sqlx::query("UPDATE library.processing_tasks SET finished_at=finished_at-interval '31 seconds' WHERE kind='archive_scan' AND state='failed'")
            .execute(&nas.h.pool)
            .await
            .unwrap();
        assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
        assert!(nas.checks.run(nas.worker_id).await.unwrap());
        let claim = nas.ask(campaign).await.unwrap();
        let job = Job {
            claim,
            report: Value::Null,
        };
        nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
        assert!(nas.work(&job).await.is_empty());
        nas.end(&job).await;
        assert_eq!(nas.library().await, before, "{case}");
    }
}

/// The second profile of a run is collected although the folder of the first one is no
/// folder. The first one waits, and is collected once its folder can be read.
async fn one_unreadable_folder_holds_up_no_other_profile(nas: &mut Nas) {
    let profiles = muselens_postgres::profiles::ProfileRepository::new(nas.h.pool.clone());
    for (username, folder) in [
        ("blocked_fixture", "Blocked"),
        ("blocked_too", "Closed too"),
    ] {
        let new = NewProfile {
            username,
            folder,
            enabled: true,
            selection_weight: 1,
        };
        profiles.create_profile(new, "fixture").await.unwrap();
    }
    nas.h.write("Blocked", b"x");
    // The names in this one can be read, but not the files.
    nas.h.write("Closed too/a.png", &png([27, 0, 0, 255]));
    let closed = nas.h.file("Closed too");
    let rights = |mode| std::fs::set_permissions(&closed, Permissions::from_mode(mode)).unwrap();
    rights(0o600);
    let campaign = Uuid::new_v4();
    let run = async || {
        nas.claim(json!({"campaign_id":campaign,"capabilities":nas.client.capabilities}))
            .await
    };
    let check = async || assert!(nas.checks.run(nas.worker_id).await.unwrap());
    assert_eq!(run().await.unwrap_err(), "claim_processing");
    // It comes first.
    sqlx::query("UPDATE library.jobs SET campaign_position=campaign_position+10 WHERE campaign_id=$1 AND profile_id NOT IN(SELECT id FROM library.profiles WHERE username LIKE 'blocked_%')")
        .bind(campaign)
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let mut claim = None;
    for _ in 0..6 {
        match run().await {
            Ok(found) => {
                claim = Some(found);
                break;
            }
            Err(code) => assert_eq!(code, "claim_processing"),
        }
        check().await;
    }
    let claim = claim.expect("The second profile has work");
    assert_eq!(claim["profile"]["username"], PROFILE);
    let job = Job {
        claim,
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    nas.h.complete(&nas.client, &job.claim).await;
    nas.h.drain(&mut nas.worker).await;
    assert_eq!(
        nas.h.terminal(&nas.client, &job.claim).await["state"],
        "succeeded"
    );
    let run = async || {
        nas.claim(json!({"campaign_id":campaign,"capabilities":nas.client.capabilities}))
            .await
    };
    let refused = run().await.unwrap_err();
    assert_eq!(refused, "claim_archive_unavailable");
    std::fs::remove_file(nas.h.file("Blocked")).unwrap();
    rights(0o755);
    std::fs::remove_file(nas.h.file("Closed too/a.png")).unwrap();
    sqlx::query("UPDATE library.processing_tasks SET finished_at=finished_at-interval '31 seconds' WHERE kind='archive_scan' AND state='failed'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    assert_eq!(run().await.unwrap_err(), "claim_processing");
    assert!(nas.checks.run(nas.worker_id).await.unwrap());
    let claim = run().await.unwrap();
    assert_eq!(claim["profile"]["username"], "blocked_fixture");
    let job = Job {
        claim,
        report: Value::Null,
    };
    nas.call(&job, "release", json!({"reason":"fixture"})).await;
    // It is cancelled, and nobody carries out a check that it still waits for.
    for change in [
        "UPDATE library.processing_tasks t SET state='waiting' FROM library.jobs j WHERE j.id=t.job_id AND t.kind='archive_scan' AND j.state='queued'",
        "UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE state='queued'",
        "UPDATE library.profiles SET enabled=false WHERE username LIKE 'blocked_%'",
    ] {
        sqlx::query(change).execute(&nas.h.pool).await.unwrap();
    }
    assert!(!nas.checks.run(nas.worker_id).await.unwrap());
}

async fn a_missing_photo_is_tried_once(nas: &mut Nas) {
    let (nobody, gone) = (png([20, 0, 0, 255]), png([21, 0, 0, 255]));
    let posts: Vec<(&str, &[u8])> = vec![("NOBODY", &nobody), ("GONE", &gone)];
    nas.collect(&posts).await;
    for code in ["NOBODY", "GONE"] {
        std::fs::remove_file(nas.h.file(&nas.path_of(code).await)).unwrap();
    }
    let job = nas.begin().await;
    // They are not in the grid that the app sees.
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    let work = nas.work(&job).await;
    assert_eq!(work.iter().collect::<BTreeSet<_>>().len(), 2, "{work:?}");
    let slide = &nas.resume(&job, "NOBODY").await["slides"][0];
    assert_eq!(slide["state"], "redeclare");
    // The present person check decides, not that it was saved before.
    let ended = nas.download(&job, "NOBODY", &nobody, NoHuman).await;
    assert!(!ended.uploaded);
    let skip = json!({"stage":"navigation","reason":"navigation_failed","attempts":1});
    nas.call(&job, "posts/GONE/skip", skip).await;
    nas.end(&job).await;
    assert_eq!(nas.h.copies(&nobody) + nas.h.copies(&gone), 0);
    for _ in 0..2 {
        let (job, work) = nas.collect(&[]).await;
        assert!(work.is_empty(), "{work:?}");
        assert_eq!(job.report["reopened"], json!([]));
    }
    // The same photo again, by hand. Lost once more, it is tried once more.
    nas.h.write("Photos/back.png", &gone);
    nas.collect(&[]).await;
    assert_eq!(nas.path_of("GONE").await, "Photos/back.png");
    std::fs::remove_file(nas.h.file("Photos/back.png")).unwrap();
    let (_, work) = nas.collect(&posts).await;
    assert_eq!(work, ["GONE"]);
    assert_eq!(nas.h.copies(&gone), 1);
}

async fn photos_that_were_missing_before_come_back(nas: &mut Nas) {
    // One is elsewhere on the NAS, where nobody registered it.
    let elsewhere = nas.missing_post("ELSEWHERE", 100).await;
    nas.h.write("Friends/2025/a friend.png", &elsewhere);
    // One is only in the trash, and nothing is known about the date of its post.
    let trashed = nas.missing_post("TRASHED", 101).await;
    for change in [
        "UPDATE library.photo_locations SET state='trashed' WHERE filename='TRASHED.png'",
        "UPDATE library.posts SET published_at_utc=NULL,publication_calendar_date=NULL,publication_timezone=NULL WHERE shortcode='TRASHED'",
    ] {
        sqlx::query(change).execute(&nas.h.pool).await.unwrap();
    }
    let (job, work) = nas.collect(&[("TRASHED", &trashed)]).await;
    assert_eq!(work, ["TRASHED"]);
    assert_eq!(job.report["searched"], true);
    assert_eq!(nas.path_of("ELSEWHERE").await, "Friends/2025/a friend.png");
    assert_eq!(nas.h.copies(&elsewhere), 1);
    assert_eq!(nas.h.copies(&trashed), 1);
    let (job, work) = nas.collect(&[]).await;
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(job.report["searched"], Value::Null);
}

/// A file that was changed a moment ago may still be written.
async fn unsettled_files_wait(nas: &mut Nas) {
    let photo = png([25, 0, 0, 255]);
    let posts: Vec<(&str, &[u8])> = vec![("SETTLES", &photo)];
    nas.collect(&posts).await;
    let path = nas.path_of("SETTLES").await;
    std::fs::rename(nas.h.file(&path), nas.h.file("Photos/just now.png")).unwrap();
    // This one was missing before.
    let waits = nas.missing_post("WAITS", 102).await;
    nas.h.write("Photos/just now too.png", &waits);
    let quick = nas.checks.clone();
    nas.checks = quick.clone().settled_for(Duration::from_secs(60));
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["later"], 2, "{}", job.report);
    // The new file can be the lost photo, so nothing is missing and nothing downloaded.
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(nas.state(&path).await, ["retained"]);
    nas.checks = quick;
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["moved"], 2);
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(nas.path_of("SETTLES").await, "Photos/just now.png");
    assert_eq!(nas.state("Photos/just now too.png").await, ["retained"]);
}

/// Without enough time for the whole NAS nobody knows that a photo is nowhere.
async fn an_unfinished_search_finds_nothing_missing(nas: &mut Nas) {
    let photo = png([26, 0, 0, 255]);
    let posts: Vec<(&str, &[u8])> = vec![("SEARCHED", &photo)];
    nas.collect(&posts).await;
    let path = nas.path_of("SEARCHED").await;
    std::fs::remove_file(nas.h.file(&path)).unwrap();
    let patient = nas.checks.clone();
    nas.checks = patient.clone().searching_for(Duration::ZERO);
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["searched"], false);
    assert!(work.is_empty(), "{work:?}");
    assert_eq!(nas.state(&path).await, ["retained"]);
    nas.checks = patient;
    // Neither does a folder elsewhere that cannot be read. The collection still starts.
    let closed = nas.h.file("Closed");
    nas.h.write("Closed/unknown.png", &png([28, 0, 0, 255]));
    let rights = |path: &std::path::Path, mode| {
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap()
    };
    // The second one shows its names, but not its files.
    for mode in [0o000, 0o600] {
        rights(&closed, mode);
        if std::fs::metadata(closed.join("unknown.png")).is_err() {
            let (job, work) = nas.collect(&posts).await;
            assert_eq!(job.report["searched"], false);
            assert!(work.is_empty(), "{work:?}");
        } else {
            println!("The superuser reads everything, so a closed folder was not tried");
        }
    }
    rights(&closed, 0o755);
    std::fs::remove_file(closed.join("unknown.png")).unwrap();
    // A photo of this profile is in such a folder. That is not a NAS that went away.
    let friends = nas.h.file("Friends");
    rights(&friends, 0o000);
    if std::fs::read_dir(&friends).is_err() {
        let campaign = Uuid::new_v4();
        assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
        assert!(nas.checks.run(nas.worker_id).await.unwrap());
        let refused = nas.ask(campaign).await.unwrap_err();
        assert_eq!(refused, "claim_archive_unavailable");
        let error: String = sqlx::query_scalar("SELECT error_type FROM library.processing_tasks WHERE kind='archive_scan' ORDER BY created_at DESC LIMIT 1")
            .fetch_one(&nas.h.pool)
            .await
            .unwrap();
        assert_eq!(error, "archive_folder_unreadable");
        sqlx::query("UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE state='queued'")
            .execute(&nas.h.pool)
            .await
            .unwrap();
    }
    rights(&friends, 0o755);
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["missing"], 1);
    assert_eq!(work, ["SEARCHED"]);
    nas.h.holds(&path, &photo);
}

/// The owner started a full pass: what Instagram did not have is tried once more.
async fn a_full_pass_tries_again(nas: &mut Nas) {
    sqlx::query("UPDATE library.job_posts SET created_at=created_at-interval '2 days'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let campaign = Uuid::new_v4();
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    sqlx::query("UPDATE library.jobs SET job_type='scan' WHERE campaign_id=$1")
        .bind(campaign)
        .execute(&nas.h.pool)
        .await
        .unwrap();
    // The check for the other kind of job is not carried out any more.
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    assert!(nas.checks.run(nas.worker_id).await.unwrap());
    let job = Job {
        claim: nas.ask(campaign).await.unwrap(),
        report: Value::Null,
    };
    let scan = json!({
        "scan":{"mode":"full_rescan","pass_number":1,"batch_sequence":1,"final_batch":false,"reached_end":true,
            "coverage_incomplete":false,"reload_id":Uuid::new_v4()},
        "posts":[{"shortcode":"STAYS","canonical_url":"https://www.instagram.com/p/STAYS/","position":1,
            "pin_state":"unpinned","membership_state":"verified"}]});
    nas.call(&job, "discoveries", scan).await;
    let work = nas.work(&job).await;
    assert_eq!(work.len(), 20, "{work:?}");
    let skipped: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT shortcode FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE t.job_state='acquisition_skipped' AND p.shortcode LIKE 'OLD%'",
    )
    .fetch_all(&nas.h.pool)
    .await
    .unwrap();
    assert!(work.iter().any(|code| skipped.contains(code)));
    let slide = &nas.resume(&job, &work[0]).await["slides"][0];
    assert_eq!(slide["state"], "redeclare");
}

/// The owner chose another folder after the check, or asked for a full pass.
async fn a_check_counts_for_what_it_checked(nas: &mut Nas) {
    let campaign = Uuid::new_v4();
    let folder = async |name: &str| {
        sqlx::query("UPDATE library.profiles SET download_folder_name=$1 WHERE username=$2")
            .bind(name)
            .bind(PROFILE)
            .execute(&nas.h.pool)
            .await
            .unwrap();
    };
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    assert!(nas.checks.run(nas.worker_id).await.unwrap());
    folder("Other").await;
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    folder("Photos").await;
    let claim = nas.ask(campaign).await.unwrap();
    let job = Job {
        claim,
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    nas.end(&job).await;
}

/// It fails for now in five jobs that nobody finishes. That is enough for a month.
async fn a_post_that_always_fails_is_left_alone(nas: &mut Nas) {
    nas.missing_post("VAIN", 103).await;
    for _ in 0..5 {
        let job = nas.begin().await;
        nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
        assert_eq!(nas.work(&job).await, ["VAIN"]);
        let later = json!({"stage":"navigation","reason":"navigation_failed"});
        nas.call(&job, "posts/VAIN/defer", later).await;
        nas.call(&job, "release", json!({"reason":"fixture"})).await;
        sqlx::query("UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE state='queued'")
            .execute(&nas.h.pool)
            .await
            .unwrap();
    }
    let (job, work) = nas.collect(&[]).await;
    assert_eq!(job.report["reopened"], json!([]));
    assert!(work.is_empty(), "{work:?}");
}

async fn thousands_of_missing_photos_wait_behind_new_posts(nas: &mut Nas) {
    for number in 0..30 {
        nas.missing_post(&format!("OLD{number:02}"), number).await;
    }
    let new = png([30, 0, 0, 255]);
    let limit = async |limit: Value| {
        sqlx::query("UPDATE library.profiles SET overrides=$1 WHERE username=$2")
            .bind(limit)
            .bind(PROFILE)
            .execute(&nas.h.pool)
            .await
            .unwrap();
    };
    // One new post. Those that are opened again do not use this up.
    limit(json!({"run":{"post_limit":1}})).await;
    let job = nas.begin().await;
    limit(json!({})).await;
    assert_eq!(job.report["reopened"].as_array().unwrap().len(), 20);
    let seen = nas
        .h
        .discover(&nas.client, &job.claim, &["NEW", "OLD29", "STAYS"])
        .await;
    // The app knows this word for a post that it need not scroll for.
    let old = seen["accepted"].as_array().unwrap().iter();
    let old = old.filter(|post| post["shortcode"] == "OLD29");
    let words: Vec<_> = old.map(|post| &post["disposition"]).collect();
    assert_eq!(words, ["known_terminal"]);
    let work = nas.work(&job).await;
    assert_eq!(work[0], "NEW");
    assert_eq!(work.len(), 21, "{work:?}");
    nas.download(&job, "NEW", &new, Human).await;
    for code in &work[1..11] {
        let skip = json!({"stage":"navigation","reason":"navigation_failed","attempts":1});
        nas.call(&job, &format!("posts/{code}/skip"), skip).await;
    }
    // Those that failed for now stay, as every other post.
    for code in &work[11..] {
        let later = json!({"stage":"navigation","reason":"navigation_failed"});
        nas.call(&job, &format!("posts/{code}/defer"), later).await;
    }
    let worklist = nas.worklist(&job).await;
    // An app stops the job when this number, here STAYS, changes during a run.
    assert_eq!(worklist["history_terminal_count"], 1);
    let reason = json!({"reason":"deferred_acquisition_errors"});
    nas.call(&job, "release", reason).await;
    // The same job goes on with them and is not checked again so soon.
    let campaign = Uuid::parse_str(job.claim["campaign_id"].as_str().unwrap()).unwrap();
    let job = Job {
        claim: nas.ask(campaign).await.unwrap(),
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["NEW"]).await;
    let mut next = nas.work(&job).await;
    next.retain(|code| code != "NEW");
    assert_eq!(next, work[11..]);
    // The analysis of this one failed for now, after its photo was declared.
    let (first, rest) = next.split_first().unwrap();
    let number: u8 = first.trim_start_matches("OLD").parse().unwrap();
    let photo = png([200, 0, number, 255]);
    nas.h.inspect(&nas.client, &job.claim, first).await;
    nas.h.declare(&nas.client, &job.claim, first, &photo).await;
    let later = json!({"stage":"analysis","reason":"analysis_failed"});
    nas.call(&job, &format!("posts/{first}/defer"), later).await;
    for code in rest {
        let skip = json!({"stage":"navigation","reason":"navigation_failed","attempts":1});
        nas.call(&job, &format!("posts/{code}/skip"), skip).await;
    }
    let reason = json!({"reason":"deferred_acquisition_errors"});
    nas.call(&job, "release", reason).await;
    let job = Job {
        claim: nas.ask(campaign).await.unwrap(),
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["NEW"]).await;
    nas.download(&job, first, &photo, Human).await;
    nas.end(&job).await;
    assert_eq!(nas.h.copies(&photo), 1);
    // The limit of a day is for all profiles together.
    sqlx::query(
        "INSERT INTO library.job_posts(job_id,post_id,scan_id,discovery_position,discovery_disposition,frontier_member,job_state,carousel_complete,created_at,updated_at,membership_state)
         SELECT j.id,p.id,1,0,'missing_photo',false,'discovered',false,now(),now(),'verified' FROM library.jobs j CROSS JOIN library.posts p
         ON CONFLICT DO NOTHING",
    )
    .execute(&nas.h.pool)
    .await
    .unwrap();
    let (job, work) = nas.collect(&[]).await;
    assert_eq!(job.report["reopened"], json!([]));
    assert!(work.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn the_nas_is_checked_before_a_collection() {
    let mut nas = Nas::new().await;
    the_folder_and_the_database_agree(&mut nas).await;
    a_disconnected_nas_changes_nothing(&mut nas).await;
    one_unreadable_folder_holds_up_no_other_profile(&mut nas).await;
    a_missing_photo_is_tried_once(&mut nas).await;
    photos_that_were_missing_before_come_back(&mut nas).await;
    unsettled_files_wait(&mut nas).await;
    an_unfinished_search_finds_nothing_missing(&mut nas).await;
    a_check_counts_for_what_it_checked(&mut nas).await;
    skipped_posts_are_opened_again(&mut nas).await;
    no_post_is_opened_without_end(&mut nas).await;
    a_missing_photo_is_tried_again(&mut nas).await;
    a_taken_post_is_finished(&mut nas).await;
    a_post_that_always_fails_is_left_alone(&mut nas).await;
    thousands_of_missing_photos_wait_behind_new_posts(&mut nas).await;
    a_full_pass_tries_again(&mut nas).await;
}
