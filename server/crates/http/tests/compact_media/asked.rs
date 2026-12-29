//! Posts that the owner asked for by hand.
use super::*;
use chrono::Utc;
use muselens_core::collection::pace::{LoginPace, Report, Wanted};

/// Each further run would read the list of the profile once more.
pub(super) async fn what_the_owner_asks_for_comes_at_once(nas: &mut Nas) {
    for number in 0..25 {
        nas.missing_post(&format!("ASKED{number:02}"), 210 + number)
            .await;
    }
    let asked: Vec<_> = (0..25).map(|number| format!("ASKED{number:02}")).collect();
    let ask = nas.ask_for(json!({"posts":asked[..23]})).await;
    assert_eq!(ask, StatusCode::OK);
    let mut work = nas.in_vain().await;
    work.sort();
    assert_eq!(work, asked[..23]);
    // Once tried in vain, they wait for their turn as all others do.
    let work = nas.in_vain().await;
    assert_eq!(work.len(), 20, "{work:?}");
    assert_eq!(work[..2], ["ASKED24", "ASKED23"]);

    // While Instagram is asked more gently, the others leave the day to new posts.
    nas.refused_by_instagram().await;
    nas.opened_today(45).await;
    assert_eq!(nas.in_vain().await.len(), 5);
    assert!(nas.in_vain().await.is_empty());
    let ask = nas.ask_for(json!({"posts":asked[..23]})).await;
    assert_eq!(ask, StatusCode::OK);
    assert_eq!(nas.in_vain().await.len(), 23);
}
impl Nas {
    /// The login of the app had a 429 a moment ago.
    async fn refused_by_instagram(&self) {
        let now = Utc::now().timestamp();
        let computer = Uuid::new_v4();
        let mut pace = LoginPace::new(now);
        let question = (computer, Uuid::new_v4());
        let asked = pace.ask(now, question, Wanted::Action, false, Report::default());
        pace.slow_down(now, (computer, Uuid::new_v4()), asked.round, None, false);
        sqlx::query(
            "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
             VALUES('pace','refused',1,1,$1,'pace',clock_timestamp(),true)",
        )
        .bind(json!(pace))
        .execute(&self.h.pool)
        .await
        .unwrap();
    }
    /// As if so many posts were opened again in the last day.
    async fn opened_today(&self, posts: i64) {
        sqlx::query(
            "UPDATE library.job_posts SET created_at=clock_timestamp()-CASE WHEN row<=$1 THEN interval '1 hour' ELSE interval '2 days' END
             FROM (SELECT job_id AS job,post_id AS post,row_number() OVER () AS row FROM library.job_posts
                   WHERE discovery_disposition='missing_photo') again
             WHERE job_id=job AND post_id=post",
        )
        .bind(posts)
        .execute(&self.h.pool)
        .await
        .unwrap();
    }
}
