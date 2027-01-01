//! Rests and waits of the pace while the list is read.
use super::*;

/// More posts than a slowed login lists without a long rest.
fn large(lease: i64, meanwhile: Meanwhile) -> World {
    let mut page = Page::new(tiles("Post", 480), 12);
    page.keep = Some(3.0 * VIEWPORT);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.limits = Some(Limits { lease, meanwhile });
    world
}

async fn read_to_its_end(lease: i64, meanwhile: Meanwhile) -> usize {
    let world = large(lease, meanwhile);
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
    assert_eq!(world.server().seen.len(), 480);
    // The page was not opened again.
    assert_eq!(world.page().loads, 0);
    world.server().heartbeats
}

#[tokio::test]
async fn a_large_profile_is_read_to_its_end_through_long_rests() {
    // The long wait lasts longer than the lease, which only the heartbeats keep.
    assert!(read_to_its_end(3, Meanwhile::Nothing).await > 4);
}

#[tokio::test]
async fn a_short_sleep_in_a_long_wait_keeps_the_page() {
    read_to_its_end(90, Meanwhile::Asleep(45)).await;
}

#[tokio::test]
async fn a_long_wait_ends_with_the_owner_and_with_the_lease() {
    for (lease, meanwhile, kind) in [
        (60, Meanwhile::Stopped, Kind::Stopped),
        (3, Meanwhile::Offline, Kind::LeaseLost),
        (3, Meanwhile::Asleep(3_600), Kind::LeaseLost),
    ] {
        let world = large(lease, meanwhile);
        let error = world.scan().await.err().unwrap();
        assert_eq!(error.kind, kind);
        // What was found is not taken for the whole list.
        assert!(!world.server().closed && !world.server().reached_end);
    }
}

/// A browser on this page, at the top of the list.
async fn browser_on(
    page: &Arc<Mutex<Page>>,
    pacing: crate::pace::pacing::ActionPacing,
) -> (Driver, Browser) {
    let shown = page.clone();
    let driver = Driver::new(move |request| shown.lock().unwrap().answer(request));
    let mut configured = settings();
    configured.action_pacing = pacing;
    configured.poll = 0.01;
    let browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    (driver, browser)
}

