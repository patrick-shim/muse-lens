//! A scan for new posts against an invented profile page and an invented server that
//! checks the stop rule as the real one does. No page here comes from Instagram.
mod closing;
mod failures;
mod waits;
mod world;
use super::*;
use crate::{
    pace::permits::tests::FakeHost,
    records::journal::Journal,
    server::lease::Lease,
    test_http::{self, Peer, Reply as HttpReply, claim},
};
use muselens_core::{
    collection::coverage::{LoadedPost, NextStep, Pin, ScanMode, next_step},
    contracts::{
        Validate,
        jobs::{ClaimResponse, EventBatchRequest},
    },
};
use std::{
    collections::{BTreeMap, HashSet},
    os::unix::fs::PermissionsExt,
    sync::MutexGuard,
};
use uuid::Uuid;
use world::{codes, *};

/// The posts a page has to load before the rule of `core` lets a scan stop.
fn enough(tiles: &[Tile], covered: &HashSet<String>, per_load: usize) -> usize {
    let posts: Vec<_> = tiles
        .iter()
        .map(|tile| LoadedPost {
            post_code: &tile.code,
            pin: if tile.pin == "pinned" {
                Pin::Pinned
            } else {
                Pin::Unpinned
            },
            covered: covered.contains(&tile.code),
        })
        .collect();
    (1..)
        .map(|loads| (loads * per_load).min(posts.len()))
        .find(|loaded| {
            next_step(
                ScanMode::NewPosts,
                &posts[..*loaded],
                *loaded == posts.len(),
            ) != NextStep::Scroll
        })
        .unwrap()
}

#[tokio::test]
async fn a_scan_collects_the_new_posts_and_stops_at_known_ones() {
    for per_load in [12, 24, 48] {
        for new in [0, 1, 11, 12, 30, 70] {
            let known = tiles("Known", 400);
            let feed = [tiles("New", new), known.clone()].concat();
            let needed = enough(&feed, &codes(&known), per_load);
            let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
            let work = world.scan().await.unwrap();
            let why = format!("{new} new, {per_load} per load");
            assert!(work.coverage_closed && !work.reached_end, "{why}");
            assert_eq!(work.shortcodes.len(), new, "{why}");
            assert_eq!(world.server().refusals, 0, "{why}");
            // The page itself loads the next posts when its end comes near.
            let loaded = world.page().loaded;
            assert!(loaded <= needed + per_load, "{why}: {loaded} for {needed}");
            if needed == per_load {
                assert_eq!(world.page().moves, 0, "{why}");
            }
        }
    }
}

#[tokio::test]
async fn pinned_posts_do_not_hide_new_ones_or_prevent_the_stop() {
    for per_load in [12, 24, 48] {
        let known = tiles("Known", 300);
        let mut pinned = vec![known[200].clone(), tile("NewPinned"), known[90].clone()];
        for post in &mut pinned {
            post.pin = "pinned";
        }
        let mut below = known.clone();
        below.remove(200);
        below.remove(90);
        let feed = [pinned, tiles("New", 5), below].concat();
        let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes.len(), 6);
        assert!(work.shortcodes.contains(&"NewPinned".to_owned()));
        assert!(world.page().loaded <= 24 + per_load);
    }
}

#[tokio::test]
async fn a_skipped_post_that_stays_unreadable_does_not_prevent_the_stop() {
    for per_load in [12, 24, 48] {
        let mut known = tiles("Known", 300);
        for at in [1, 9, 20, 21] {
            known[at].member = false;
        }
        let feed = [tiles("New", 3), known.clone()].concat();
        let mut server = Server::knowing(&known);
        server.skipped = [1, 9, 20, 21].map(|at| known[at].code.clone()).into();
        let world = World::new(Page::new(feed, per_load), server);
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes, ["New0", "New1", "New2"]);
        assert!(world.page().loaded <= 24 + per_load);
    }
}

#[tokio::test]
async fn an_unreadable_new_post_stays_open_and_takes_the_scan_to_the_end() {
    let known = tiles("Known", 60);
    let mut feed = [tiles("New", 2), known.clone()].concat();
    feed[1].member = false;
    let world = World::new(Page::new(feed, 12), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed && work.reached_end);
    assert_eq!(work.unresolved_count, 1);
    assert_eq!(work.membership_skip_candidates, ["New1"]);
}

