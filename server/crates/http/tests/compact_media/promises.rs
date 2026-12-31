//! The check of the records: what it finds, and that every test of the storage ends with
//! records that keep their promises.
use super::support::{Client, Harness};
use axum::http::StatusCode;
use muselens_core::{
    archive::records_check::RecordsReader as _, contracts::records_check::RecordsCheck,
};
use muselens_postgres::base::{durability, promises::Records};
use serde_json::{Value, json};
use std::sync::Mutex;
use uuid::Uuid;

/// What every test of this program logged.
static SAID: Mutex<Vec<u8>> = Mutex::new(Vec::new());
struct Said;
impl std::io::Write for Said {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        SAID.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// Everything is logged as in the real programs. Only the first test can begin with it.
pub fn listen() {
    let _ = muselens_logs::start_to(
        muselens_logs::Origin::here("muselens-test"),
        "debug",
        Box::new(Said),
        None,
        true,
    );
}

impl Harness {
    async fn records(&self) -> RecordsCheck {
        Records::new(self.pool.clone()).check().await.unwrap()
    }
    pub async fn keeps_its_promises(&self, when: &str) {
        let mut broken = self.records().await.checks;
        broken.retain(|promise| promise.broken > 0);
        assert!(broken.is_empty(), "{when}: {broken:#?}");
        self.said_no_name(when).await;
    }
    /// Nothing that was logged names an account, a post, a file or a folder.
    async fn said_no_name(&self, when: &str) {
        muselens_logs::finish();
        let said = {
            // Every line is read once. The first stays, as a sign that this test hears the log.
            let mut said = SAID.lock().unwrap();
            let first = said
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(0, |end| end + 1);
            let rest = said.split_off(first);
            String::from_utf8([said.as_slice(), &rest].concat()).unwrap()
        };
        assert!(said.contains(r#""event":""#), "nothing was logged");
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM (SELECT username::text AS name FROM library.profiles
              UNION SELECT shortcode::text FROM library.posts
              UNION SELECT filename::text FROM library.photo_locations
              UNION SELECT relative_directory::text FROM library.photo_locations) named
             WHERE length(name)>3",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        for name in names {
            let line = said.lines().find(|line| line.contains(&name));
            assert!(line.is_none(), "{when}: {name} is in {line:?}");
        }
    }
}

/// What an app sends stands in the log of the server, with numbers for the names.
pub async fn the_apps_are_heard(h: &Harness, client: &Client) {
    let (post, profile, username, code): (i64, i64, String, String) = sqlx::query_as(
        "SELECT t.id,u.id,u.username::text,t.shortcode::text FROM library.posts t
          JOIN library.profiles u ON u.id=t.profile_id ORDER BY t.id LIMIT 1",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    let line = |event: &str| {
        json!({"id": Uuid::new_v4(), "timestamp": "2026-12-28T08:40:12.345Z", "level": "info",
            "service": "muselens-engine", "version": "0.00.26", "event": event,
            "message": format!("{username} showed {code}"),
            "fields": {"profile": username, "shortcode": code, "page_request": 4}})
    };
    let send = async |token: Option<&str>, body: Value| {
        h.api("POST", "/api/v1/logs", token, None, Some(body)).await
    };
    let token = Some(client.token.as_str());
    let batch = json!({"lines": [line("app_was_heard"), line("Not a name"), 3], "dropped": 5});
    send(None, batch.clone())
        .await
        .expect(StatusCode::UNAUTHORIZED);
    let taken = send(token, batch).await;
    taken.expect(StatusCode::OK);
    assert_eq!(
        taken.json(),
        json!({"accepted": 1, "refused": 2, "arrives": false})
    );
    muselens_logs::finish();
    let said = String::from_utf8(SAID.lock().unwrap().clone()).unwrap();
    let find = |event: &str| -> Value {
        let line = said.lines().find(|line| line.contains(event)).unwrap();
        serde_json::from_str(line).unwrap()
    };
    let heard = find("app_was_heard");
    assert_eq!(heard["service"], "muselens-engine");
    assert_eq!(heard["computer_id"], json!(client.id));
    assert_eq!(
        (&heard["profile_id"], &heard["post_id"]),
        (&json!(profile), &json!(post))
    );
    assert_eq!(
        heard["message"],
        format!("<profile {profile}> showed <post {post}>")
    );
    let lost = find("app_lines_lost");
    assert_eq!((&lost["lines"], &lost["refused"]), (&json!(5), &json!(2)));
    send(token, json!({"rows": []}))
        .await
        .expect(StatusCode::BAD_REQUEST);
    let large = json!({"lines": ["x".repeat(300 * 1024)]});
    send(token, large)
        .await
        .expect(StatusCode::PAYLOAD_TOO_LARGE);
}

/// The caption program knows the photo alone. In the log its lines and those of the server about
/// the caption have the number of the job that met the photo last.
pub async fn the_caption_belongs_to_the_job(h: &Harness, client: &Client, job: &Value, photo: i64) {
    let line = json!({"id": Uuid::new_v4(), "timestamp": "2026-12-28T08:40:12.345Z", "level": "info",
        "service": "muselens-captions", "version": "0.00.26 개발", "event": "caption_was_written",
        "fields": {"photo": photo}});
    let body = json!({"lines": [line]});
    h.api(
        "POST",
        "/api/v1/logs",
        Some(&client.token),
        None,
        Some(body),
    )
    .await
    .expect(StatusCode::OK);
    muselens_logs::finish();
    let said = String::from_utf8(SAID.lock().unwrap().clone()).unwrap();
    for event in ["caption_was_written", "caption_ended"] {
        let line = said.lines().find(|line| line.contains(event)).unwrap();
        let line: Value = serde_json::from_str(line).unwrap();
        assert_eq!((&line["trace_id"], &line["photo"]), (job, &json!(photo)));
    }
}

/// One line of the job names its photo.
pub fn the_job_leads_to_its_photo(job: &Value, photo: i64) {
    muselens_logs::finish();
    let said = String::from_utf8(SAID.lock().unwrap().clone()).unwrap();
    let photos: Vec<Value> = said
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "photo_kept" && line["trace_id"] == *job)
        .map(|line| line["photo"].clone())
        .collect();
    assert_eq!(photos, [json!(photo)]);
}

/// A database that answers before its disk has the records is told apart.
pub async fn a_database_that_does_not_wait_is_found(h: &Harness) {
    let mut one = h.pool.acquire().await.unwrap();
    assert!(durability::is_safe(&mut *one).await.unwrap());
    for (way, safe) in [("off", false), ("local", true), ("on", true)] {
        let set = format!("SET synchronous_commit={way}");
        sqlx::query(&set).execute(&mut *one).await.unwrap();
        assert_eq!(durability::is_safe(&mut *one).await.unwrap(), safe, "{way}");
    }
}

/// Breaks each promise once and mends it again. One photo was collected for two posts.
pub async fn every_broken_promise_is_found(h: &Harness) {
    let ended = "WHERE kind='publish' AND state='succeeded'";
    let runs = "UPDATE library.job_runs SET state=";
    let first = "WHERE id=(SELECT min(id::text)::uuid FROM library.job_runs)";
    let set_aside =
        "UPDATE library.job_posts SET job_state='deferred_error' WHERE job_state='accepted'";
    let taken =
        "UPDATE library.job_posts SET job_state='accepted' WHERE job_state='deferred_error'";
    let stories: [(&str, String, String); 11] = [
        (
            "slides_hold_photos",
            "UPDATE library.post_photos SET file_id=NULL,source_record_id=file_id,source_link_id=location_id,location_id=NULL WHERE file_id IS NOT NULL".into(),
            "UPDATE library.post_photos SET file_id=source_record_id,location_id=source_link_id WHERE status='saved'".into(),
        ),
        (
            "slides_are_what_came",
            "UPDATE library.receipts SET byte_size=byte_size+1 WHERE state='retained'".into(),
            "UPDATE library.receipts SET byte_size=byte_size-1 WHERE state='retained'".into(),
        ),
        (
            "removed_photos",
            "UPDATE library.photos SET removed_at=clock_timestamp()".into(),
            "UPDATE library.photos SET removed_at=NULL".into(),
        ),
        (
            "captions_are_shown",
            "UPDATE library.photos SET current_caption_id=NULL".into(),
            "UPDATE library.photos p SET current_caption_id=(SELECT max(id) FROM library.captions c WHERE c.file_id=p.id)".into(),
        ),
        (
            "finished_posts",
            "UPDATE library.posts SET expected_assets=2 WHERE shortcode='KEEP'".into(),
            "UPDATE library.posts SET expected_assets=1 WHERE shortcode='KEEP'".into(),
        ),
        (
            "jobs_and_runs",
            format!("{runs}'running' {first}"),
            format!("{runs}'succeeded' {first}"),
        ),
        (
            "finished_jobs",
            format!("WITH left_behind AS ({set_aside}) UPDATE library.posts SET status='discovered' WHERE status='complete'"),
            format!("WITH taken AS ({taken}) UPDATE library.posts SET status='complete' WHERE status='discovered'"),
        ),
        (
            "receipts_go_on",
            "UPDATE library.receipts SET state='publishing',updated_at=updated_at-interval '1 day' WHERE state='retained'".into(),
            "UPDATE library.receipts SET state='retained' WHERE state='publishing'".into(),
        ),
        (
            "queue_goes_on",
            format!("UPDATE library.processing_tasks SET state='publishing',lease_expires_at=clock_timestamp()-interval '1 day' {ended}"),
            "UPDATE library.processing_tasks SET state='succeeded' WHERE state='publishing'".into(),
        ),
        (
            "queue_is_wanted",
            format!("UPDATE library.processing_tasks SET state='queued' {ended}"),
            "UPDATE library.processing_tasks SET state='succeeded' WHERE state='queued'".into(),
        ),
        (
            "settings_are_there",
            "UPDATE library.storage_roots SET enabled=NOT enabled WHERE archive_uuid IS NOT NULL".into(),
            "UPDATE library.storage_roots SET enabled=NOT enabled WHERE archive_uuid IS NOT NULL".into(),
        ),
    ];
    h.keeps_its_promises("before anything is broken").await;
    // Mostly the next job of a profile waits already, and that hides nothing.
    sqlx::query(
        "INSERT INTO library.jobs SELECT (jsonb_populate_record(j,jsonb_build_object('id',gen_random_uuid(),
          'state','queued','campaign_id',NULL,'campaign_position',NULL,'started_at',NULL,'finished_at',NULL,
          'current_run_id',NULL,'scan_id',NULL,'browser_sealed_at',NULL))).*
         FROM library.jobs j WHERE state='succeeded' LIMIT 1",
    )
    .execute(&h.pool)
    .await
    .unwrap();
    // An old server called a job successful that had set a post aside, and a later one finished it.
    sqlx::query(set_aside).execute(&h.pool).await.unwrap();
    h.keeps_its_promises("a post was finished later").await;
    sqlx::query(taken).execute(&h.pool).await.unwrap();
    let known: Vec<String> = h
        .records()
        .await
        .checks
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(known, stories.each_ref().map(|(name, ..)| *name));
    for (name, breaks, mends) in stories {
        let changed = sqlx::query(&breaks).execute(&h.pool).await.unwrap();
        assert!(changed.rows_affected() > 0, "{name}");
        let found = h.records().await;
        let promise = found.checks.iter().find(|promise| promise.name == name);
        let promise = promise.unwrap();
        assert!(
            found.broken > 0 && promise.broken > 0 && !promise.examples.is_empty(),
            "{name}"
        );
        sqlx::query(&mends).execute(&h.pool).await.unwrap();
        h.keeps_its_promises(name).await;
    }
}
