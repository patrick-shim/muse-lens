//! A visit may end before the list of its profile was read to the end. Nobody takes that list for
//! read, and the posts that it showed are for the next visits.
use super::*;

/// The long list is never read in one day, so each visit opens what is known and reads the top.
pub(super) async fn a_visit_ends_before_its_list(world: &World) {
    let mut visited = Visited::new(world, "visit_list_left", 400).await;
    let run = visited.go(Uuid::new_v4(), Until::ListLeft(120)).await;
    assert_eq!(run.mode, "bootstrap");
    // Of what was read, and nothing else.
    let read = codes(&visited.feed[..120]);
    assert_eq!(visited.last().len(), 50);
    assert!(visited.last().iter().all(|code| read.contains(code)));
    assert_eq!(visited.left_by(run.claim.job_id).await, 70);
    assert_eq!(run.claim.listed_posts, Some(0));
    // The next one takes over all that was found, though it reads only the top.
    let new = visited.publish_some(4);
    let run = visited.go(Uuid::new_v4(), Until::ListLeft(12)).await;
    assert_eq!(run.claim.listed_posts, Some(120));
    assert_eq!(run.mode, "bootstrap");
    assert_eq!((&visited.last()[..4], visited.last().len()), (&new[..], 50));
    assert_eq!(visited.left_by(run.claim.job_id).await, 24);
    // This one is cut, goes on as the same job, and then no more of the list may be read.
    let campaign = Uuid::new_v4();
    let cut = visited.go(campaign, Until::Loading).await;
    let _ = visited.go(campaign, Until::ListLeft(0)).await;
    assert_eq!(visited.state_of(cut.claim.job_id).await, "succeeded");
    // A day with enough of them reads the list to its end, and no post was lost or opened twice.
    let run = visited.visit().await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 404));
    visited.until_the_end().await;
    assert_eq!(visited.visit().await.mode, "head");
    visited.within(50);
    once(&visited.profile, &visited.feed);
}

/// A reading for new posts is short, and closing it is what makes them known. An app of before
/// says nothing, and a list that was read to its end is no open one.
pub(super) async fn only_a_list_that_nobody_read_yet_is_left(world: &World) {
    let mut visited = Visited::new(world, "visit_list_kept", 60).await;
    visited.visit().await;
    visited.visit().await;
    visited.publish_some(3);
    let campaign = Uuid::new_v4();
    let run = visited.go(campaign, Until::Loading).await;
    assert_eq!(run.mode, "head");
    let claim = visited.profile.claim(campaign).await;
    assert_eq!((claim.left_list_contract, claim.listed_posts), (None, None));
    assert!(visited.profile.leave_list(&claim).await.is_err());
    visited.profile.release(&claim).await;
    visited.go(campaign, Until::Done).await;
    visited.until_the_end().await;
    once(&visited.profile, &visited.feed);
}