#[tokio::test]
async fn an_interrupted_scan_leaves_a_gap_that_the_next_one_fills() {
    for per_load in [12, 24, 48] {
        // The newest 40 were saved before the interruption, so the server knows them but
        // does not call them covered. The 25 below them were never seen.
        let known = tiles("Known", 300);
        let feed = [tiles("Saved", 40), tiles("Gap", 25), known.clone()].concat();
        let world = World::new(Page::new(feed, per_load), Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end);
        assert_eq!(work.shortcodes.len(), 65);
    }
}

#[tokio::test]
async fn a_complete_pass_goes_to_the_end() {
    let known = tiles("Known", 90);
    let feed = [tiles("New", 2), known.clone()].concat();
    let mut world = World::new(Page::new(feed, 24), Server::knowing(&known));
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.coverage_closed);
    assert_eq!(world.server().seen.len(), 92);
    assert_eq!(
        world.server().modes,
        HashSet::from(["bootstrap".to_owned()])
    );
}

#[tokio::test]
async fn the_first_posts_of_a_new_profile_come_before_its_whole_list() {
    let mut page = Page::new(tiles("Post", 400), 12);
    page.keep = Some(3.0 * VIEWPORT);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.meanwhile = |page| {
        page.tiles.insert(0, tile("Newer"));
        page.names = Some(401);
    };
    let work = world.scan().await.unwrap();
    assert_eq!(*world.first.lock().unwrap(), codes_of(0..36));
    // The same pass went on from the top to the end, and only then counts as whole.
    assert!(work.reached_end && work.passes.len() == 1);
    assert!(!work.passes[0].coverage_incomplete);
    assert_eq!(world.server().seen.len(), 401);
    assert_eq!(work.shortcodes.len(), 401);
}
/// A list that takes more than one time, and what is known before it ends.
fn long_list(posts: usize) -> World {
    let mut page = Page::new(tiles("Post", posts), 12);
    page.keep = Some(3.0 * VIEWPORT);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world
}
#[tokio::test]
async fn a_long_list_is_left_for_its_posts_several_times_and_ends_only_at_its_end() {
    let world = long_list(1_000);
    let work = world.scan().await.unwrap();
    // While it was left, the server knew of no end: the world looks each time.
    let left = world.left.lock().unwrap().clone();
    assert_eq!(left, [36, 108, 324]);
    assert!(work.reached_end && work.passes.len() == 1);
    assert!(!work.passes[0].coverage_incomplete);
    assert_eq!(work.shortcodes.len(), 1_000);
}
#[tokio::test]
async fn the_server_is_not_asked_at_each_scroll_about_posts_that_need_no_opening() {
    let world = long_list(1_000);
    world.server().skipped = codes_of(0..150).into_iter().collect();
    let work = world.scan().await.unwrap();
    // The ones to be opened among the first 324.
    assert_eq!(*world.left.lock().unwrap(), [174]);
    // After 36, 108 and 324 posts, and at the end.
    assert_eq!(world.server().asked, 4);
    assert_eq!(work.shortcodes.len(), 850);
}
#[tokio::test]
async fn a_list_that_an_earlier_run_left_goes_on_behind_what_it_found() {
    for seen in [40, 150, 500] {
        let mut world = long_list(1_000);
        world.update_at = Some(seen);
        assert_eq!(world.scan().await.err().unwrap().kind, Kind::AppUpdate);
        let known = world.server().seen.len();
        assert!(!world.server().closed && !world.server().reached_end);
        (world.update_at, world.resumed) = (None, true);
        // New ones came on top meanwhile.
        world.page().tiles.insert(0, tile("Newer"));
        world.page().names = Some(1_001);
        let work = world.scan().await.unwrap();
        // The page is not left for what the earlier run had found.
        let left = world.left.lock().unwrap().clone();
        assert_eq!(left.is_empty(), seen == 500, "{left:?}");
        assert!(
            left.iter().all(|left| *left >= known + 36),
            "{known} {left:?}"
        );
        assert!(work.reached_end);
        assert_eq!(world.server().seen.len(), 1_001);
        assert_eq!(work.shortcodes.len(), 1_001);
    }
}
fn codes_of(posts: std::ops::Range<usize>) -> Vec<String> {
    posts.map(|n| format!("Post{n}")).collect()
}

