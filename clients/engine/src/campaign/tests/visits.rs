//! A job that is one visit to a profile: the first post that the server leaves to the next job
//! ends the work on the posts, and the job is complete without the others.
use super::{
    remedies::{kept, nothing_left, online},
    unlisted::{Went, go_through_on},
    *,
};
use chrono::{DateTime, Duration};

fn visit() -> ClaimResponse {
    let mut job = job(Uuid::new_v4());
    job.visit_contract = Some(1);
    job
}
/// What the server says of a post before its page is opened.
fn known(id: i64, code: &str, action: &str) -> Reply {
    Reply::Json(
        200,
        json!({"shortcode":code,"post_id":id,"carousel_complete":false,"date_action":action,
            "expected_assets":null,"terminal_for_job":true,"slides":[]}),
    )
}
fn counts(job: &ClaimResponse) -> Reply {
    Reply::Json(
        200,
        json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"running",
            "browser_sealed":false,"terminal":false,
            "processing":{"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0}}),
    )
}
/// The code of a post that was made then, as the platform gives them.
fn code_of(made: DateTime<Utc>) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let number = (made.timestamp_millis() - 1_314_220_021_721) << 23;
    let letter = |at: u32| LETTERS[(number >> (6 * at)) as usize & 63] as char;
    (0..11).rev().map(letter).collect()
}
/// The posts that the server was asked about, in this order.
fn asked_about(went: &Went) -> Vec<&str> {
    let resumes = went.asked.iter().filter(|a| a.path.ends_with("/resume"));
    resumes
        .map(|a| a.path.rsplit('/').nth(1).unwrap())
        .collect()
}
fn left(went: &Went) -> Vec<&str> {
    let left = went.looked.posts.iter().filter(|(_, post)| post.limited);
    left.map(|(code, _)| code.as_str()).collect()
}

#[tokio::test]
async fn a_visit_ends_with_the_first_post_that_the_server_leaves() {
    let shown = ["Taken", "LeftA", "LeftB", "LeftC"];
    let went = go_through_on(visit(), (&shown, &[], &[]), 10, false, |job| {
        vec![
            known(1, "Taken", "outside_window"),
            counts(job),
            known(2, "LeftA", "deferred_limit"),
        ]
    })
    .await;
    went.result.as_ref().unwrap();
    // The server has left the others with the first one, so nobody asks for them.
    assert_eq!(asked_about(&went), ["Taken", "LeftA"]);
    assert!(went.opened.is_empty());
    assert_eq!(left(&went), ["LeftA", "LeftB", "LeftC"]);
    // None of them waits for a later run of this job, and none failed.
    assert!(went.looked.posts.values().all(|post| !post.deferred));
    assert_eq!(went.looked.row.failed, 0);
    let told = |route| went.asked.iter().any(|a| a.path.ends_with(route));
    assert!(!told("/defer") && !told("/skip"));
    // The visit has one post, and that one is done.
    assert_eq!(went.counted, Some((1, 1)));
}

/// A job that takes so many posts for another reason asks for each, as ever.
#[tokio::test]
async fn a_job_that_is_no_visit_asks_for_every_post() {
    let shown = ["Taken", "LeftA", "LeftB"];
    let went = go_through_on(job(Uuid::new_v4()), (&shown, &[], &[]), 10, false, |job| {
        let mut replies = vec![known(1, "Taken", "outside_window"), counts(job)];
        for (id, code) in [(2, "LeftA"), (3, "LeftB")] {
            replies.extend([known(id, code, "deferred_limit"), counts(job)]);
        }
        replies
    })
    .await;
    went.result.as_ref().unwrap();
    assert_eq!(asked_about(&went), shown);
    assert_eq!(left(&went), ["LeftA", "LeftB"]);
    assert_eq!(went.counted, Some((1, 3)));
}

/// The server leaves such a post whether the visit is full or not, and only the posts like it.
#[tokio::test]
async fn a_post_that_was_made_after_the_job_began_does_not_end_the_visit() {
    let job = visit();
    let began = job.scope.as_ref().unwrap().published_at_or_before.utc();
    let late = code_of(began + Duration::hours(1));
    let shown = [late.as_str(), "Taken", "LeftA", "LeftB"];
    let went = go_through_on(job, (&shown, &[], &[]), 10, false, |job| {
        vec![
            known(1, &late, "deferred_limit"),
            counts(job),
            known(2, "Taken", "outside_window"),
            counts(job),
            known(3, "LeftA", "deferred_limit"),
        ]
    })
    .await;
    went.result.as_ref().unwrap();
    assert_eq!(asked_about(&went), [late.as_str(), "Taken", "LeftA"]);
    assert_eq!(left(&went).len(), 3);
    assert_eq!(went.counted, Some((1, 1)));
}

/// The app was closed after the server had left the posts. The same job goes on: its first post
/// is one of those, and what an earlier run took stays taken.
#[tokio::test]
async fn a_visit_that_goes_on_after_it_was_full_ends_again_at_once() {
    let shown = ["LeftA", "Earlier", "LeftB"];
    let finished = ["Earlier".to_owned()];
    let went = go_through_on(visit(), (&shown, &finished, &[]), 10, false, |_| {
        vec![known(1, "LeftA", "deferred_limit")]
    })
    .await;
    went.result.as_ref().unwrap();
    assert_eq!(asked_about(&went), ["LeftA"]);
    assert_eq!(left(&went), ["LeftA", "LeftB"]);
    assert!(went.looked.posts.contains_key("Earlier"));
    assert_eq!(went.counted, Some((1, 1)));
}

