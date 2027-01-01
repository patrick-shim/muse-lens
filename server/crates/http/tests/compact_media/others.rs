//! A post of somebody else is thrown away once, and what is stored of it stays.
use super::*;

const OTHERS: [&str; 4] = ["PINNED_THEIRS", "THEIRS", "THEIRS1", "THEIRS2"];

impl Nas {
    /// The app read for certain that the post has another author.
    async fn throw_away(&self, job: &Job, code: &str) -> (StatusCode, Value) {
        let mut request = lease(&job.claim);
        request["stage"] = json!("ownership");
        request["reason"] = json!("ownership_unverified");
        let id = job.claim["job_id"].as_str().unwrap();
        let path = format!("/api/v1/jobs/{id}/posts/{code}/defer");
        let (token, key) = (Some(self.client.token.as_str()), Some(Uuid::new_v4()));
        let reply = self.h.api("POST", &path, token, key, Some(request)).await;
        (reply.status, reply.json())
    }
    async fn is_thrown_away(&self, job: &Job, code: &str) {
        let (status, reply) = self.throw_away(job, code).await;
        assert_eq!(status, StatusCode::OK, "{code}: {reply}");
        assert_eq!(reply["state"], "ownership_skipped", "{code}");
    }
}

pub(super) async fn a_post_of_somebody_else_is_never_opened_again(nas: &mut Nas) {
    // Of two nothing is known, and one of them is pinned. One is finished and lost its photo. One stops in the middle.
    let photos = [1, 2].map(|blue| png([48, 0, blue, 255]));
    nas.collect(&[("THEIRS1", &photos[0])]).await;
    std::fs::remove_file(nas.h.file(&nas.path_of("THEIRS1").await)).unwrap();
    let job = nas.begin().await;
    nas.h.discover(&nas.client, &job.claim, &OTHERS).await;
    let work = nas.work(&job).await;
    assert_eq!(
        work.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(OTHERS)
    );
    nas.is_thrown_away(&job, "PINNED_THEIRS").await;
    nas.is_thrown_away(&job, "THEIRS").await;
    nas.is_thrown_away(&job, "THEIRS1").await;
    nas.h.inspect(&nas.client, &job.claim, "THEIRS2").await;
    // The page did not show all of it yet.
    let slide_of = |number: u8, photo: &[u8]| {
        let mut slide = Harness::descriptor("THEIRS2", photo);
        slide["slide_index"] = json!(number);
        slide["stable_key"] = json!(format!("THEIRS2:{number}"));
        slide["carousel_complete"] = json!(false);
        slide["expected_assets"] = Value::Null;
        slide
    };
    nas.take(&job, slide_of(1, &photos[1]), &photos[1], Human)
        .await;
    let kept = nas.path_of("THEIRS2").await;
    // What the server works on at the moment has to come to its end first.
    let second = png([48, 0, 3, 255]);
    nas.h
        .analyze_descriptor(
            &nas.client,
            &job.claim,
            slide_of(2, &second),
            &second,
            Human,
        )
        .await;
    let library = nas.library().await;
    let (status, reply) = nas.throw_away(&job, "THEIRS2").await;
    assert_eq!(
        (status, &reply["code"]),
        (StatusCode::CONFLICT, &json!("acquisition_skip_pending"))
    );
    nas.h.drain(&mut nas.worker).await;
    nas.is_thrown_away(&job, "THEIRS2").await;
    nas.end(&job).await;

    // The photo that came before is where it was, and neither a later run, a full list nor the
    // owner opens one of them again.
    assert_eq!(nas.library().await, library);
    assert_eq!(nas.h.copies(&photos[1]), 1);
    assert!(nas.h.file(&kept).exists());
    for _ in 0..2 {
        let job = nas.begin().await;
        assert_eq!(job.report["reopened"], json!([]));
        nas.h.discover(&nas.client, &job.claim, &OTHERS).await;
        assert!(nas.work(&job).await.is_empty());
        nas.end(&job).await;
    }
    for code in OTHERS {
        assert_eq!(nas.retry(&[code]).await, StatusCode::CONFLICT, "{code}");
        assert_eq!(nas.want(code, 1).await, StatusCode::CONFLICT, "{code}");
    }
    let post = nas.listed("THEIRS1").await;
    assert_eq!(
        (&post["next"], &post["reason"]),
        (&json!("never"), &json!("ownership_unverified"))
    );
    assert_eq!(nas.retry(&[]).await, StatusCode::OK);
    assert!(nas.in_vain().await.is_empty());
    assert_eq!(nas.library().await, library);
}
