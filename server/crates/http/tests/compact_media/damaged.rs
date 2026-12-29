//! Photos that went bad on the NAS.
use super::*;
use muselens_core::contracts::web::ProblemKind;
use muselens_postgres::collection::archive_checks::ArchiveChecks;

/// The owner is told of a photo that was cut off and keeps the file. Once it is deleted, the
/// photo is taken again.
pub(super) async fn the_owner_hears_of_a_damaged_photo(nas: &mut Nas) {
    let photos = [png([31, 1, 0, 255]), png([31, 2, 0, 255])];
    let posts: [(&str, &[u8]); 2] = [("DAMAGED1", &photos[0]), ("DAMAGED2", &photos[1])];
    nas.collect(&posts).await;
    let path = nas.path_of("DAMAGED1").await;
    let file = nas.h.archive_root.join(&path);
    let told = async |nas: &Nas| {
        let checks = ArchiveChecks::new(nas.h.pool.clone());
        checks.damaged().await.unwrap()
    };
    assert_eq!(told(nas).await, []);

    let cut = photos[0][..40].to_vec();
    std::fs::write(&file, &cut).unwrap();
    let (_, work) = nas.collect(&[]).await;
    assert!(work.is_empty(), "{work:?}");
    let [problem] = told(nas).await.try_into().unwrap();
    assert_eq!(problem.kind, ProblemKind::DamagedPhotos);
    assert_eq!(problem.username.as_deref(), Some(PROFILE));
    assert_eq!((problem.count, problem.files), (1, vec![path]));
    assert_eq!(std::fs::read(&file).unwrap(), cut);

    std::fs::remove_file(&file).unwrap();
    let (job, work) = nas.collect(&posts[..1]).await;
    assert_eq!(work, ["DAMAGED1"], "{}", job.report);
    nas.h.holds(&nas.path_of("DAMAGED1").await, &photos[0]);
    assert_eq!(told(nas).await, []);
}