#[tokio::test]
async fn the_list_is_read_in_one_go_with_short_rests() {
    let page = Arc::new(Mutex::new(Page::new(tiles("Post", 60), 60)));
    let pacing =
        crate::pace::pacing::ActionPacing::shared(crate::pace::permits::tests::generous(), false);
    let (driver, mut browser) = browser_on(&page, pacing).await;
    let mut grid = browser.grid().await.unwrap();
    let started = Instant::now();
    for _ in 0..6 {
        grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
    }
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(page.lock().unwrap().moves, 6);
    let rests = driver.messages();
    let rests = rests.iter().filter(|m| m.starts_with("Request pacing"));
    assert_eq!(rests.count(), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn every_group_of_posts_costs_one_permit_at_every_pace() {
    // A page in a low window scrolls less far, and asks for as much.
    for (slowed, window, sign) in [
        (false, 1.0, false),
        (true, 1.0, false),
        (false, 0.42, false),
        (true, 0.42, false),
        (false, 0.42, true),
        (true, 0.42, true),
    ] {
        let fixture = crate::pace::permits::tests::Fixture::new();
        if slowed {
            fixture.rules().slow_down_lists();
        }
        let mut page = Page::new(tiles("Post", 204), 12);
        page.window = window;
        page.sign = sign.then_some(false);
        let page = Arc::new(Mutex::new(page));
        let pacing = crate::pace::pacing::ActionPacing::shared(fixture.hurried(), false);
        let (_driver, mut browser) = browser_on(&page, pacing).await;
        let mut grid = browser.grid().await.unwrap();
        while !grid.bottom || grid.observations.len() < 204 {
            grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
        }
        let (permits, scrolls) = (fixture.rules().granted, page.lock().unwrap().moves);
        // The first twelve posts came with the page, and sixteen groups were loaded.
        assert!((16..=19).contains(&permits), "{permits} for {scrolls}");
        assert!(scrolls > permits);
        // The way back up shows nothing that the page did not have, as when a post is looked for.
        if slowed && sign {
            let up = scripts::search(PROFILE, "up").unwrap();
            let height = grid.scroll;
            while grid.scroll > 1.0 {
                let motion = GridMotion::Search;
                grid = (browser.scroll_script(&grid, &up, motion, |_| {}).await).unwrap();
            }
            let again = fixture.rules().granted - permits;
            assert!(
                again as f64 <= height / 1_400.0 + 1.0,
                "{again} for {height}"
            );
        }
        browser.close().await.unwrap();
        crate::pace::permits::tests::unpaced();
    }
}

#[tokio::test]
async fn no_scroll_follows_a_429_that_only_the_app_saw() {
    let fixture = crate::pace::permits::tests::Fixture::new();
    let page = Arc::new(Mutex::new(Page::new(tiles("Post", 60), 60)));
    let pacing = crate::pace::pacing::ActionPacing::shared(fixture.hurried(), false);
    let (_driver, mut browser) = browser_on(&page, pacing).await;
    let grid = browser.grid().await.unwrap();
    let grid = browser.scroll_discovery(&grid, |_| {}).await.unwrap();
    fixture.host.facts.lock().unwrap().slow_down = Some(crate::pace::permits::SeenSlowDown {
        at_ms: chrono::Utc::now().timestamp_millis() as u64,
        retry_after_at_ms: None,
    });
    let refused = browser.scroll_discovery(&grid, |_| {}).await.err().unwrap();
    assert_eq!(refused.kind, Kind::PaceWait);
    assert_eq!(page.lock().unwrap().moves, 1);
    browser.close().await.unwrap();
    crate::pace::permits::tests::unpaced();
}

#[tokio::test]
async fn no_scroll_starts_before_the_next_posts_are_there() {
    let mut page = Page::new(tiles("Post", 36), 12);
    page.loaded = 12;
    page.stall = Stall::Always(0);
    page.y = page.height() - VIEWPORT;
    page.before_read = Box::new(|page| {
        // The answer to the last scroll comes late.
        if page.reads == 4 {
            page.loaded = 24;
        }
    });
    let page = Arc::new(Mutex::new(page));
    let pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_secs(5));
    let (_driver, mut browser) = browser_on(&page, pacing).await;
    let before = browser.grid().await.unwrap();
    assert!(before.bottom);
    let started = Instant::now();
    let after = browser.scroll_discovery(&before, |_| {}).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(after.observations.len(), 24);
    // Before that there was nowhere to go.
    assert_eq!(after.scroll, before.scroll + VIEWPORT * 0.85);
    assert_eq!(page.lock().unwrap().moves, 1);
    browser.close().await.unwrap();
}

#[tokio::test]
async fn an_update_ends_a_long_list_between_two_loads() {
    let mut world = World::new(Page::new(tiles("Post", 240), 12), Server::default());
    world.ready = false;
    world.update_at = Some(60);
    let ended = world.scan().await.err().unwrap();
    assert_eq!(ended.kind, Kind::AppUpdate);
    {
        let server = world.server();
        assert!((60..120).contains(&server.seen.len()));
        assert!(!server.closed && !server.reached_end);
    }
    world.update_at = None;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end);
    assert_eq!(work.shortcodes.len(), 240);
}

/// Earlier visits finished all that the top shows. How far down something else may be is known
/// before it is read, so a list that no day is enough for costs three loads and not a day.
#[tokio::test]
async fn a_visit_reads_the_top_and_leaves_a_list_that_it_cannot_get_through() {
    for (listed, left) in [(10_000, true), (100, false)] {
        let mut world = large(90, Meanwhile::Nothing);
        world.listed = Some(listed);
        world.server().covered = (0..listed.min(480)).map(|at| format!("Post{at}")).collect();
        let work = world.scan().await.unwrap();
        assert_eq!((work.left, work.reached_end), (left, !left));
        let server = world.server();
        assert_eq!(server.seen.len(), if left { 36 } else { 480 });
        // The page is left once for what earlier visits had found.
        assert_eq!(world.left.lock().unwrap()[0], 0);
    }
}

/// What earlier visits left was opened after the top, so the list is not left for it again.
#[tokio::test]
async fn posts_that_were_taken_over_are_not_what_the_list_is_left_for() {
    for resumed in [false, true] {
        let mut world = large(90, Meanwhile::Nothing);
        world.listed = Some(400);
        world.server().covered = (0..36).map(|at| format!("Post{at}")).collect();
        world.server().waiting = (36..400).map(|at| format!("Post{at}")).collect();
        if resumed {
            let waiting = std::mem::take(&mut world.server().waiting);
            for (at, code) in (1_000..).zip(waiting) {
                (world.server().seen).insert(code, (at, "unpinned".into(), true));
            }
            world.resumed = true;
        }
        let work = world.scan().await.unwrap();
        assert!(work.reached_end);
        let left = world.left.lock().unwrap().clone();
        assert_eq!(left, if resumed { vec![] } else { vec![364] });
    }
}