#[tokio::test]
async fn posts_removed_meanwhile_do_not_hide_missing_ones_at_the_end() {
    let mut page = Page::new(tiles("Post", 200), 12);
    page.stall = Stall::UntilReloaded(188);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.meanwhile = |page| {
        page.tiles.drain(..12);
        page.names = Some(188);
        page.stall = Stall::UntilReloaded(170);
    };
    let work = world.scan().await.unwrap();
    assert_eq!(world.first.lock().unwrap().len(), 36);
    assert!(work.reached_end);
    assert_eq!(world.server().seen.len(), 200);
}

#[tokio::test]
async fn other_lists_are_read_in_one_go() {
    let known = tiles("Post", 400);
    for (posts, server, ready) in [
        // A short list, only saved posts at the top, a scan for new posts.
        (140, Server::default(), false),
        (400, Server::knowing(&known), false),
        (400, Server::knowing(&known[60..]), true),
    ] {
        let mut world = World::new(Page::new(tiles("Post", posts), 12), server);
        world.ready = ready;
        let work = world.scan().await.unwrap();
        assert!(world.first.lock().unwrap().is_empty());
        assert_eq!(work.reached_end, !ready);
    }
}

#[tokio::test]
async fn an_unknown_mark_on_a_post_takes_the_scan_to_the_end_and_closes_it() {
    let known = tiles("Known", 90);
    let mut feed = known.clone();
    feed[4].pin = "unknown";
    let world = World::new(Page::new(feed, 24), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(world.server().seen.len(), 90);
}

#[tokio::test]
async fn a_pin_that_loads_late_is_corrected_on_the_server() {
    for first in ["unknown", "unpinned"] {
        let known = tiles("Known", 200);
        let mut feed = [vec![known[150].clone()], tiles("New", 2), known.clone()].concat();
        feed.remove(153);
        feed[0].pin = first;
        let mut page = Page::new(feed, 24);
        page.before_read = Box::new(|page| {
            if page.reads == 2 {
                page.tiles[0].pin = "pinned";
            }
        });
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end, "{first}");
        assert_eq!(world.server().seen["Known150"].1, "pinned", "{first}");
        assert_eq!(work.shortcodes, ["New0", "New1"], "{first}");
    }
}

#[tokio::test]
async fn a_post_that_appears_late_is_not_missed() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 24);
    page.before_read = Box::new(|page| {
        if page.reads == 2 {
            page.tiles.insert(0, tile("Late"));
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
    assert_eq!(work.shortcodes, ["Late"]);
}

#[tokio::test]
async fn a_page_that_jumps_ahead_is_read_again_from_the_last_known_post() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 90), known.clone()].concat();
    let mut page = Page::new(feed.clone(), 48);
    page.keep = Some(0.0);
    let mut jumped = false;
    page.before_read = Box::new(move |page| {
        if page.moves == 2 && !jumped {
            jumped = true;
            page.loaded = 96;
            page.y += 2_500.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
    assert_eq!(work.shortcodes.len(), 90);
}

#[tokio::test]
async fn posts_that_cannot_be_reached_leave_the_scan_open() {
    // Every read shows other posts than the one before, so nothing proves that none is
    // missing between them.
    let known = tiles("Known", 200);
    let feed = [tiles("New", 30), known.clone()].concat();
    let mut page = Page::new(feed, 48);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        if page.moves > 0 && page.y < 3_000.0 {
            page.loaded = 96;
            page.y = 3_000.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    // It stops at the known posts all the same: the rest would not close it.
    assert!(!work.coverage_closed && !work.reached_end);
    assert!(work.passes[0].coverage_incomplete);
    assert!(world.page().loaded < 200);
    // The server heard of the gaps, and the next number is still free.
    assert!(world.server().incomplete);
    assert_eq!(work.passes[0].sequence, world.server().sequence + 1);
}

#[tokio::test]
async fn a_page_that_opens_in_the_middle_is_read_from_the_top() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 9), known.clone()].concat();
    let mut page = Page::new(feed, 48);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        if page.reads == 1 {
            page.y = 2_000.0;
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed);
    assert_eq!(work.shortcodes.len(), 9);
}

#[tokio::test]
async fn a_refused_stop_continues_to_the_end_once() {
    let known = tiles("Known", 90);
    let mut server = Server::knowing(&known);
    server.refuse_stops = true;
    let world = World::new(Page::new(known, 24), server);
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(world.server().refusals, 1);
}

