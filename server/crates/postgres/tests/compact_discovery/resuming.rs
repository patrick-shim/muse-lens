//! Every way in which a run ends early, and the run that comes after it: where it goes on in the
//! list, and which posts it opens. This is how it is today.
use super::*;

/// What an app of today says when it gives a job back. The server keeps it as a message only.
const REASONS: [&str; 18] = [
    "operator_requested",
    "cancel_requested",
    "app_was_cut_off",
    "computer_slept",
    "app_update",
    "server_update",
    "network_away",
    "storage_away",
    "instagram_rate_limit",
    "instagram_rate_limit_stopped",
    "shared_pace_limit",
    "shared_pace_rest",
    "person_check_unavailable",
    "profile_grid_route_refused",
    "consecutive_recoverable_post_failures",
    "deferred_acquisition_errors",
    "posts_unfinished",
    // A name that no server knows is one too.
    "anything_else",
];

#[derive(Clone, Copy, Debug)]
enum End {
    /// The app gives the job back.
    Released(&'static str),
    /// Killed, no power, asleep or cut off for longer than the lease: nothing is said.
    Silent,
    /// The app reports a failure that it may try again, as for a full disk or a page that ended.
    Failed,
}

fn ends() -> Vec<End> {
    let mut ends: Vec<_> = REASONS.into_iter().map(End::Released).collect();
    ends.extend([End::Silent, End::Failed]);
    ends
}

async fn cut(profile: &Profile<'_>, claim: &ClaimResponse, end: End) {
    let world = profile.world;
    let mut body = lease(claim);
    match end {
        End::Released(reason) => {
            body["reason"] = json!(reason);
            let request = JobReleaseRequest::decode(body).unwrap();
            let (job, agent) = (claim.job_id, world.agent.id);
            let reply = world.jobs.release_job(job, agent, &request, Uuid::new_v4());
            reply.await.unwrap();
        }
        // The next claim finds the lease over.
        End::Silent => {
            sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp()-interval '1 second' WHERE id=$1")
                .bind(claim.run_id)
                .execute(&world.pool)
                .await
                .unwrap();
        }
        End::Failed => {
            body["error_type"] = json!("DiskFull");
            body["error_message"] = json!("Fixture");
            body["retryable"] = json!(true);
            let request = JobFailRequest::decode(body).unwrap();
            let (job, agent) = (claim.job_id, world.agent.id);
            let reply = world.jobs.fail_job(job, agent, &request, Uuid::new_v4());
            reply.await.unwrap();
            // Such a job is not due for half a minute. The test does not wait for it.
            let waits: bool = sqlx::query_scalar(
                "SELECT not_before>clock_timestamp()+interval '20 seconds' FROM library.jobs WHERE id=$1",
            )
            .bind(job)
            .fetch_one(&world.pool)
            .await
            .unwrap();
            assert!(waits);
            sqlx::query("UPDATE library.jobs SET not_before=clock_timestamp() WHERE id=$1")
                .bind(job)
                .execute(&world.pool)
                .await
                .unwrap();
        }
    }
}

/// One post of the work list.
#[derive(Clone, Debug, PartialEq)]
struct Listed {
    position: i64,
    code: String,
    finished: bool,
}

async fn listed(profile: &Profile<'_>, claim: &ClaimResponse) -> Vec<Listed> {
    let mut body = lease(claim);
    body["limit"] = json!(200);
    body["post_skips"] = json!(true);
    let request = JobWorklistRequest::decode(body).unwrap();
    let world = profile.world;
    let page = world
        .jobs
        .job_worklist(claim.job_id, world.agent.id, &request);
    let page = page.await.unwrap();
    assert!(page.next_after_post_id.is_none());
    let mut posts: Vec<_> = page
        .posts
        .into_iter()
        .map(|post| Listed {
            position: post.discovery_position,
            code: post.shortcode,
            finished: post.finished == Some(true),
        })
        .collect();
    posts.sort_by_key(|post| post.position);
    posts
}

fn finished(posts: &[Listed]) -> HashSet<String> {
    let done = posts.iter().filter(|post| post.finished);
    done.map(|post| post.code.clone()).collect()
}

async fn inspect(profile: &Profile<'_>, claim: &ClaimResponse, post: &Post) {
    let mut body = lease(claim);
    body["published_at_utc"] = json!(wire(post.published));
    body["observed_at"] = json!(wire(Utc::now()));
    let request = PostInspectionRequest::decode(body).unwrap();
    let world = profile.world;
    let (job, key) = (claim.job_id, Uuid::new_v4());
    let reply = world
        .posts
        .inspect_post(job, world.agent.id, key, &post.code, &request);
    reply.await.unwrap();
}

/// A post that is done as the app does it: opened and closed with its one slide, a video.
async fn finish(profile: &Profile<'_>, claim: &ClaimResponse, post: &Post) {
    inspect(profile, claim, post).await;
    let world = profile.world;
    sqlx::query("INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at) SELECT id,1,shortcode||':1','video','skipped_video',false,0,'x','x' FROM library.posts WHERE shortcode=$1")
        .bind(&post.code)
        .execute(&world.pool)
        .await
        .unwrap();
    let mut body = lease(claim);
    body["slides"] =
        json!([{"slide_index":1,"stable_key":format!("{}:1",post.code),"kind":"video"}]);
    let request = PostSealRequest::decode(body).unwrap();
    let (job, key) = (claim.job_id, Uuid::new_v4());
    let reply = world
        .posts
        .seal_post(job, world.agent.id, key, &post.code, &request);
    reply.await.unwrap();
}

/// How far the list was read when the runs began to end.
#[derive(Clone, Copy, Debug)]
enum Read {
    /// The end of the grid was not seen.
    Part,
    /// The end was seen, and the list is not closed.
    ToEnd,
    /// Closed, as a run for new posts does before it opens them.
    Closed,
}

fn batch(mode: &str, number: i64, last: bool, end: bool) -> Value {
    json!({"mode":mode,"pass_number":1,"reload_id":null,"batch_sequence":number,"final_batch":last,"reached_end":end,"coverage_incomplete":false})
}

/// The job goes on to its end after all of that. A list whose end was not seen is read from its top
/// once more, where a post came meanwhile. What was finished stays so and nothing is missing.
async fn to_the_end(
    profile: &mut Profile<'_>,
    claim: &ClaimResponse,
    (read, mut feed): (Read, Vec<Post>),
    mut done: HashSet<String>,
) {
    let last = batch("bootstrap", 2, true, true);
    if matches!(read, Read::Part) {
        let mut new = feed[0].clone();
        new.code.push_str("New");
        new.published += Duration::hours(1);
        feed.insert(0, new);
        let mut again = batch("bootstrap", 1, false, true);
        again["restart_checkpoint"] = json!(true);
        profile.send(claim, again, &feed).await.unwrap();
    }
    if !matches!(read, Read::Closed) {
        assert_eq!(profile.send(claim, last, &[]).await.unwrap(), "closed");
    }
    let now = listed(profile, claim).await;
    let all: HashSet<_> = now.iter().map(|post| post.code.clone()).collect();
    assert_eq!((now.len(), all), (feed.len(), codes(&feed)), "{read:?}");
    assert_eq!(finished(&now), done, "{read:?}");
    for post in &feed {
        // The app asks this before it opens a post, and a finished one stays closed.
        let told = resumed(profile, claim, &post.code).await;
        assert_eq!(told.terminal_for_job, done.contains(&post.code), "{read:?}");
        if done.insert(post.code.clone()) {
            finish(profile, claim, post).await;
        }
    }
    profile.complete(claim).await;
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
}

/// A job with finished posts, a post that was only opened, and others that wait, ended in every
/// way one after the other. The same computer gets the same job, with the same place in the
/// list and the same posts: none is lost, and none that is finished is asked for again.
pub(super) async fn every_end_of_a_run_keeps_the_place_in_the_list(world: &World) {
    for (at, read) in [Read::Part, Read::ToEnd, Read::Closed]
        .into_iter()
        .enumerate()
    {
        let mut profile = world.profile(&format!("kept_place_{at}")).await;
        let mut feed = posts(&format!("Kept{at}x"), 30);
        for post in &mut feed {
            post.published += Duration::days(i64::from(u8::try_from(at).unwrap()));
        }
        let campaign = Uuid::new_v4();
        let mut claim = profile.claim(campaign).await;
        let job = claim.job_id;
        match read {
            Read::Part => {
                let first = batch("bootstrap", 1, false, false);
                profile.send(&claim, first, &feed).await.unwrap();
            }
            Read::ToEnd => {
                let first = batch("bootstrap", 1, false, true);
                profile.send(&claim, first, &feed).await.unwrap();
            }
            Read::Closed => {
                let first = batch("bootstrap", 1, false, true);
                profile.send(&claim, first, &feed).await.unwrap();
                let last = batch("bootstrap", 2, true, true);
                assert_eq!(profile.send(&claim, last, &[]).await.unwrap(), "closed");
            }
        }
        let places = listed(&profile, &claim).await;
        assert_eq!(places.len(), feed.len());
        let mut done = HashSet::new();
        for (number, end) in ends().into_iter().enumerate() {
            // One more post is finished, and the one after it only opened.
            finish(&profile, &claim, &feed[number]).await;
            done.insert(feed[number].code.clone());
            inspect(&profile, &claim, &feed[number + 1]).await;
            let before = claim.fence_generation;
            cut(&profile, &claim, end).await;
            claim = profile.claim(campaign).await;
            let told = format!("{read:?}, {end:?}");
            assert_eq!(claim.job_id, job, "{told}");
            assert!(claim.fence_generation > before, "{told}");
            let kept = claim.resume_discovery.as_ref().expect(&told);
            let passes: Vec<_> = kept
                .passes
                .iter()
                .map(|pass| (pass.pass_number, pass.next_batch_sequence))
                .collect();
            match read {
                Read::Part => {
                    // Nothing says where the reading was: the list is read from its top again.
                    assert!(kept.state == ResumeDiscoveryMode::Refresh, "{told}");
                    assert!(!kept.reached_end && passes.is_empty(), "{told}");
                }
                Read::ToEnd => {
                    assert!(kept.state == ResumeDiscoveryMode::Finalize, "{told}");
                    assert!(kept.reached_end && passes == [(1, 2)], "{told}");
                }
                Read::Closed => {
                    assert!(kept.state == ResumeDiscoveryMode::Closed, "{told}");
                    assert!(kept.reached_end && passes.is_empty(), "{told}");
                }
            }
            let now = listed(&profile, &claim).await;
            // What was opened comes first now, and the others keep their order among themselves.
            // An app goes through the places downwards once the end of the list was read.
            let opened = codes(&feed[..number + 2]);
            let order = |mut posts: Vec<&Listed>| -> Vec<String> {
                if !matches!(read, Read::Part) {
                    posts.reverse();
                }
                posts.into_iter().map(|post| post.code.clone()).collect()
            };
            let now_first = order(now.iter().collect());
            let first: HashSet<_> = now_first[..opened.len()].iter().cloned().collect();
            assert_eq!(first, opened, "{told}");
            let waiting = |posts| -> Vec<String> {
                let mut waiting = order(posts);
                waiting.retain(|code| !opened.contains(code));
                waiting
            };
            assert_eq!(
                waiting(now.iter().collect()),
                waiting(places.iter().collect()),
                "{told}"
            );
            assert_eq!(finished(&now), done, "{told}");
        }
        to_the_end(&mut profile, &claim, (read, feed), done).await;
    }
}

/// What the server says about a post before the app opens it in this job.
async fn resumed(profile: &Profile<'_>, claim: &ClaimResponse, code: &str) -> PostResumeResponse {
    let request = PostResumeRequest::decode(lease(claim)).unwrap();
    let world = profile.world;
    let (job, key) = (claim.job_id, Uuid::new_v4());
    let reply = world
        .posts
        .resume_post(job, world.agent.id, key, code, &request);
    let MutationReply::Fresh(told) = reply.await.unwrap() else {
        panic!("Not repeated")
    };
    told
}

/// KNOWN WEAKNESS, written down as it behaves today. A claim by name takes the profile from a
/// computer that is there and merely between two runs of a job that it has started. Its job is
/// cancelled. Its place in the list is lost: the new job starts without one, and shows no post
/// until the list is read again. No post is lost: every unfinished one is taken up by the new
/// job, also those that its list did not show. But a post that the first job had closed counts
/// as finished only once that job succeeds, so the new job lists it again and it is opened a
/// second time. Its slide is not taken again. The first computer cannot go on, and asking by
/// name again does the same to the second one.
/// The second opening is seen only here, where no archive is checked. In the real server the check
/// of the new job marks every post that is taken with all its slides as finished before any is
/// chosen. The soak scenario `taken-over` holds that.
pub(super) async fn a_claim_by_name_ends_the_job_that_another_computer_started(world: &World) {
    let other = World::connect().await;
    let first = world.profile("taken_by_name").await;
    let second = other.known_profile(&first.name);
    let feed = posts("Taken", 30);
    let mine = Uuid::new_v4();
    let claim = first.claim(mine).await;
    let to_end = batch("bootstrap", 1, false, true);
    first.send(&claim, to_end, &feed).await.unwrap();
    for post in &feed[20..25] {
        finish(&first, &claim, post).await;
    }
    first.release(&claim).await;

    let taken = second.claim(Uuid::new_v4()).await;
    assert_ne!(taken.job_id, claim.job_id);
    assert!(taken.resume_discovery.is_none());
    // Nothing of a list that was not closed counts as covered, so it is read down again.
    assert_eq!(covered(&taken), Some(HashSet::new()));
    // No list yet, so there is no post to open.
    let mut body = lease(&taken);
    body["limit"] = json!(200);
    let request = JobWorklistRequest::decode(body).unwrap();
    let refused = other
        .jobs
        .job_worklist(taken.job_id, other.agent.id, &request);
    assert!(refused.await.is_err());
    let state = async |job: Uuid| -> String {
        sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
            .bind(job)
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    assert_eq!(state(claim.job_id).await, "cancelled");
    // The first computer asks for its run again and gets nothing of it.
    let request = ClaimRequest::decode(json!({"campaign_id":mine,"browser_preference":"chrome","profile_username":first.name,"capabilities":capabilities(&world.config)})).unwrap();
    let again = world.jobs.claim_job(&world.agent, &request, Uuid::new_v4());
    assert!(matches!(again.await.unwrap(), ClaimOutcome::NoWork));

    // The second one reads the top of the list only, and has every post of the first job.
    let top = batch("bootstrap", 1, false, false);
    second.send(&taken, top, &feed[..12]).await.unwrap();
    let now = listed(&second, &taken).await;
    let listed_codes: HashSet<_> = now.iter().map(|post| post.code.clone()).collect();
    assert_eq!((now.len(), listed_codes), (30, codes(&feed)));
    assert!(finished(&now).is_empty());
    let told = resumed(&second, &taken, &feed[20].code).await;
    assert!(!told.terminal_for_job);
    let slides: Vec<_> = told.slides.iter().map(|slide| slide.state).collect();
    assert_eq!(slides, [ResumeSlideState::SkippedVideo]);
    assert!(
        resumed(&second, &taken, &feed[0].code)
            .await
            .slides
            .is_empty()
    );
    second.release(&taken).await;

    // By name again: now the job of the second computer ends in the same way.
    let back = first.claim(Uuid::new_v4()).await;
    assert_ne!(back.job_id, taken.job_id);
    assert_eq!(state(taken.job_id).await, "cancelled");
    assert!(back.resume_discovery.is_none());
    first.give_up(&back).await;
    other.pool.close().await;
}
