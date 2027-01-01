//! What a scan covers, and which posts the next one gets.
use super::*;

/// The table of core/src/collection/coverage.rs, asked of the server.
pub(super) async fn the_server_checks_the_stop_rule(world: &World) {
    let runs = |parts: &[(char, usize)]| -> String {
        parts
            .iter()
            .map(|(kind, count)| kind.to_string().repeat(*count))
            .collect()
    };
    for (at, (why, kinds, closes)) in [
        ("fewer than 24 loaded", runs(&[('c', 23)]), false),
        ("24 loaded, all covered", runs(&[('c', 24)]), true),
        ("last 12 covered", runs(&[('n', 12), ('c', 12)]), true),
        ("only 11 covered", runs(&[('n', 13), ('c', 11)]), false),
        ("a pin is not known", runs(&[('u', 1), ('c', 30)]), false),
        (
            "a new post inside the last 12",
            runs(&[('c', 20), ('n', 1), ('c', 11)]),
            false,
        ),
        (
            "a new post directly before the last 12",
            runs(&[('c', 20), ('n', 1), ('c', 12)]),
            true,
        ),
        (
            "pinned posts do not count",
            runs(&[('p', 3), ('n', 10), ('c', 11)]),
            false,
        ),
        (
            "pinned covered posts between the 12",
            runs(&[('n', 12), ('c', 6), ('p', 2), ('c', 6)]),
            true,
        ),
        (
            "a pinned new post after the first of the 12",
            runs(&[('n', 12), ('c', 6), ('P', 1), ('c', 6)]),
            false,
        ),
        (
            "a pinned new post at the top",
            runs(&[('P', 1), ('c', 24)]),
            true,
        ),
        ("the last post is new", runs(&[('c', 30), ('n', 1)]), false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut profile = world.profile(&format!("table_{at}")).await;
        let mut feed = posts(&format!("Table{at}x"), kinds.len());
        for (post, kind) in feed.iter_mut().zip(kinds.chars()) {
            post.pin = match kind {
                'p' | 'P' => Pin::Pinned,
                'u' => Pin::Unknown,
                _ => Pin::Unpinned,
            };
        }
        let known: Vec<_> = feed
            .iter()
            .zip(kinds.chars())
            .filter(|(_, kind)| "cpu".contains(*kind))
            .map(|(post, _)| post.clone())
            .collect();
        assert_eq!(profile.run(&known).await.mode, "bootstrap", "{why}");
        let claim = profile.claim(Uuid::new_v4()).await;
        assert_eq!(claim.head_sync.bootstrap_status.as_str(), "ready", "{why}");
        assert_eq!(covered(&claim), Some(codes(&known)), "{why}");
        let scan = json!({"mode":"head","pass_number":1,"reload_id":null,"batch_sequence":1,"final_batch":true,"reached_end":false,"coverage_incomplete":false});
        let state = profile.send(&claim, scan, &feed).await;
        assert_eq!(state.is_ok(), closes, "{why}");
        profile.give_up(&claim).await;
    }
}

pub(super) async fn an_interrupted_scan_covers_nothing(world: &World) {
    let mut profile = world.profile("interrupted").await;
    let feed = posts("Stop", 60);
    let campaign = Uuid::new_v4();
    for (until, mode) in [
        (Until::Loading, "bootstrap"),
        (Until::Worked(20), "continued"),
    ] {
        let run = profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(run.mode, mode);
        assert_eq!(covered(&run.claim), Some(HashSet::new()));
    }
    let run = profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert_eq!(run.loaded, 60);
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    // Nothing to collect: one look at the top is enough.
    assert_eq!(profile.run(&feed).await.loaded, 24);
    // A scan that closed and then stopped leaves the posts it did not open to the next job,
    // which gets them without the list. So they are known, too.
    let mut grown = posts("StopNew", 10);
    for post in &mut grown {
        post.published += Duration::days(30);
    }
    grown.extend(feed.clone());
    let campaign = Uuid::new_v4();
    let run = profile
        .run_on(campaign, 12, Until::Worked(3), || grown.clone())
        .await;
    assert_eq!(run.mode, "head");
    let claim = profile.claim(campaign).await;
    assert_eq!(covered(&claim), Some(codes(&grown)));
    profile.give_up(&claim).await;
    let run = profile.run(&grown).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(profile.handled, codes(&grown));
}

/// The app was closed while it read the list. The next run opens what was found, then reads
/// the list from the top, and only its end covers the posts.
pub(super) async fn a_list_without_an_end_gives_its_posts(world: &World) {
    let mut profile = world.profile("open_list").await;
    profile.skips.insert("Open0001".into());
    let feed = posts("Open", 60);
    let campaign = Uuid::new_v4();
    let found: Vec<_> = feed[..30].iter().map(|post| post.code.clone()).collect();
    let run = profile
        .run_on(campaign, 12, Until::Loading, || feed.clone())
        .await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 60));
    assert!(profile.handled.is_empty());
    for opened in [5, 30, 30] {
        // Closed again and again before the list is read once more.
        let run = profile
            .run_on(campaign, 12, Until::Worked(opened), || feed.clone())
            .await;
        let checkpoint = run.claim.resume_discovery.as_ref().unwrap();
        assert!(!checkpoint.reached_end && checkpoint.passes.is_empty());
        assert!(checkpoint.state == ResumeDiscoveryMode::Refresh);
        assert_eq!(covered(&run.claim), Some(HashSet::new()));
        assert_eq!(run.claim.head_sync.bootstrap_status.as_str(), "partial");
    }
    assert_eq!(profile.handled, found.into_iter().collect());
    // Another browser on the same computer reads from the top.
    profile.reads_anew = true;
    let claim = profile.claim(campaign).await;
    assert!(claim.resume_discovery.is_none());
    let mut body = lease(&claim);
    body["limit"] = json!(200);
    body["post_skips"] = json!(true);
    let refused = world
        .jobs
        .job_worklist(
            claim.job_id,
            world.agent.id,
            &JobWorklistRequest::decode(body).unwrap(),
        )
        .await;
    assert!(refused.is_err());
    profile.release(&claim).await;
    profile.reads_anew = false;
    let run = profile
        .run_on(campaign, 12, Until::Loading, || feed.clone())
        .await;
    assert!(run.claim.resume_discovery.is_none());
    let run = profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 60));
    assert_eq!(profile.handled, codes(&feed));
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
}

