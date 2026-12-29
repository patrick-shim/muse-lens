//! Photos that are gone: when a search of the whole archive says so, and when it could not.
use super::*;

/// Without enough time for the whole NAS nobody knows that a photo is nowhere.
pub(super) async fn an_unfinished_search_finds_nothing_missing(nas: &mut Nas) {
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

/// Some photos went away before the last check, which could not search everywhere, and others
/// since. All of them are noticed at once, and what has nothing to do with them never waits.
pub(super) async fn photos_that_went_away_one_after_another_all_come_back(nas: &mut Nas) {
    let photo = |number: u8| png([number, 1, 0, 255]);
    let (first, second, twice, renamed) = (photo(1), photo(2), photo(3), photo(4));
    let posts: Vec<(&str, &[u8])> = vec![
        ("AWAYFIRST", &first),
        ("AWAYNEXT", &second),
        ("AWAYTWICE", &twice),
        ("AWAYNAMED", &renamed),
    ];
    nas.collect(&posts).await;
    nas.h.write("Photos/a copy.png", &twice);
    let (job, _) = nas.collect(&posts).await;
    assert_eq!(job.report["added"], 1, "{}", job.report);
    let patient = nas.checks.clone();
    nas.checks = patient.clone().searching_for(Duration::ZERO);
    let remove = |nas: &Nas, path: &str| std::fs::remove_file(nas.h.file(path)).unwrap();
    for code in ["AWAYFIRST", "AWAYTWICE"] {
        let path = nas.path_of(code).await;
        remove(nas, &path);
    }
    let (job, work) = nas.collect(&posts).await;
    assert_eq!(job.report["searched"], false);
    assert!(work.is_empty(), "{work:?}");

    // Still no time to search. A new name and a new file are taken over all the same.
    let named = nas.path_of("AWAYNAMED").await;
    std::fs::rename(nas.h.file(&named), nas.h.file("Photos/another name.png")).unwrap();
    let new = photo(5);
    nas.h.write("Photos/new.png", &new);
    let (job, work) = nas.collect(&posts).await;
    let report = &job.report;
    assert_eq!(
        (&report["moved"], &report["added"], &report["missing"]),
        (&json!(1), &json!(1), &json!(0)),
        "{report}"
    );
    assert!(work.is_empty(), "{work:?}");

    nas.checks = patient;
    let path = nas.path_of("AWAYNEXT").await;
    remove(nas, &path);
    remove(nas, "Photos/a copy.png");
    let (job, mut work) = nas.collect(&posts).await;
    work.sort();
    assert_eq!(work, ["AWAYFIRST", "AWAYNEXT", "AWAYTWICE"]);
    assert_eq!(job.report["missing"], 4, "{}", job.report);
    for photo in [&first, &second, &twice, &renamed, &new] {
        assert_eq!(nas.h.copies(photo), 1);
    }
}
