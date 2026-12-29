//! One folder, however its name is written.
use super::*;

/// A Mac wrote the folder in the other Unicode form, or somebody changed its case. The photos
/// stay together in the folder of the NAS, and the records name it as the NAS does.
pub(super) async fn the_folder_keeps_the_spelling_of_the_nas(nas: &mut Nas) {
    const COMPOSED: &str = "가온 Émile";
    const DECOMPOSED: &str = "\u{1100}\u{1161}\u{110b}\u{1169}\u{11ab} E\u{301}mile";
    let root = nas.h.archive_root.clone();
    let folder = async |nas: &Nas| -> String {
        sqlx::query_scalar("SELECT download_folder_name FROM library.profiles WHERE username=$1")
            .bind(PROFILE)
            .fetch_one(&nas.h.pool)
            .await
            .unwrap()
    };
    let choose = async |nas: &Nas, name: &str| {
        sqlx::query("UPDATE library.profiles SET download_folder_name=$1 WHERE username=$2")
            .bind(name)
            .bind(PROFILE)
            .execute(&nas.h.pool)
            .await
            .unwrap();
    };
    let own = png([9, 120, 1, 255]);
    let taken = png([9, 120, 2, 255]);
    choose(nas, COMPOSED).await;
    std::fs::create_dir(root.join(DECOMPOSED)).unwrap();
    std::fs::write(root.join(DECOMPOSED).join("own.png"), &own).unwrap();
    let (job, work) = nas
        .collect(&[("SPELLED1", &taken), ("SPELLED2", &own)])
        .await;
    assert_eq!(job.report["added"], 1, "{}", job.report);
    assert_eq!(work.len(), 2);
    assert_eq!(folder(nas).await, DECOMPOSED);
    assert!(!root.join(COMPOSED).exists(), "The photos were split");
    assert_eq!(std::fs::read_dir(root.join(DECOMPOSED)).unwrap().count(), 2);
    for code in ["SPELLED1", "SPELLED2"] {
        let path = nas.path_of(code).await;
        assert!(path.starts_with(DECOMPOSED), "{path}");
        assert!(root.join(&path).is_file(), "{path}");
    }

    // Both forms side by side are two folders. The one of the profile is used.
    std::fs::create_dir(root.join(COMPOSED)).unwrap();
    let next = png([9, 120, 3, 255]);
    nas.collect(&[("SPELLED3", &next)]).await;
    assert!(nas.path_of("SPELLED3").await.starts_with(DECOMPOSED));
    assert_eq!(std::fs::read_dir(root.join(COMPOSED)).unwrap().count(), 0);

    // Only the case differs. A job that goes on keeps the old spelling of its beginning, also when
    // the check of another one has put the profile right meanwhile.
    std::fs::create_dir(root.join("Wide Open")).unwrap();
    choose(nas, "wide open").await;
    let campaign = Uuid::new_v4();
    assert_eq!(nas.ask(campaign).await.unwrap_err(), "claim_processing");
    choose(nas, "Wide Open").await;
    sqlx::query("UPDATE library.jobs SET started_at=clock_timestamp() WHERE campaign_id=$1")
        .bind(campaign)
        .execute(&nas.h.pool)
        .await
        .unwrap();
    assert!(nas.checks.run(nas.worker_id).await.unwrap());
    let job = Job {
        claim: nas.ask(campaign).await.expect("the check went well"),
        report: Value::Null,
    };
    nas.h.discover(&nas.client, &job.claim, &["STAYS"]).await;
    nas.end(&job).await;
    choose(nas, "wide open").await;
    let last = png([9, 120, 4, 255]);
    nas.collect(&[("SPELLED4", &last)]).await;
    assert_eq!(folder(nas).await, "Wide Open");
    assert!(nas.path_of("SPELLED4").await.starts_with("Wide Open/"));

    // The longest Korean name that a NAS takes, 255 bytes.
    let long = "긴".repeat(85);
    choose(nas, &long).await;
    let far = png([9, 120, 5, 255]);
    nas.collect(&[("SPELLED5", &far)]).await;
    assert!(root.join(nas.path_of("SPELLED5").await).is_file());
    choose(nas, "Photos").await;
}