pub(super) async fn a_skipped_post_is_covered(world: &World) {
    let mut profile = world.profile("skipped").await;
    let feed = posts("Skip", 80);
    // Every other post, so that the rule before could not find its marks.
    profile.skips = feed.iter().step_by(2).map(|p| p.code.clone()).collect();
    profile.run(&feed).await;
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    let run = profile.run(&feed).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
}

pub(super) async fn a_post_after_the_cutoff_is_collected_next(world: &World) {
    let mut profile = world.profile("cutoff").await;
    let old = posts("Cutoff", 40);
    profile.run(&old).await;
    let mut feed = old.clone();
    // Published after the claim, so after the cutoff, and seen by the closing scan.
    profile
        .run_on(Uuid::new_v4(), 12, Until::Done, || {
            feed.insert(
                0,
                Post {
                    code: "CutoffLate".into(),
                    pin: Pin::Unpinned,
                    published: Utc::now(),
                },
            );
            feed.clone()
        })
        .await;
    assert!(!profile.handled.contains("CutoffLate"));
    assert_eq!(profile.next().await, ("ready".into(), codes(&old)));
    let run = profile.run(&feed).await;
    assert_eq!(run.mode, "head");
    assert!(profile.handled.contains("CutoffLate"));
    assert_eq!(profile.next().await.1, codes(&feed));
}