/// More of the list is read while the posts are opened. What it shows after the visit is full is
/// left like the others, and the server hears of it with one question.
#[tokio::test]
async fn posts_that_the_list_shows_after_the_visit_is_full_are_left_too() {
    let shown = ["Taken", "LeftA", "LeftB"];
    let later = ["LaterA", "LaterB"];
    let went = go_through_on(visit(), (&shown, &[], &later), 10, false, |job| {
        vec![
            known(1, "Taken", "outside_window"),
            counts(job),
            known(2, "LeftA", "deferred_limit"),
            known(4, "LaterA", "deferred_limit"),
        ]
    })
    .await;
    went.result.as_ref().unwrap();
    assert_eq!(asked_about(&went), ["Taken", "LeftA", "LaterA"]);
    assert_eq!(left(&went).len(), 4);
    assert_eq!(went.counted, Some((1, 1)));
}

/// The job ends on the server as one without a limit does, and tells how many posts it took.
#[tokio::test]
async fn a_visit_that_left_posts_is_sealed_like_any_job() {
    for (job, taken, open) in [
        (visit(), 1, false),
        (visit(), 1, true),
        (job(Uuid::new_v4()), 3, false),
    ] {
        let root = private_fixture();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let (profile, models) = (
            job.profile.username.clone(),
            runtime().readiness.model_manifest,
        );
        journal
            .begin(job.campaign_id, Some(profile), &models)
            .unwrap();
        let ends = job.lease_expires_at.utc();
        journal
            .checkpoint(job.campaign_id, job.job_id, job.run_id, ends)
            .unwrap();
        let lease = json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at});
        let replies = vec![
            Reply::Json(200, lease),
            Reply::Json(200, json!({"status":"processing"})),
        ];
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let runner = checkpointed_runner(peer.client.clone(), journal.clone());
        let settings = Settings::fixture();
        let cancel = runner.cancel.clone();
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal,
            cancel,
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        let codes = ["Taken", "LeftA", "LeftB"];
        let discovered = discovery::Discovery {
            shown_total: 0,
            shortcodes: codes.map(Into::into).into(),
            membership_skip_candidates: Vec::new(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: Vec::new(),
            finished: Vec::new(),
            reached_end: !open,
            left: open,
            scope_total: 3,
            history_terminal: 0,
            coverage_closed: !open,
            unresolved_count: 0,
            passes: vec![],
        };
        let posts = [false, true, true].map(|limited| PostOutcome {
            limited,
            ..Default::default()
        });
        runner
            .complete_browser_work(
                &job,
                &settings,
                &lease,
                &discovered,
                &posts.iter().collect::<Vec<_>>(),
            )
            .await
            .unwrap();
        lease.stop().await.unwrap();
        let asked = peer.finish().await;
        assert!(asked[1].path.ends_with("/complete"));
        assert_eq!(asked[1].body["summary"]["processed"], taken);
        assert_eq!(asked[1].body["summary"]["discovered"], 3);
        // A server that lets no list open would not know the word.
        let said = asked[1].body.get("list_left");
        assert_eq!(said, open.then_some(&json!(true)));
    }
}

/// Only an app that collects its profiles in turn asks for a visit, and only where a job is
/// asked for.
#[tokio::test]
async fn only_a_visit_asks_for_a_job_that_is_one() {
    for visit in [false, true] {
        let (root, journal, job) = kept(false);
        journal.clear_job(job.campaign_id, job.job_id).unwrap();
        let peer = Peer::start(vec![online(), nothing_left()], Uuid::new_v4()).await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal);
        runner.visit = visit;
        let staging = root.path().join("staging");
        runner
            .campaign(None, None, &staging, None, true)
            .await
            .unwrap();
        let asked = peer.finish().await;
        let (greeting, claim) = (&asked[0], &asked[1]);
        assert!(greeting.path.ends_with("/heartbeat"));
        assert!(
            greeting.body["capabilities"]
                .get("visit_contracts")
                .is_none()
        );
        assert_eq!(claim.path, "/api/v1/jobs/claim");
        assert_eq!(claim.body["profile_username"], json!(job.profile.username));
        let said = claim.body["capabilities"].get("visit_contracts");
        assert_eq!(said, visit.then_some(&json!([1])));
        let said = claim.body["capabilities"].get("left_list_contracts");
        assert_eq!(said, visit.then_some(&json!([1])));
        // The server takes both, as it takes what the computer said of itself when it was added.
        let policy = serde_json::from_value(job.configuration.document["processing"].clone());
        let policy: muselens_core::photos::media::AnalysisPolicy = policy.unwrap();
        for capabilities in [&claim.body["capabilities"], &greeting.body["capabilities"]] {
            muselens_core::photos::processing::validate_capabilities(capabilities, &policy)
                .unwrap();
        }
    }
}

/// What the app hears at the end of a run.
#[tokio::test]
async fn posts_that_a_visit_leaves_are_counted_as_left_and_not_as_waiting() {
    let outcome = |limited, deferred| PostOutcome {
        limited,
        deferred,
        uploaded: 2,
        ..Default::default()
    };
    let posts = || {
        vec![
            outcome(false, false),
            outcome(true, false),
            outcome(true, false),
        ]
    };
    let count = |job: &ClaimResponse| {
        let root = private_fixture();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let mut runner = checkpointed_runner(
            ApiClient::loopback(([127, 0, 0, 1], 9).into(), Uuid::new_v4()),
            journal,
        );
        runner.count(job, posts());
        let of = |name: &str| runner.summary.get(name).copied().unwrap_or_default();
        (of("posts"), of("posts_left"), of("posts_deferred"))
    };
    assert_eq!(count(&visit()), (1, 2, 0));
    // A limit of another kind is as before: the app goes on with the same job.
    assert_eq!(count(&job(Uuid::new_v4())), (3, 0, 2));
}
