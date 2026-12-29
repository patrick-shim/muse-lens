//! When the end of the list counts as the end of the profile.
use super::*;

#[tokio::test]
async fn an_earlier_end_does_not_confirm_a_doubtful_one() {
    // The page stops at another post each time, always before the end of the profile.
    let mut page = Page::new(tiles("Post", 160), 12);
    page.stall = Stall::Always(60);
    page.before_read = Box::new(|page| {
        page.stall = Stall::Always([60, 36, 48, 24][page.loads % 4]);
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed && work.passes[0].coverage_incomplete);
    assert!(world.server().events.is_empty());
    assert_eq!(world.page().loads, 3);
}

#[tokio::test]
async fn two_short_walks_do_not_confirm_each_other() {
    // The first walk went to 36 posts, so none of the ends at 12 can be true.
    let mut page = Page::new(tiles("Post", 160), 12);
    page.before_read = Box::new(|page| {
        page.stall = Stall::Always(if page.loads == 0 { 36 } else { 12 });
    });
    let mut world = World::new(page, Server::default());
    world.ready = false;
    let work = world.scan().await.unwrap();
    assert!(work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn known_posts_that_are_all_pinned_do_not_prove_the_end() {
    let mut pinned = tiles("Known", 3);
    for post in &mut pinned {
        post.pin = "pinned";
    }
    let mut page = Page::new([pinned, tiles("New", 60)].concat(), 12);
    page.stall = Stall::Always(36);
    let world = World::new(page, Server::knowing(&tiles("Known", 3)));
    assert!(!world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_known_last_post_needs_no_further_moves() {
    let known = tiles("Known", 15);
    let mut moves = Vec::new();
    for names in [15, 20] {
        let mut page = Page::new(known.clone(), 12);
        page.names = Some(names);
        let world = World::new(page, Server::knowing(&known));
        assert!(world.scan().await.unwrap().coverage_closed);
        moves.push(world.page().moves);
    }
    assert_eq!(moves[0], moves[1]);
}

#[tokio::test]
async fn an_older_server_does_not_keep_the_scan_open() {
    let mut page = Page::new(tiles("Post", 160), 12);
    page.names = Some(200);
    let mut world = World::new(page, Server::knowing(&tiles("Post", 160)));
    world.sends_covered = false;
    assert!(world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_refused_note_does_not_end_the_job() {
    let mut page = Page::new(tiles("Post", 160), 12);
    page.names = Some(200);
    let mut world = World::new(page, Server::default());
    world.ready = false;
    world.server().refuse_events = true;
    let work = world.scan().await.unwrap();
    assert!(work.reached_end && !work.passes[0].coverage_incomplete);
}

#[tokio::test]
async fn an_old_post_with_a_misread_pin_does_not_prove_the_end() {
    for pin in ["unknown", "unpinned"] {
        let known = tiles("Known", 100);
        let mut first = known[50].clone();
        first.pin = pin;
        let feed = [vec![first], tiles("New", 60), known.clone()].concat();
        let mut page = Page::new(feed, 12);
        page.stall = Stall::Always(36);
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(!work.coverage_closed, "{pin}");
        assert!(work.passes[0].coverage_incomplete, "{pin}");
    }
}

#[tokio::test]
async fn a_small_profile_closes_when_the_count_is_off_by_one() {
    let mut pinned = tiles("Known", 3);
    for post in &mut pinned {
        post.pin = "pinned";
    }
    let mut page = Page::new([pinned, tiles("New", 10)].concat(), 12);
    page.names = Some(14);
    let world = World::new(page, Server::knowing(&tiles("Known", 4)));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(work.shortcodes.len(), 10);
    assert_eq!(world.page().loads, 0);
}

#[tokio::test]
async fn a_scan_without_known_posts_closes_when_the_same_end_comes_twice() {
    // All known posts are gone. The number is off by more than usual, or far off.
    for (names, closed, loads) in [(Some(22), true, 1), (Some(40), false, 0), (None, false, 0)] {
        let mut page = Page::new(tiles("New", 15), 12);
        page.names = names;
        let world = World::new(page, Server::knowing(&tiles("Known", 40)));
        let work = world.scan().await.unwrap();
        assert!(work.reached_end);
        assert_eq!(work.coverage_closed, closed, "{names:?}");
        assert_eq!(world.page().loads, loads, "{names:?}");
    }
}

#[tokio::test]
async fn an_empty_list_of_known_posts_does_not_prove_the_end() {
    let mut page = Page::new(tiles("New", 160), 12);
    page.stall = Stall::Always(36);
    let world = World::new(page, Server::default());
    assert!(!world.scan().await.unwrap().coverage_closed);
}

#[tokio::test]
async fn a_read_during_a_scroll_does_not_keep_the_scan_open() {
    // The page reads 2 to 9 once each without a recognizable grid.
    let mut open = Vec::new();
    for bad in 2..10 {
        let known = tiles("Known", 200);
        let mut page = Page::new([tiles("New", 20), known.clone()].concat(), 12);
        page.unclear_read = Some(bad);
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.shortcodes.len() >= 12);
        if !work.coverage_closed {
            open.push(bad);
        }
    }
    println!("open after an unclear read: {open:?}");
    assert!(open.len() <= 2, "{open:?}");
}

#[tokio::test]
async fn other_posts_in_the_confirming_read_do_not_confirm_the_stop() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 24);
    page.before_read = Box::new(|page| {
        if page.reads == 2 {
            page.tiles.splice(0..0, tiles("Late", 24));
        }
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(!work.coverage_closed || world.server().seen.contains_key("Late0"));
}

#[tokio::test]
async fn a_refused_stop_is_asked_again_after_a_correction() {
    for late in [3, 6] {
        let known = tiles("Known", 200);
        let mut feed = known.clone();
        feed[5].member = false;
        let mut page = Page::new(feed, 24);
        page.before_read = Box::new(move |page| {
            if page.reads == late {
                page.tiles[5].member = true;
            }
        });
        let world = World::new(page, Server::knowing(&known));
        let work = world.scan().await.unwrap();
        assert!(work.coverage_closed && !work.reached_end, "read {late}");
        assert_eq!(world.server().refusals, 1, "read {late}");
        assert!(world.page().loaded < 100, "read {late}");
    }
}

#[tokio::test]
async fn one_read_without_a_clear_pin_changes_nothing() {
    let known = tiles("Known", 200);
    let feed = [tiles("New", 30), known.clone()].concat();
    let mut page = Page::new(feed, 12);
    page.keep = Some(0.0);
    page.before_read = Box::new(|page| {
        page.tiles[0].pin = if page.moves == 1 {
            "unknown"
        } else {
            "unpinned"
        };
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && !work.reached_end);
}

#[tokio::test]
async fn a_mark_that_never_settles_does_not_hold_the_scan() {
    let known = tiles("Known", 200);
    let mut page = Page::new(known.clone(), 48);
    page.before_read = Box::new(|page| {
        page.tiles[0].pin = if page.reads % 2 == 0 {
            "pinned"
        } else {
            "unpinned"
        };
    });
    let world = World::new(page, Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed);
    // A scroll looks a few times for a page that stands still, and then takes it as it is.
    let page = world.page();
    let (reads, moves) = (page.reads, page.moves);
    assert!(reads < 10 * moves, "{reads} reads in {moves} scrolls");
}

#[tokio::test]
async fn a_profile_whose_known_posts_are_gone_still_closes() {
    let known = tiles("Known", 40);
    let world = World::new(Page::new(tiles("New", 15), 12), Server::knowing(&known));
    let work = world.scan().await.unwrap();
    assert!(work.coverage_closed && work.reached_end);
    assert_eq!(work.shortcodes.len(), 15);
}

#[tokio::test]
async fn a_list_without_one_post_of_before_is_asked_about() {
    let list = |tiles| Page::new(tiles, 12);
    let before = || Server::knowing(&tiles("Known", 5));
    for rescan in [false, true] {
        let mut world = World::new(list(tiles("Other", 20)), before());
        (world.rescan, world.same_person) = (rescan, false);
        let error = world.scan().await.err().unwrap();
        assert_eq!(error.kind, Kind::ProfileReplaced);
        // The server heard of none, or their photos would be kept.
        assert!(world.server().seen.is_empty());
    }
    // One is enough, and two that are gone may have been deleted.
    let one = [tiles("Other", 20), tiles("Known", 1)].concat();
    for (list, server) in [
        (one, before()),
        (tiles("Other", 20), Server::knowing(&tiles("Known", 2))),
    ] {
        let mut world = World::new(Page::new(list, 12), server);
        world.same_person = false;
        assert!(world.scan().await.is_ok());
    }
}

#[tokio::test]
async fn posts_of_a_list_that_never_closed_tell_whose_the_profile_is() {
    let names = |count| {
        Some(
            tiles("Known", count)
                .iter()
                .map(|tile| tile.code.clone())
                .collect(),
        )
    };
    for (ready, open_list) in [(true, false), (false, true)] {
        let mut world = World::new(Page::new(tiles("Other", 400), 12), Server::default());
        (world.ready, world.open_list, world.same_person) = (ready, open_list, false);
        world.known = names(5);
        let error = world.scan().await.err().unwrap();
        assert_eq!(error.kind, Kind::ProfileReplaced);
        assert!(world.server().seen.is_empty());
        assert!(world.first.lock().unwrap().is_empty());
    }
    // They do not say where a scan may stop.
    let mine = [tiles("New", 2), tiles("Known", 90)].concat();
    let mut world = World::new(Page::new(mine, 24), Server::default());
    (world.same_person, world.known) = (false, names(90));
    assert!(world.scan().await.unwrap().reached_end);
    assert_eq!(world.server().seen.len(), 92);
    // The owner deleted what the closed lists covered. The posts since then tell the same.
    let mut world = World::new(Page::new(tiles("Known", 90), 24), Server::default());
    (world.same_person, world.known) = (false, names(90));
    world.server().covered = tiles("Gone", 3).into_iter().map(|tile| tile.code).collect();
    assert!(world.scan().await.is_ok());
    // An earlier server sends none, and two may have been deleted.
    for known in [None, names(2)] {
        let mut world = World::new(Page::new(tiles("New", 20), 12), Server::default());
        (world.same_person, world.known) = (false, known);
        assert!(world.scan().await.is_ok());
    }
}

/// The first posts of a new profile were saved, and then its name went to somebody else.
#[tokio::test]
async fn a_list_that_is_another_one_after_the_first_posts_is_asked_about() {
    let mut page = Page::new(tiles("Post", 400), 12);
    page.keep = Some(3.0 * VIEWPORT);
    let mut world = World::new(page, Server::default());
    (world.ready, world.open_list, world.same_person) = (false, true, false);
    world.meanwhile = |page| {
        page.tiles = tiles("Other", 200);
        page.names = Some(200);
    };
    let error = world.scan().await.err().unwrap();
    assert_eq!(error.kind, Kind::ProfileReplaced);
    assert_eq!(world.first.lock().unwrap().len(), 36);
    let server = world.server();
    assert!(server.seen.len() >= 36);
    assert!(server.seen.keys().all(|code| code.starts_with("Post")));
}