pub(super) async fn a_post_limit_leaves_no_gap(world: &World) {
    let mut profile = world.profile("limited").await;
    let feed = posts("Limit", 50);
    profile.overrides(json!({"run":{"post_limit":20}})).await;
    // The list is read once to its end. What the limit leaves comes to the next jobs without it.
    for (mode, loaded, handled) in [("bootstrap", 50, 20), ("head", 24, 40), ("head", 24, 50)] {
        let run = profile.run(&feed).await;
        assert_eq!((run.mode, run.loaded), (mode, loaded));
        assert_eq!(profile.handled.len(), handled);
        // Of the others no page is opened for nothing.
        assert_eq!(std::mem::take(&mut profile.unopened).len(), 50 - handled);
        assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    }
    // More new posts than the limit.
    let mut newer = posts("Newer", 30);
    for post in &mut newer {
        post.published += Duration::days(30);
    }
    let grown = [newer.clone(), feed.clone()].concat();
    // Stopped before the limit was reached: the other new ones wait as well.
    let campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Worked(5), || grown.clone())
        .await;
    let claim = profile.claim(campaign).await;
    assert_eq!(covered(&claim), Some(codes(&grown)));
    profile.give_up(&claim).await;
    // Of a job that was given up, its five come once more: only its end makes posts complete.
    for left in [10, 0] {
        let run = profile.run(&grown).await;
        assert_eq!((run.mode, run.loaded), ("head", 24));
        assert_eq!(std::mem::take(&mut profile.unopened).len(), left);
    }
    assert!(profile.handled.is_superset(&codes(&newer)));
    assert_eq!(profile.next().await.1, codes(&grown));
}

/// The posts that the second scan of a job adds do not undo its first one. A job is scanned twice
/// when its next run uses another browser.
pub(super) async fn a_limited_job_scans_twice(world: &World) {
    for (name, known) in [("twice_new", 60), ("twice_first", 0)] {
        let mut profile = world.profile(name).await;
        let mut feed = posts(&name.replace('_', "-"), 90);
        if known > 0 {
            profile.run(&feed[90 - known..]).await;
        }
        profile.overrides(json!({"run":{"post_limit":100}})).await;
        let campaign = Uuid::new_v4();
        let until = if known > 0 {
            Until::Worked(90)
        } else {
            Until::Closed
        };
        profile.run_on(campaign, 12, until, || feed.clone()).await;
        let mut late = feed[0].clone();
        late.code = format!("{name}Late");
        late.published += Duration::days(1);
        feed.insert(0, late);
        profile.reads_anew = true;
        let run = profile
            .run_on(campaign, 24, Until::Done, || feed.clone())
            .await;
        assert_eq!((run.mode, run.loaded), ("head", 24), "{name}");
        assert_eq!(profile.handled, codes(&feed), "{name}");
    }
}

pub(super) async fn a_date_range_can_move(world: &World) {
    let mut profile = world.profile("range").await;
    let feed = posts("Range", 100);
    let zone = |post: &Post| {
        world
            .config
            .publication_date(&post.published)
            .unwrap()
            .to_string()
    };
    let range = |from: usize, to: usize| json!({"selection":{"date_from":zone(&feed[from]),"date_to":zone(&feed[to])}});
    let newer_than = |at: usize| -> Vec<Post> {
        let day = zone(&feed[at]);
        feed.iter().filter(|p| zone(p) > day).cloned().collect()
    };
    profile.overrides(range(50, 0)).await;
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
    assert!(profile.handled.len() < 60);
    // Older posts are covered as long as this start applies.
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));

    // The start moves back. An interrupted full pass does not end that.
    profile.overrides(range(90, 0)).await;
    let (status, known) = profile.next().await;
    assert_eq!(status, "partial");
    assert!(known.contains(&feed[99].code) && !known.contains(&feed[80].code));
    let campaign = Uuid::new_v4();
    let run = profile
        .run_on(campaign, 12, Until::Worked(3), || feed.clone())
        .await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 100));
    let claim = profile.claim(campaign).await;
    assert_eq!(claim.head_sync.bootstrap_status.as_str(), "partial");
    profile.give_up(&claim).await;
    let mut limited = range(90, 0);
    limited["run"] = json!({"post_limit":5});
    profile.overrides(limited).await;
    // One that left posts out because of the limit does: the next job has them.
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
    assert_eq!(profile.next().await.0, "ready");
    profile.overrides(range(90, 0)).await;
    assert_eq!(profile.run(&feed).await.mode, "head");
    assert!(profile.handled.is_superset(&codes(&feed[..88])));
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));

    // Later, narrower ranges still leave the older posts covered. Without a range they
    // are not.
    profile.overrides(range(20, 0)).await;
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    // One that closed a scan may have left out new posts between two covered ones.
    assert_eq!(profile.run(&feed).await.mode, "head");
    profile.overrides(range(90, 0)).await;
    assert_eq!(profile.next().await.0, "partial");
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
    assert_eq!(profile.next().await.0, "ready");
    profile.overrides(json!({})).await;
    assert_eq!(profile.next().await.0, "partial");
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
    assert_eq!(profile.handled, codes(&feed));
    assert_eq!(profile.next().await.0, "ready");

    // Posts after the end of the range stay new.
    let mut profile = world.profile("range_end").await;
    profile.published = feed.iter().map(|p| (p.code.clone(), p.published)).collect();
    profile.overrides(range(99, 30)).await;
    profile.run(&feed).await;
    let late = codes(&newer_than(30));
    let (status, known) = profile.next().await;
    assert_eq!(status, "ready");
    assert_eq!(known, &codes(&feed) - &late);
    profile
        .overrides(json!({"selection":{"date_from":zone(&feed[99]),"date_to":"2030-01-01"}}))
        .await;
    let run = profile.run(&feed).await;
    assert_eq!(run.mode, "head");
    assert_eq!(profile.handled, codes(&feed));
}

