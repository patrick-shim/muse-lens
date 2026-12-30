//! A new post that every run leaves for later.
use super::*;

impl Nas {
    /// The history cannot be moved back, so an older run of another job is said to have left it.
    async fn was_left_yesterday(&self, code: &str) {
        sqlx::query("INSERT INTO library.events(event_type,source_key,occurred_at,run_id,post_id,detail)
             SELECT 'post_left','yesterday',clock_timestamp()-interval '1 day',
              (SELECT id FROM library.job_runs ORDER BY started_at LIMIT 1),id,'{}' FROM library.posts WHERE shortcode=$1")
            .bind(code)
            .execute(&self.h.pool)
            .await
            .unwrap();
    }
}

/// A new post fails for now in every run, and no page says that it is gone.
pub(super) async fn a_new_post_does_not_hold_up_its_job(nas: &mut Nas) {
    let later = json!({"stage":"navigation","reason":"navigation_failed"});
    let mut job = nas.begin().await;
    for run in 1..=4 {
        nas.h.discover(&nas.client, &job.claim, &["NEVER"]).await;
        assert_eq!(nas.work(&job).await, ["NEVER"], "run {run}");
        nas.call(&job, "posts/NEVER/defer", later.clone()).await;
        let state: String = sqlx::query_scalar("SELECT job_state FROM library.job_posts WHERE job_id=$1::uuid AND post_id=(SELECT id FROM library.posts WHERE shortcode='NEVER')")
            .bind(job.claim["job_id"].as_str().unwrap())
            .fetch_one(&nas.h.pool)
            .await
            .unwrap();
        // Three runs of one evening are not enough.
        let skipped = run == 4;
        let expected = ["deferred_error", "acquisition_skipped"][usize::from(skipped)];
        assert_eq!(state, expected, "run {run}");
        if run == 3 {
            nas.was_left_yesterday("NEVER").await;
        }
        job = nas.goes_on(&job).await;
    }
    nas.h.discover(&nas.client, &job.claim, &["NEVER"]).await;
    assert!(nas.work(&job).await.is_empty());
    nas.end(&job).await;
    let post = nas.listed("NEVER").await;
    assert_eq!(
        (&post["reason"], &post["next"]),
        (&json!("navigation_failed"), &json!("next_run"))
    );
    // The next job tries it again, and takes it.
    let photo = png([47, 0, 0, 255]);
    let (_, work) = nas.collect(&[("NEVER", &photo)]).await;
    assert_eq!(work, ["NEVER"]);
}
