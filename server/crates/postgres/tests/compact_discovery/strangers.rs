//! Posts of somebody else in a profile that is collected in visits: thrown away once.
use super::*;

/// A page that was opened counts in the visit, whoever its post is of.
pub(super) async fn a_post_of_somebody_else_counts_in_the_visit(world: &World) {
    let mut profile = world.profile("visit_others").await;
    profile.visits = true;
    let feed = old_posts(120);
    profile.others = codes(&feed[..40]);
    for opened in [50, 100, 120] {
        profile.run(&feed).await;
        assert_eq!(profile.opened.len(), opened);
    }
    once(&profile, &feed);
    // What an earlier job threw away takes nothing of a later visit.
    let mut feed = feed;
    feed.splice(
        0..0,
        dated_posts(Utc::now() - Duration::minutes(1), Duration::minutes(1), 60),
    );
    for opened in [170, 180] {
        profile.run(&feed).await;
        assert_eq!(profile.opened.len(), opened);
    }
    once(&profile, &feed);
}

/// The app waits with its word until it knows that the profile has its name still. The visit may
/// be full before that, and the server has left the post with the others.
pub(super) async fn a_post_of_somebody_else_is_thrown_away_after_the_others_were_left(
    world: &World,
) {
    let mut profile = world.profile("visit_others_late").await;
    (profile.visits, profile.unsure) = (true, Some(Vec::new()));
    let mut feed = old_posts(70);
    // The new ones are opened first.
    feed.splice(
        0..0,
        dated_posts(Utc::now() - Duration::hours(1), Duration::hours(1), 2),
    );
    profile.others = codes(&feed[..2]);
    profile.run(&feed).await;
    // The server hears of these two after it has counted.
    assert_eq!(profile.opened.len(), 52);
    profile.run(&feed).await;
    once(&profile, &feed);
}