#[tokio::test]
async fn a_page_that_stops_loading_is_not_the_end_of_the_profile() {
    let known = tiles("Known", 100);
    let feed = [tiles("New", 60), known.clone()].concat();
    for (stall, names, ready, closed) in [
        (Stall::UntilMovedUp(36), true, true, true),
        (Stall::UntilMovedUp(36), true, false, false),
        // Without a known post below the new ones the scan stays open.
        (Stall::Always(36), true, true, false),
        (Stall::Always(36), false, true, false),
        (Stall::Always(72), false, true, true),
    ] {
        let mut page = Page::new(feed.clone(), 12);
        page.stall = stall;
        page.names = names.then_some(feed.len());
        let mut world = World::new(page, Server::knowing(&known));
        world.ready = ready;
        let work = world.scan().await.unwrap();
        assert_eq!(work.coverage_closed, closed);
        let seen = world.server().seen.len();
        match stall {
            Stall::Always(at) => assert_eq!(seen, at),
            _ => assert!(seen == feed.len() || (ready && seen > 60)),
        }
    }
}

#[tokio::test]
async fn a_first_pass_that_stops_early_is_walked_again() {
    // Later scans stop at the newest posts, so nothing below a false end is found again.
    for (stall, names, seen, loads) in [
        (Stall::UntilReloaded(36), Some(160), 160, 1),
        // The last load failed.
        (Stall::UntilReloaded(156), Some(160), 160, 1),
        (Stall::Never, Some(163), 160, 0),
        (Stall::Never, Some(168), 160, 1),
        // Without a number every end is doubtful.
        (Stall::Never, None, 160, 1),
        // The second walk went deeper, so its end needs a third.
        (Stall::UntilReloaded(36), None, 160, 2),
        // The profile names posts that it does not show. The same end twice settles it.
        (Stall::Never, Some(200), 160, 1),
    ] {
        let mut page = Page::new(tiles("Post", 160), 12);
        page.stall = stall;
        page.keep = Some(900.0);
        page.names = names;
        let mut world = World::new(page, Server::default());
        world.ready = false;
        let work = world.scan().await.unwrap();
        assert!(work.reached_end && !work.passes[0].coverage_incomplete);
        assert_eq!(world.server().seen.len(), seen);
        assert_eq!(world.page().loads, loads);
        let server = world.server();
        if names == Some(200) {
            assert_eq!(server.events.len(), 1);
            assert_eq!(
                server.events[0]["event_type"],
                "full_pass_below_shown_count"
            );
            assert_eq!(
                server.events[0]["payload"],
                json!({"shown":200,"found":160,"last_shortcode":"Post159"})
            );
        } else {
            assert!(server.events.is_empty());
        }
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}
/// Posts arrive, disappear, are pinned or cannot be read. Some scans are given up.
#[tokio::test]
async fn random_histories_miss_no_post() {
    let mut stopped = 0;
    for seed in 1..=24_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let per_load = [12, 24, 48][random.below(3)];
        let known = tiles("Old", 120 + random.below(150));
        let mut feed = known.clone();
        let mut server = Server::knowing(&known);
        for at in 0..random.below(4) {
            let at = at * 7 + random.below(7);
            feed[at].member = false;
            server.skipped.insert(feed[at].code.clone());
        }
        let world = World::new(Page::new(Vec::new(), per_load), server);
        for run in 0..5 {
            for new in 0..random.below(40) {
                feed.insert(0, tile(format!("Run{run}New{new}")));
            }
            for _ in 0..random.below(4) {
                feed.remove(random.below(feed.len()));
            }
            let mut shown = feed.clone();
            for at in 0..random.below(4) {
                let mut post = shown.remove(at + random.below(shown.len() - at));
                post.pin = "pinned";
                shown.insert(at, post);
            }
            let mut page = Page::new(shown.clone(), per_load);
            page.keep = [None, Some(0.0), Some(900.0)][random.below(3)];
            *world.page() = page;
            let work = world.scan().await.unwrap();
            assert!(work.coverage_closed, "seed {seed}");
            stopped += usize::from(!work.reached_end);
            if random.below(4) == 0 {
                // The job ended before its coverage counted.
                continue;
            }
            let mut server = world.server();
            let seen: Vec<_> = server.seen.keys().cloned().collect();
            server.covered.extend(seen);
            for post in &shown {
                assert!(
                    server.covered.contains(&post.code),
                    "seed {seed}, run {run}: {} was missed",
                    post.code
                );
            }
        }
    }
    assert!(stopped > 100, "{stopped} of 120 stopped before the end");
}