pub(super) async fn a_requested_full_pass_is_repeated_until_one_closes(world: &World) {
    let mut profile = world.profile("requested").await;
    let feed = posts("Asked", 40);
    profile.run(&feed).await;
    for until in [Until::Worked(0), Until::FirstPass] {
        world.activate(true).await;
        let campaign = Uuid::new_v4();
        let run = profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(run.mode, "full_rescan");
        let claim = profile.claim(campaign).await;
        profile.give_up(&claim).await;
        world.activate(false).await;
        assert_eq!(profile.next().await.0, "partial");
    }
    let run = profile.run(&feed).await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 40));
    assert_eq!(profile.next().await.0, "ready");
    world.activate(true).await;
    assert_eq!(profile.run(&feed).await.mode, "full_rescan");
    world.activate(false).await;
    assert_eq!(profile.next().await.0, "ready");
}

/// A finished post is not opened to learn its date, which many of 2026 do not have: neither when a
/// list shows it, nor when a job has it on its list already. One that is not whole is opened, and so
/// is one that lost a photo.
pub(super) async fn a_finished_post_without_a_date_stays_closed(world: &World) {
    let mut profile = world.profile("undated").await;
    let feed = posts("Undated", 40);
    let finish = async |codes: &[String]| {
        sqlx::query("INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at)
             SELECT id,1,'video','video','skipped_video',false,0,'x','x' FROM library.posts WHERE shortcode=ANY($1) ON CONFLICT DO NOTHING")
            .bind(codes).execute(&world.pool).await.unwrap();
        sqlx::query("UPDATE library.posts SET status='complete',carousel_complete=true,expected_assets=1,completed_at='2026-10-13T02:00:00+00:00',published_at_utc=NULL,publication_calendar_date=NULL WHERE shortcode=ANY($1)")
            .bind(codes).execute(&world.pool).await.unwrap();
    };
    let of = |range: std::ops::Range<usize>| -> Vec<String> {
        feed[range].iter().map(|post| post.code.clone()).collect()
    };
    let campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Loading, || feed.clone())
        .await;
    // The first ones are on the list of the job already. The others come to it finished.
    sqlx::query("INSERT INTO library.posts SELECT (jsonb_populate_record(p,jsonb_build_object('id',nextval(pg_get_serial_sequence('library.posts','id')),'shortcode',code,'canonical_url','https://www.instagram.com/p/'||code||'/'))).* FROM library.posts p, unnest($2::text[]) code WHERE p.shortcode=$1")
        .bind(&feed[0].code).bind(of(30..36)).execute(&world.pool).await.unwrap();
    finish(&of(0..10)).await;
    finish(&of(30..36)).await;
    // Of these a slide is missing, and a photo is to be taken again.
    sqlx::query("UPDATE library.posts SET expected_assets=2 WHERE shortcode=$1")
        .bind(&feed[3].code)
        .execute(&world.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE library.job_posts SET discovery_disposition='missing_photo' WHERE post_id=(SELECT id FROM library.posts WHERE shortcode=$1)")
        .bind(&feed[4].code).execute(&world.pool).await.unwrap();
    let claim = profile.claim(campaign).await;
    let undecided: Vec<String> = sqlx::query_scalar("SELECT p.shortcode FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE t.job_id=$1 AND t.job_state='discovered' AND p.status='complete' ORDER BY 1")
        .bind(claim.job_id).fetch_all(&world.pool).await.unwrap();
    assert_eq!(undecided, [feed[3].code.clone(), feed[4].code.clone()]);
    profile.release(&claim).await;
    // So that the post can be read again as a whole.
    sqlx::query("UPDATE library.posts SET expected_assets=NULL,carousel_complete=false WHERE shortcode=ANY($1)")
        .bind([feed[3].code.clone(), feed[4].code.clone()].as_slice()).execute(&world.pool).await.unwrap();
    let run = profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert_eq!(run.claim.job_id, claim.job_id);
    let mut opened = codes(&feed);
    for code in [&of(0..3)[..], &of(5..10), &of(30..36)].concat() {
        opened.remove(&code);
    }
    assert_eq!(profile.handled, opened);
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    // Two readings of the whole list agree about them too.
    profile.handled.clear();
    finish(&of(0..40)).await;
    world.activate(true).await;
    let run = profile.run(&feed).await;
    world.activate(false).await;
    assert_eq!((run.mode, run.loaded), ("full_rescan", 40));
    assert!(profile.handled.is_empty());
}

/// A limit that is set holds for a full rescan as well. It ends with the posts that it left,
/// also with one that was published after it began, and the next job takes them.
pub(super) async fn a_full_rescan_with_a_limit_ends_and_leaves_the_rest(world: &World) {
    let mut profile = world.profile("visit_rescan_limit").await;
    let mut feed = dated_posts(Utc::now() - Duration::days(30), Duration::hours(1), 50);
    profile.overrides(json!({"run":{"post_limit":30}})).await;
    world.activate(true).await;
    let run = profile
        .run_on(Uuid::new_v4(), 12, Until::Done, || {
            feed.splice(
                0..0,
                dated_posts(Utc::now() + Duration::milliseconds(5), Duration::zero(), 1),
            );
            feed.clone()
        })
        .await;
    world.activate(false).await;
    assert_eq!((run.mode, profile.opened.len()), ("full_rescan", 30));
    profile.run(&feed).await;
    assert_eq!(profile.opened.len(), 51);
    assert_eq!(profile.handled, codes(&feed));
}

/// A date outside of the range that applies is known after the first look.
pub(super) async fn old_dates_are_opened_once(world: &World) {
    let mut profile = world.profile("visit_range").await;
    profile.visits = true;
    let feed = old_posts(120);
    let day = |at: usize| {
        let published = &feed[at].published;
        world
            .config
            .publication_date(published)
            .unwrap()
            .to_string()
    };
    profile
        .overrides(json!({"selection":{"date_from":day(59),"date_to":day(0)}}))
        .await;
    for opened in [50, 100, 120] {
        profile.run(&feed).await;
        assert_eq!(profile.opened.len(), opened);
    }
    assert_eq!(profile.handled, codes(&feed[..60]));
    profile.overrides(json!({})).await;
    for _ in 0..2 {
        profile.run(&feed).await;
    }
    assert_eq!(profile.opened.len(), 180);
    assert_eq!(profile.handled, codes(&feed));
}

/// A post that was published after the job began is for the next one.
pub(super) async fn a_post_of_the_next_visit_is_not_opened(world: &World) {
    let mut profile = world.profile("visit_late").await;
    profile.visits = true;
    let mut feed = old_posts(30);
    profile.run(&feed).await;
    profile
        .run_on(Uuid::new_v4(), 12, Until::Done, || {
            feed.splice(
                0..0,
                dated_posts(Utc::now() + Duration::milliseconds(5), Duration::zero(), 2),
            );
            feed.clone()
        })
        .await;
    assert_eq!(profile.opened.len(), 30);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    profile.run(&feed).await;
    once(&profile, &feed);
}
