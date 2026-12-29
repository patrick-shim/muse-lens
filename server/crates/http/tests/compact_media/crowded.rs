//! Far more missing photos than one collection opens again.
use super::*;

pub(super) async fn thousands_of_missing_photos_wait_behind_new_posts(nas: &mut Nas) {
    for number in 0..30 {
        nas.missing_post(&format!("OLD{number:02}"), number).await;
    }
    // The oldest of them, and only this one is asked for by hand.
    let ask = nas.ask_for(json!({"posts":["OLD00"]})).await;
    assert_eq!(ask, StatusCode::OK);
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
    assert_eq!(work[..3], ["NEW", "OLD00", "OLD29"]);
    assert_eq!(work.len(), 21, "{work:?}");
    // While more of the list may come, the app goes through the positions upwards.
    let bottom = async |reached: bool| {
        sqlx::query("UPDATE library.jobs SET reached_end=$1 WHERE id=$2::text::uuid")
            .bind(reached)
            .bind(job.claim["job_id"].as_str())
            .execute(&nas.h.pool)
            .await
            .unwrap();
    };
    bottom(false).await;
    let mut before = nas.work(&job).await;
    before.reverse();
    assert_eq!(before, work);
    bottom(true).await;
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
