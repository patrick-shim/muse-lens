//! A post whose page failed does not hold a job that is one visit: the server leaves it to the
//! next job when the job ends, unless the job has something of it.
use super::{others::World, *};

/// One visit to these posts. The author of `UnreadPost` cannot be read, so its page fails for now.
async fn visited(codes: &[&'static str], visit: bool, refused: bool) -> (World, Result<()>) {
    let world = World::new(codes);
    {
        let mut server = world.server(0);
        server.job.visit_contract = visit.then_some(1);
        server.refuses_end = refused;
    }
    let (done, _) = world.runs().await;
    (world, done)
}
/// What the app hears at the end of the run, and of the posts of the profile.
fn heard(world: &World) -> ((u64, u64, u64), Value) {
    let summary = world.summary.lock().unwrap();
    let of = |name: &str| summary.get(name).copied().unwrap_or_default();
    let counted = (of("posts"), of("posts_left"), of("posts_deferred"));
    (counted, world.last.lock().unwrap().clone())
}

#[tokio::test]
async fn a_visit_with_a_post_whose_page_failed_ends_well_and_leaves_that_post() {
    let (world, done) = visited(&["UnreadPost", "FirstPost", "SecondPost"], true, false).await;
    done.unwrap();
    let server = world.server(0);
    assert_eq!(server.asked_of("UnreadPost"), ["resume", "defer"]);
    assert_eq!(server.sealed, ["FirstPost", "SecondPost"]);
    // The job was ended, and not given back.
    assert_eq!((server.state, server.ends_asked), ("succeeded", 1));
    assert!(server.reasons.is_empty());
    let (counted, last) = heard(&world);
    assert_eq!(counted, (2, 1, 0));
    // The window counts the posts of the visit, and all of them are done.
    assert_eq!(last["phase"], "completed");
    assert_eq!(last["posts_left"], 1);
    assert_eq!(last["posts_deferred"], 0);
    assert_eq!(
        (&last["posts_processed"], &last["scope_total"]),
        (&json!(2), &json!(2))
    );
}

/// The visit had nothing else to do.
#[tokio::test]
async fn a_visit_with_nothing_but_a_post_whose_page_failed_ends_well() {
    let (world, done) = visited(&["UnreadPost"], true, false).await;
    done.unwrap();
    assert_eq!(world.server(0).state, "succeeded");
    let (counted, last) = heard(&world);
    assert_eq!(counted, (0, 1, 0));
    assert_eq!(last["phase"], "completed");
    assert_eq!(
        (&last["posts_left"], &last["scope_total"]),
        (&json!(1), &json!(0))
    );
}

/// The job has something of the post, so the server does not leave it. Nothing is then other than
/// in a job that is no visit.
#[tokio::test]
async fn a_visit_whose_end_the_server_refuses_ends_like_a_job_that_is_no_visit() {
    let codes = ["UnreadPost", "FirstPost", "SecondPost"];
    let (plain, as_ever) = visited(&codes, false, false).await;
    let (world, done) = visited(&codes, true, true).await;
    let (as_ever, done) = (as_ever.unwrap_err(), done.unwrap_err());
    assert_eq!(as_ever.kind, Kind::IncompleteWork, "{as_ever}");
    assert_eq!(done.kind, Kind::IncompleteWork, "{done}");
    assert_eq!(done.to_string(), as_ever.to_string());
    assert_eq!(done.situation(), as_ever.situation());
    // A job that is no visit does not even ask for its end.
    assert_eq!(
        (plain.server(0).ends_asked, world.server(0).ends_asked),
        (0, 1)
    );
    for world in [&plain, &world] {
        let server = world.server(0);
        assert_eq!(server.state, "queued");
        assert_eq!(server.reasons, ["deferred_acquisition_errors"]);
        assert_eq!(server.sealed, ["FirstPost", "SecondPost"]);
    }
    let ((counted, last), (counted_as_ever, last_as_ever)) = (heard(&world), heard(&plain));
    assert_eq!(counted, counted_as_ever);
    assert_eq!(counted, (0, 0, 0));
    assert_eq!(last, last_as_ever);
    assert_eq!(last["phase"], "posts");
    assert_eq!(
        (&last["posts_deferred"], &last["scope_total"]),
        (&json!(1), &json!(3))
    );
    assert!(last.get("posts_left").is_none());
}

/// The page failed once too often, and the server skipped the post without a word. The visit goes
/// on from a list that was read before, which the app compares once more at the end.
#[tokio::test]
async fn a_visit_ends_well_when_the_server_gives_up_the_post_whose_page_failed() {
    let world = World::new(&["UnreadPost", "FirstPost"]);
    {
        let mut server = world.server(0);
        server.job.visit_contract = Some(1);
        server.job.resume_discovery = Some(super::others::listed("finalize"));
        (server.closed, server.gives_up) = (false, true);
    }
    world.runs().await.0.unwrap();
    assert_eq!(world.server(0).state, "succeeded");
    let (counted, last) = heard(&world);
    // It is skipped, and so neither left to the next visit nor open.
    assert_eq!(counted, (1, 0, 0));
    assert_eq!(last["phase"], "completed");
    assert_eq!(
        (&last["acquisition_skipped_count"], &last["scope_total"]),
        (&json!(1), &json!(2))
    );
}

/// The same in a run that skips another post itself, and so reads the list again on its way. It is
/// no visit: of a post that was given up no job waits for another run.
#[tokio::test]
async fn a_post_that_the_server_gives_up_disturbs_no_other_skip() {
    for visit in [None, Some(1)] {
        let world = World::new(&["UnreadPost", "SkippedPost", "FirstPost"]);
        {
            let mut server = world.server(0);
            server.job.visit_contract = visit;
            server.gives_up = true;
        }
        world.runs().await.0.unwrap();
        assert_eq!(world.server(0).state, "succeeded");
        let (counted, last) = heard(&world);
        assert_eq!(counted, (1, 0, 0));
        assert_eq!(last["phase"], "completed");
        assert_eq!(
            (&last["acquisition_skipped_count"], &last["scope_total"]),
            (&json!(2), &json!(3))
        );
    }
}

/// The visit has its share after the first post that it took.
#[tokio::test]
async fn a_visit_leaves_a_post_whose_page_failed_beside_those_over_its_share() {
    let codes = ["UnreadPost", "FirstPost", "LeftA", "LeftB"];
    let (world, done) = visited(&codes, true, false).await;
    done.unwrap();
    let server = world.server(0);
    assert_eq!(server.state, "succeeded");
    assert_eq!(server.sealed, ["FirstPost"]);
    assert_eq!(server.asked_of("LeftA"), ["resume"]);
    assert!(server.asked_of("LeftB").is_empty());
    let (counted, last) = heard(&world);
    assert_eq!(counted, (1, 3, 0));
    assert_eq!(last["phase"], "completed");
    assert_eq!(
        (&last["posts_left"], &last["scope_total"]),
        (&json!(3), &json!(1))
    );
}

/// Whatever the server says of the end: a job that is no visit waits for such a post.
#[tokio::test]
async fn a_post_whose_page_failed_is_only_left_by_a_visit() {
    let outcome = |deferred, limited| PostOutcome {
        deferred,
        limited,
        ..Default::default()
    };
    let (visit, plain) = {
        let mut visit = job(Uuid::new_v4());
        visit.visit_contract = Some(1);
        (visit, job(Uuid::new_v4()))
    };
    let (failed, over, taken) = (
        outcome(true, false),
        outcome(false, true),
        outcome(false, false),
    );
    assert!(Runner::is_left(&visit, &failed) && Runner::is_left(&visit, &over));
    assert!(!Runner::is_left(&visit, &taken));
    for post in [&failed, &over, &taken] {
        assert!(!Runner::is_left(&plain, post));
    }
    assert!(Runner::holds(&plain, &failed) && !Runner::holds(&visit, &failed));
    assert!(!Runner::holds(&plain, &over) && !Runner::holds(&plain, &taken));
}
