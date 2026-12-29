//! Requests of the page that fail while the list is read.
use super::*;

/// A first pass, or one that the owner asked for, over 159 posts.
fn full_pass(at: usize, names: Option<usize>, failing: usize) -> World {
    let mut page = Page::new(tiles("Post", 159), 12);
    page.names = names;
    page.failing = Some((FakeHost::new(), failing));
    page.before_read = Box::new(move |page| {
        page.stall = if page.loads < failing {
            Stall::Always(at)
        } else {
            Stall::Never
        };
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world
}

#[tokio::test]
async fn an_end_with_a_failed_request_is_not_the_end_of_the_profile() {
    for (at, names, failing, seen, loads) in [
        // The page failed at the same post twice.
        (36, Some(159), 2, 159, 2),
        (36, None, 2, 159, 3),
        // The last three posts did not load. Without the failure that would be usual.
        (156, Some(159), 1, 159, 1),
        // The number is wrong, so two ways down without a failure settle it.
        (36, Some(200), 1, 159, 2),
    ] {
        let world = full_pass(at, names, failing);
        let work = world.scan().await.unwrap();
        assert_eq!(world.server().seen.len(), seen, "{at} {names:?}");
        assert!(work.reached_end && !work.passes[0].coverage_incomplete);
        assert_eq!(world.page().loads, loads, "{at} {names:?}");
    }
}

#[tokio::test]
async fn a_profile_that_fails_every_time_stays_open() {
    let world = full_pass(36, Some(159), usize::MAX);
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
    assert_eq!(world.page().loads, 3);
    assert!(world.server().events.is_empty());
}

#[tokio::test]
async fn a_failed_way_down_that_went_deeper_is_not_forgotten() {
    // Later ways down end higher up and without a failure. Posts below were seen before.
    let mut world = full_pass(60, None, 1);
    world.page().before_read = Box::new(|page| {
        page.stall = Stall::Always(if page.loads == 0 { 60 } else { 24 });
    });
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn a_way_down_that_ends_above_a_failed_one_is_not_the_end() {
    // The number is off by three, a scan for new posts, and a pass that the owner asked for.
    for (posts, first, ready, rescan) in [
        (159, 156, false, false),
        (39, 36, true, false),
        (159, 60, false, true),
    ] {
        let mut page = Page::new(tiles("New", posts), 12);
        page.failing = Some((FakeHost::new(), 1));
        page.before_read = Box::new(move |page| {
            page.stall = Stall::Always(if page.loads == 0 { first } else { 24 });
        });
        let mut world = World::new(page, Server::knowing(&tiles("Known", 40)));
        world.ready = ready;
        world.rescan = rescan;
        let work = world.scan().await.unwrap();
        assert!(!work.coverage_closed, "{posts} {first}");
        assert!(work.passes[0].coverage_incomplete, "{posts} {first}");
    }
}

/// Every post loads, but another request of the page fails.
fn side_failures(posts: usize, names: Option<usize>, during: fn(&Page) -> bool) -> World {
    let mut page = Page::new(tiles("Post", posts), 12);
    page.names = names;
    page.failing = Some((FakeHost::new(), 0));
    page.before_read = Box::new(move |page| {
        if during(page) {
            let (host, _) = page.failing.as_ref().unwrap();
            *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
        }
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world
}

/// The page loads far ahead but draws only the posts near the window. Drawing the last
/// loaded ones does not prove that it went on after the failure.
async fn fails_far_ahead(keep: Option<f64>) {
    let mut page = Page::new(tiles("Post", 159), 48);
    page.keep = keep;
    page.stall = Stall::Always(96);
    page.failing = Some((FakeHost::new(), 0));
    let mut counted = None;
    page.before_read = Box::new(move |page| {
        let near = page.y >= page.height() - 6.0 * VIEWPORT;
        if page.loaded == 96 && near && counted != Some(page.loads) {
            counted = Some(page.loads);
            let (host, _) = page.failing.as_ref().unwrap();
            *host.facts.lock().unwrap().failed.as_mut().unwrap() += 1;
        }
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.rescan = true;
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
}
// One test for each, so that they run side by side.
#[tokio::test]
async fn a_failure_far_ahead_of_the_drawn_posts_is_not_forgotten() {
    fails_far_ahead(None).await;
}
#[tokio::test]
async fn a_failure_far_ahead_is_not_forgotten_when_only_the_window_is_drawn() {
    fails_far_ahead(Some(0.0)).await;
}
#[tokio::test]
async fn a_failure_far_ahead_is_not_forgotten_when_one_more_row_is_drawn() {
    fails_far_ahead(Some(900.0)).await;
}
#[tokio::test]
async fn a_failure_far_ahead_is_not_forgotten_when_two_more_windows_are_drawn() {
    fails_far_ahead(Some(1_600.0)).await;
}

#[tokio::test]
async fn failures_that_hide_no_post_do_not_keep_a_pass_open() {
    let at_the_top = |page: &Page| page.y == 0.0;
    let always = |_: &Page| true;
    for (posts, names, during, loads) in [
        // Posts that load later prove that the page went on.
        (159, Some(160), at_the_top as fn(&Page) -> bool, 0),
        (159, Some(200), at_the_top, 1),
        (159, None, at_the_top, 1),
        // A few missing posts are usual, so the same end twice is enough.
        (159, Some(160), always, 1),
        (5, None, always, 1),
    ] {
        let world = side_failures(posts, names, during);
        let work = world.scan().await.unwrap();
        assert!(!work.passes[0].coverage_incomplete, "{posts} {names:?}");
        assert_eq!(world.page().loads, loads, "{posts} {names:?}");
    }
}

#[tokio::test]
async fn a_failed_request_costs_nothing_when_every_post_was_found() {
    // The page tried again by itself.
    let world = full_pass(36, Some(159), 0);
    {
        let mut page = world.page();
        page.failing.as_mut().unwrap().1 = 1;
        page.stall = Stall::UntilMovedUp(36);
        page.before_read = Box::new(|_| {});
    }
    let work = world.scan().await.unwrap();
    assert!(!work.passes[0].coverage_incomplete);
    let page = world.page();
    let (host, _) = page.failing.as_ref().unwrap();
    assert!(host.facts.lock().unwrap().failed > Some(0));
    assert_eq!((page.loads, world.server().seen.len()), (0, 159));
}

#[tokio::test]
async fn a_full_pass_that_the_owner_asked_for_does_not_end_at_a_failed_request() {
    // It always goes down twice. The page loads anew in between.
    let mut world = full_pass(36, Some(159), 2);
    world.rescan = true;
    let work = world.scan().await.unwrap();
    assert_eq!(world.server().seen.len(), 159);
    assert!(work.passes.iter().all(|pass| !pass.coverage_incomplete));
    assert_eq!(world.page().loads, 3);
}

#[tokio::test]
async fn a_scan_for_new_posts_does_not_end_at_a_failed_request() {
    // One new post is missing below the others, and no known one is there.
    for (failing, found, loads) in [(1, 13, 1), (0, 13, 0)] {
        let mut page = Page::new(tiles("New", 13), 12);
        page.failing = Some((FakeHost::new(), failing));
        page.before_read = Box::new(move |page| {
            page.stall = if page.loads < failing {
                Stall::Always(12)
            } else {
                Stall::Never
            };
        });
        let world = World::new(page, Server::knowing(&tiles("Known", 40)));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed);
        assert_eq!(world.server().seen.len(), found);
        assert_eq!(world.page().loads, loads);
    }
}

#[tokio::test]
async fn a_failed_last_load_of_a_large_profile_is_noticed() {
    // The 11 missing posts are less than 2 percent.
    let mut page = Page::new(tiles("Post", 803), 12);
    page.stall = Stall::UntilReloaded(792);
    page.keep = Some(900.0);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
    assert_eq!(world.server().seen.len(), 803);
    assert_eq!(world.page().loads, 1);
}
