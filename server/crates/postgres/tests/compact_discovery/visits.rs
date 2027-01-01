//! A profile with many posts is collected in visits of fifty.
use super::*;

/// Each page once: nothing is lost, and nothing is opened for nothing.
pub(super) fn once(profile: &Profile<'_>, feed: &[Post]) {
    assert_eq!(profile.handled, codes(feed));
    let mut twice = profile.opened.clone();
    twice.sort();
    twice.dedup();
    assert_eq!(twice.len(), profile.opened.len(), "a page was opened twice");
}
pub(super) fn old_posts(count: usize) -> Vec<Post> {
    dated_posts(Utc::now() - Duration::days(30), Duration::days(2), count)
}

pub(super) async fn a_profile_is_taken_in_visits(world: &World) {
    let mut profile = world.profile("visits").await;
    profile.visits = true;
    let mut feed = old_posts(170);
    let run = profile.run(&feed).await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 170));
    assert_eq!(profile.opened.len(), 50);
    // By chance, not one after the other.
    let places: Vec<_> = profile
        .opened
        .iter()
        .map(|code| feed.iter().position(|post| post.code == *code).unwrap())
        .collect();
    assert!(places.iter().any(|at| *at > 120) && places.iter().any(|at| *at < 50));
    assert!(places.windows(2).any(|two| two[0] > two[1]));
    // The column is text, and what an old version left there may be no time.
    sqlx::query("UPDATE library.posts SET discovered_at='x' WHERE shortcode=$1")
        .bind(&feed[0].code)
        .execute(&world.pool)
        .await
        .unwrap();
    // The new ones are the first of the next visit, the newest before the others. One of them is
    // older than a week: it came after the list was read.
    let mut newer = dated_posts(Utc::now() - Duration::hours(1), Duration::hours(30), 7);
    newer.extend(dated_posts(
        Utc::now() - Duration::days(9),
        Duration::days(1),
        1,
    ));
    feed.splice(0..0, newer.clone());
    let run = profile.run(&feed).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(profile.opened.len(), 100);
    let first: Vec<_> = newer.iter().map(|post| post.code.clone()).collect();
    assert_eq!(profile.opened[50..58], first);
    for opened in [150, 178] {
        let run = profile.run(&feed).await;
        assert_eq!((run.mode, run.loaded), ("head", 24));
        assert_eq!(profile.opened.len(), opened);
    }
    once(&profile, &feed);
    // More new ones than one visit takes are still the first of the next.
    let newest = dated_posts(Utc::now() - Duration::minutes(1), Duration::minutes(1), 60);
    feed.splice(0..0, newest.clone());
    for opened in [228, 238] {
        profile.run(&feed).await;
        assert_eq!(profile.opened.len(), opened);
    }
    once(&profile, &feed);
}

/// Closed in the middle, at any place. The next run finishes the same visit.
pub(super) async fn a_visit_that_was_cut_goes_on(world: &World) {
    let mut profile = world.profile("visit_cut").await;
    profile.visits = true;
    let feed = old_posts(130);
    let mut campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Loading, || feed.clone())
        .await;
    for (until, opened) in [
        (Until::Worked(20), 20),
        (Until::Worked(0), 20),
        (Until::Worked(25), 45),
        (Until::Done, 50),
    ] {
        profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(profile.opened.len(), opened);
    }
    campaign = Uuid::new_v4();
    for (until, opened) in [
        (Until::Worked(49), 99),
        (Until::Worked(9), 100),
        (Until::Done, 100),
    ] {
        profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(profile.opened.len(), opened);
    }
    profile.run(&feed).await;
    once(&profile, &feed);
}

pub(super) async fn a_post_that_fails_does_not_hold_the_visits(world: &World) {
    let mut profile = world.profile("visit_fails").await;
    profile.visits = true;
    let mut feed = old_posts(60);
    let newer = dated_posts(Utc::now() - Duration::hours(1), Duration::hours(1), 1);
    let broken = newer[0].code.clone();
    feed.splice(0..0, newer);
    profile.fails.insert(broken.clone());
    let campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Closed, || feed.clone())
        .await;
    assert_eq!((&profile.opened[0], profile.opened.len()), (&broken, 50));
    // It is opened again within this visit at most once more, and then the visit ends.
    profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert!(profile.opened.len() <= 51);
    profile.fails.clear();
    let before = profile.opened.len();
    profile.run(&feed).await;
    // Once it failed it waits for the others.
    assert_eq!(profile.opened[before..].last(), Some(&broken));
    assert_eq!(profile.handled, codes(&feed));
}

pub(super) async fn an_app_that_knows_no_visits_takes_all(world: &World) {
    let mut profile = world.profile("visit_apps").await;
    let feed = old_posts(70);
    let campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Worked(60), || feed.clone())
        .await;
    // The app was updated in the middle. The job has more than a visit, so it ends.
    profile.visits = true;
    profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert_eq!(profile.opened.len(), 60);
    // And back to the one of before.
    profile.visits = false;
    profile.run(&feed).await;
    once(&profile, &feed);
}

/// A profile with its list, and what each of its jobs opened.
pub(super) struct Visited<'a> {
    pub(super) profile: Profile<'a>,
    pub(super) feed: Vec<Post>,
    /// Every job in the order of their first runs, with the pages that it opened.
    jobs: Vec<(Uuid, Vec<String>)>,
    /// Tells the codes of posts apart that were made in the same moment.
    number: i64,
}
impl<'a> Visited<'a> {
    pub(super) async fn new(world: &'a World, name: &str, count: usize) -> Self {
        let mut profile = world.profile(name).await;
        profile.visits = true;
        Self {
            profile,
            feed: old_posts(count),
            jobs: Vec::new(),
            number: 1_000_000,
        }
    }
    pub(super) async fn go(&mut self, campaign: Uuid, until: Until) -> Run {
        let before = self.profile.opened.len();
        let feed = self.feed.clone();
        let run = self.profile.run_on(campaign, 12, until, || feed).await;
        self.note(run.claim.job_id, before);
        run
    }
    /// The pages since `before` are of this job.
    fn note(&mut self, job: Uuid, before: usize) {
        let pages = self.profile.opened[before..].to_vec();
        match self.jobs.iter_mut().find(|(known, _)| *known == job) {
            Some((_, all)) => all.extend(pages),
            None => self.jobs.push((job, pages)),
        }
    }
    /// One whole visit: a new job from its claim to its end.
    pub(super) async fn visit(&mut self) -> Run {
        self.go(Uuid::new_v4(), Until::Done).await
    }
    /// The pages of the job that began last.
    pub(super) fn last(&self) -> &[String] {
        &self.jobs.last().unwrap().1
    }
    /// A new post on top of the list, made so long ago.
    fn publish(&mut self, ago: Duration) -> Post {
        self.number += 1;
        let post = dated_post(Utc::now() - ago, self.number);
        self.feed.insert(0, post.clone());
        post
    }
    /// So many new posts, the newest first as the list shows them.
    pub(super) fn publish_some(&mut self, count: usize) -> Vec<String> {
        let mut new: Vec<_> = (1..=count)
            .rev()
            .map(|minutes| self.publish(Duration::minutes(7 * minutes as i64)).code)
            .collect();
        new.reverse();
        new
    }
    /// No job opened more posts than its share, and each post is counted once.
    pub(super) fn within(&self, share: usize) {
        for (job, pages) in &self.jobs {
            let posts: HashSet<_> = pages.iter().collect();
            assert!(posts.len() <= share, "{job}: {} posts", posts.len());
        }
    }
    /// Visits until one finds nothing to open. Returns how many opened something.
    pub(super) async fn until_the_end(&mut self) -> usize {
        for visits in 0..40 {
            self.visit().await;
            if self.last().is_empty() {
                return visits;
            }
        }
        panic!("The visits do not come to an end");
    }
    pub(super) async fn state_of(&self, job: Uuid) -> String {
        sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
            .bind(job)
            .fetch_one(&self.profile.world.pool)
            .await
            .unwrap()
    }
    /// How many posts the job left to the next one.
    pub(super) async fn left_by(&self, job: Uuid) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM library.job_posts WHERE job_id=$1 AND job_state='deferred_limit'",
        )
        .bind(job)
        .fetch_one(&self.profile.world.pool)
        .await
        .unwrap()
    }
}

/// The list was cut while the new posts on top of it were read. The next run opens what was
/// found and reads only the top again.
pub(super) async fn a_visit_cut_while_its_list_loads_reads_the_top_again(world: &World) {
    let mut visited = Visited::new(world, "visit_loading", 130).await;
    let run = visited.visit().await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 130));
    let new = visited.publish_some(30);
    let campaign = Uuid::new_v4();
    let run = visited.go(campaign, Until::Loading).await;
    assert_eq!((run.mode, run.loaded), ("head", 48));
    assert!(visited.last().is_empty());
    let cut = run.claim.job_id;
    let run = visited.go(campaign, Until::Done).await;
    assert_eq!(run.claim.job_id, cut);
    assert_eq!((run.mode, run.loaded), ("head", 48));
    assert_eq!(visited.last().len(), 50);
    // What the cut reading had found came first: the newer half of the new posts.
    assert_eq!(visited.last()[..24], new[..24]);
    // The other new posts were seen by the reading that closed. They are the first of the next.
    let run = visited.visit().await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(visited.last()[..6], new[24..]);
    assert_eq!(visited.last().len(), 50);
    assert_eq!(visited.until_the_end().await, 1);
    visited.within(50);
    once(&visited.profile, &visited.feed);
}

/// Cut after the fiftieth post, before the app heard that the others are left.
pub(super) async fn a_visit_cut_after_its_last_post_opens_no_more(world: &World) {
    let mut visited = Visited::new(world, "visit_fifty", 130).await;
    // The first visit reads the whole list, the second one only its top.
    for mode in ["bootstrap", "head"] {
        let campaign = Uuid::new_v4();
        let run = visited.go(campaign, Until::Worked(50)).await;
        assert_eq!(run.mode, mode);
        assert_eq!(visited.last().len(), 50);
        assert_eq!(visited.left_by(run.claim.job_id).await, 0);
        let again = visited.go(campaign, Until::Done).await;
        assert_eq!(again.claim.job_id, run.claim.job_id);
        // Nothing of the list is read again, and no page is opened.
        assert_eq!((again.mode, again.loaded), ("continued", 0));
        assert_eq!(visited.last().len(), 50);
        assert_eq!(visited.state_of(run.claim.job_id).await, "succeeded");
    }
    assert_eq!(visited.left_by(visited.jobs[0].0).await, 80);
    assert_eq!(visited.left_by(visited.jobs[1].0).await, 30);
    assert_eq!(visited.until_the_end().await, 1);
    visited.within(50);
    once(&visited.profile, &visited.feed);
}

/// Cut after the server left the other posts and before the job was completed.
pub(super) async fn a_visit_cut_before_its_end_only_ends(world: &World) {
    let mut visited = Visited::new(world, "visit_ending", 130).await;
    for (mode, left) in [("bootstrap", 80), ("head", 30)] {
        let campaign = Uuid::new_v4();
        let run = visited.go(campaign, Until::Closed).await;
        assert_eq!(run.mode, mode);
        let job = run.claim.job_id;
        assert_eq!(visited.last().len(), 50);
        assert_eq!(visited.left_by(job).await, left);
        assert_ne!(visited.state_of(job).await, "succeeded");
        // Cut once more, and the computer is switched off the second time.
        for until in [Until::Worked(7), Until::Closed, Until::Done] {
            visited.profile.goes_dark = until == Until::Closed;
            let again = visited.go(campaign, until).await;
            assert_eq!(again.claim.job_id, job);
            assert_eq!((again.mode, again.loaded), ("continued", 0));
            assert_eq!(visited.last().len(), 50);
            assert_eq!(visited.left_by(job).await, left);
        }
        assert_eq!(visited.state_of(job).await, "succeeded");
    }
    assert_eq!(visited.until_the_end().await, 1);
    visited.within(50);
    once(&visited.profile, &visited.feed);
}

/// The computer gives the job up after thirty posts. The next job takes the others, and the
/// thirty stay as they are.
pub(super) async fn a_visit_that_is_given_up_loses_nothing(world: &World) {
    let mut visited = Visited::new(world, "visit_given_up", 230).await;
    // The first time the list was not read to its end by a reading that closed, so it is read
    // again. The second time the list is known, and only its top is read.
    for (mode, loaded, next) in [("bootstrap", 230, "bootstrap"), ("head", 24, "head")] {
        let campaign = Uuid::new_v4();
        let run = visited.go(campaign, Until::Worked(30)).await;
        assert_eq!((run.mode, run.loaded), (mode, loaded));
        let claim = visited.profile.claim(campaign).await;
        assert_eq!(claim.job_id, run.claim.job_id);
        visited.profile.give_up(&claim).await;
        assert_eq!(visited.state_of(claim.job_id).await, "failed");
        assert_eq!(visited.profile.check_before_the_next_job().await, 30);
        let taken = visited.profile.handled.len();
        let run = visited.visit().await;
        assert_ne!(run.claim.job_id, claim.job_id);
        assert_eq!((run.mode, run.loaded), (next, loaded));
        assert_eq!(visited.last().len(), 50);
        assert_eq!(visited.profile.handled.len(), taken + 50);
    }
    assert_eq!(visited.profile.opened.len(), 160);
    visited.publish_some(3);
    assert_eq!(visited.until_the_end().await, 2);
    visited.within(50);
    once(&visited.profile, &visited.feed);
}

/// A computer that is switched off in the middle of a post gives nothing back. The next run
/// opens that one post again, first of all, and no other.
pub(super) async fn a_computer_that_went_dark_opens_one_page_again(world: &World) {
    let mut visited = Visited::new(world, "visit_dark", 130).await;
    visited.visit().await;
    let new = visited.publish_some(2);
    let campaign = Uuid::new_v4();
    let run = visited.go(campaign, Until::Worked(49)).await;
    assert_eq!(visited.last()[..2], new[..]);
    // The fiftieth page is read, and nothing of the post is taken yet.
    let claim = visited.profile.claim(campaign).await;
    let undecided: Vec<i64> = sqlx::query_scalar(
        "SELECT post_id FROM library.job_posts WHERE job_id=$1 AND job_state='discovered'",
    )
    .bind(claim.job_id)
    .fetch_all(&world.pool)
    .await
    .unwrap();
    let list = visited.profile.worklist(&claim).await;
    let (_, begun) = list.iter().find(|(id, _)| undecided.contains(id)).unwrap();
    let mut body = lease(&claim);
    let resume = PostResumeRequest::decode(body.clone()).unwrap();
    let key = Uuid::new_v4();
    let known = world
        .posts
        .resume_post(claim.job_id, world.agent.id, key, begun, &resume);
    let MutationReply::Fresh(known) = known.await.unwrap() else {
        panic!("Not repeated")
    };
    assert!(!known.terminal_for_job);
    body["published_at_utc"] = json!(wire(visited.profile.published[begun]));
    body["observed_at"] = json!(wire(Utc::now()));
    let inspection = PostInspectionRequest::decode(body).unwrap();
    let key = Uuid::new_v4();
    let read = world
        .posts
        .inspect_post(claim.job_id, world.agent.id, key, begun, &inspection);
    read.await.unwrap();
    visited.profile.opened.push(begun.clone());
    visited.note(claim.job_id, visited.profile.opened.len() - 1);
    visited.profile.goes_dark = true;
    visited.profile.release(&claim).await;
    visited.profile.goes_dark = false;
    let again = visited.go(campaign, Until::Done).await;
    assert_eq!(again.claim.job_id, run.claim.job_id);
    assert_eq!((again.mode, again.loaded), ("continued", 0));
    // Fifty pages before, and the one that was begun once more: it is finished although the
    // share is full. No other post is opened.
    assert_eq!(visited.last().len(), 51);
    assert_eq!(&visited.last()[50], begun);
    assert_eq!(
        visited.last().iter().filter(|code| *code == begun).count(),
        2
    );
    visited.within(50);
    visited.until_the_end().await;
    visited.within(50);
    assert_eq!(visited.profile.handled, codes(&visited.feed));
    assert_eq!(visited.profile.opened.len(), 133);
}

/// A second computer collects from the profile while the job of the first one rests. Between
/// them no post is lost and none is opened twice.
pub(super) async fn two_computers_take_a_profile_one_after_the_other(world: &World) {
    let other = World::connect().await;
    let mut visited = Visited::new(world, "visit_two", 260).await;
    visited.visit().await;
    let resting = Uuid::new_v4();
    let run = visited.go(resting, Until::Worked(20)).await;
    assert_eq!(visited.profile.opened.len(), 70);
    // The other computer takes the profile over, with its own job.
    visited.profile.world = &other;
    let first = visited.profile.takes_over().await;
    let there = visited.go(first, Until::Done).await;
    assert_ne!(there.claim.job_id, run.claim.job_id);
    assert_eq!((there.mode, there.loaded), ("head", 24));
    assert_eq!(visited.last().len(), 50);
    assert_eq!(visited.state_of(run.claim.job_id).await, "cancelled");
    // It is cut itself, and the first one comes back.
    let second = Uuid::new_v4();
    let there = visited.go(second, Until::Worked(10)).await;
    visited.profile.world = world;
    let third = visited.profile.takes_over().await;
    let here = visited.go(third, Until::Done).await;
    assert_eq!((here.mode, here.loaded), ("head", 24));
    assert_eq!(visited.state_of(there.claim.job_id).await, "cancelled");
    assert_eq!(visited.last().len(), 50);
    // The same computer begins anew while a job of its own rests: that one is cancelled too.
    let fourth = Uuid::new_v4();
    let rests = visited.go(fourth, Until::Worked(5)).await;
    let fifth = visited.profile.takes_over().await;
    visited.go(fifth, Until::Done).await;
    assert_eq!(visited.state_of(rests.claim.job_id).await, "cancelled");
    assert_eq!(visited.last().len(), 50);
    visited.profile.world = &other;
    visited.until_the_end().await;
    visited.within(50);
    once(&visited.profile, &visited.feed);
    other.pool.close().await;
}

/// A post that cannot be opened has taken its page, so it is one of the fifty. It is not opened
/// by a later visit.
pub(super) async fn a_post_that_cannot_be_opened_counts_in_the_visit(world: &World) {
    let mut visited = Visited::new(world, "visit_gone", 70).await;
    let gone: Vec<_> = visited
        .feed
        .iter()
        .step_by(3)
        .map(|post| post.code.clone())
        .collect();
    visited.profile.skips = gone.iter().cloned().collect();
    for opened in [50, 70] {
        visited.visit().await;
        assert_eq!(visited.profile.opened.len(), opened);
    }
    let new = visited.publish_some(2);
    visited.profile.skips.insert(new[1].clone());
    let run = visited.visit().await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(visited.last(), new);
    assert_eq!(visited.until_the_end().await, 0);
    visited.within(50);
    once(&visited.profile, &visited.feed);
    let skipped: i64 = sqlx::query_scalar("SELECT count(DISTINCT t.post_id) FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE p.shortcode=ANY($1) AND t.job_state='acquisition_skipped' AND p.status<>'complete'")
        .bind(visited.profile.skips.iter().cloned().collect::<Vec<_>>())
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(skipped as usize, gone.len() + 1);
}

/// The check before the job of this campaign finds that photos of these posts are missing.
async fn wish(visited: &Visited<'_>, campaign: Uuid, lost: &[String]) -> Uuid {
    let claim = visited.profile.claim(campaign).await;
    visited.profile.release(&claim).await;
    sqlx::query("INSERT INTO library.processing_tasks(kind,state,job_id,profile_id,details,result,finished_at)
         SELECT 'archive_scan','done',j.id,j.profile_id,jsonb_build_object('folder',j.profile_snapshot->'folder','job_type',j.job_type),
          jsonb_build_object('reopened',(SELECT jsonb_agg(p.id ORDER BY array_position($2::text[],p.shortcode)) FROM library.posts p
           WHERE p.profile_id=j.profile_id AND p.shortcode=ANY($2))),clock_timestamp()
         FROM library.jobs j WHERE j.id=$1")
        .bind(claim.job_id)
        .bind(lost)
        .execute(&visited.profile.world.pool)
        .await
        .unwrap();
    claim.job_id
}

/// The page of a finished post that lost a photo fails. It counts as opened through every run of
/// the job, so that the share stays full, and it does not keep the job from its end.
pub(super) async fn a_post_that_is_opened_again_in_vain_holds_no_visit(world: &World) {
    let mut visited = Visited::new(world, "visit_again_fails", 130).await;
    visited.visit().await;
    let lost = visited.last()[..1].to_vec();
    visited.profile.fails.insert(lost[0].clone());
    let campaign = Uuid::new_v4();
    wish(&visited, campaign, &lost).await;
    visited.go(campaign, Until::Closed).await;
    assert_eq!(visited.last().len(), 50);
    // The next run asks for a post that was left before, and for no other, as the app does when
    // the one that failed comes last in its order.
    let claim = visited.profile.claim(campaign).await;
    let left: (i64, String) = sqlx::query_as("SELECT p.id,p.shortcode FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE t.job_id=$1 AND t.job_state='deferred_limit' LIMIT 1")
        .bind(claim.job_id)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert!(!visited.profile.post(&claim, left.0, &left.1).await);
    visited.profile.complete(&claim).await;
    // It fails once more in a visit that is not cut, and that ends at once, too.
    let campaign = Uuid::new_v4();
    wish(&visited, campaign, &lost).await;
    let cut = visited.go(campaign, Until::Closed).await;
    // A photo of it has come before the page failed.
    sqlx::query("INSERT INTO library.receipts(kind,agent_id,created_at,job_id,asset_id,created_run_id,last_run_id,descriptor,descriptor_sha256,byte_size,sha256,sha512,blake3,state,updated_at,report_id,terminal_at)
         SELECT 'asset',$1,now(),$2,a.id,$3,$3,'{}',repeat('a',64),1,repeat('a',64),repeat('a',128),repeat('a',64),'filtered',now(),gen_random_uuid(),now()
         FROM library.post_photos a JOIN library.posts p ON p.id=a.post_id WHERE p.shortcode=$4")
        .bind(world.agent.id)
        .bind(cut.claim.job_id)
        .bind(cut.claim.run_id)
        .bind(&lost[0])
        .execute(&world.pool)
        .await
        .unwrap();
    let run = visited.go(campaign, Until::Done).await;
    assert!(visited.last().contains(&lost[0]));
    let states: Vec<String> = sqlx::query_scalar("SELECT t.job_state FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE t.job_id=$1 AND p.shortcode=$2")
        .bind(run.claim.job_id)
        .bind(&lost[0])
        .fetch_all(&world.pool)
        .await
        .unwrap();
    assert_eq!(states, ["history_terminal"]);
}

/// A finished post that lost a photo is opened again within the share of the visit: after the
/// new posts and before the old ones. When the new posts fill the visit it waits, untried.
pub(super) async fn a_post_that_is_opened_again_has_its_place_in_the_visit(world: &World) {
    let mut visited = Visited::new(world, "visit_again", 130).await;
    visited.visit().await;
    let lost = visited.last()[..2].to_vec();
    // More new posts than one visit takes: the two wait.
    let new = visited.publish_some(53);
    let campaign = Uuid::new_v4();
    let job = wish(&visited, campaign, &lost).await;
    let run = visited.go(campaign, Until::Done).await;
    assert_eq!(run.claim.job_id, job);
    assert_eq!(visited.last(), &new[..50]);
    let waiting: Vec<String> = sqlx::query_scalar("SELECT t.job_state FROM library.job_posts t JOIN library.posts p ON p.id=t.post_id WHERE t.job_id=$1 AND p.shortcode=ANY($2) AND t.discovery_disposition='missing_photo'")
        .bind(job)
        .bind(&lost)
        .fetch_all(&world.pool)
        .await
        .unwrap();
    assert_eq!(waiting, ["deferred_limit", "deferred_limit"]);
    // The next visit: the three new posts that are left, the two, and old ones.
    let campaign = Uuid::new_v4();
    wish(&visited, campaign, &lost).await;
    let run = visited.go(campaign, Until::Worked(4)).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(visited.last()[..3], new[50..]);
    assert_eq!(visited.last()[3], lost[0]);
    // Cut between the two. The one that is taken is not opened once more.
    visited.go(campaign, Until::Done).await;
    assert_eq!(visited.last()[4], lost[1]);
    assert_eq!(visited.last().len(), 50);
    assert!(visited.last()[5..].iter().all(|code| !lost.contains(code)));
    visited.until_the_end().await;
    visited.within(50);
    assert_eq!(visited.profile.handled, codes(&visited.feed));
    // Only the two were opened twice.
    assert_eq!(visited.profile.opened.len(), visited.feed.len() + 2);
}

/// The dates that are wanted change between two visits. A post whose date is known is opened
/// again only when the new dates want it.
pub(super) async fn the_dates_change_between_visits(world: &World) {
    let mut visited = Visited::new(world, "visit_dates", 120).await;
    let feed = visited.feed.clone();
    let day = |at: usize| {
        let published = &feed[at].published;
        world
            .config
            .publication_date(published)
            .unwrap()
            .to_string()
    };
    let place = |code: &String| feed.iter().position(|post| post.code == *code).unwrap();
    let range =
        |from: usize, to: usize| json!({"selection":{"date_from":day(from),"date_to":day(to)}});
    visited.profile.overrides(range(59, 0)).await;
    visited.visit().await;
    let first: Vec<usize> = visited.last().iter().map(place).collect();
    assert_eq!(first.len(), 50);
    // The start moves back and the end too: 30 to 89 are wanted now.
    visited.profile.overrides(range(89, 30)).await;
    let run = visited.visit().await;
    // Older posts are asked for than the first reading was for, so the list is read once more.
    assert_eq!((run.mode, run.loaded), ("bootstrap", 120));
    visited.until_the_end().await;
    visited.within(50);
    let mut wanted: HashSet<String> = codes(&feed[30..=89]);
    wanted.extend(
        first
            .iter()
            .filter(|at| **at <= 59)
            .map(|at| feed[*at].code.clone()),
    );
    assert_eq!(visited.profile.handled, wanted);
    // Opened twice: those whose date the first visit read and did not want, and that are wanted now.
    let again: HashSet<&String> = first
        .iter()
        .filter(|at| (60..=89).contains(*at))
        .map(|at| &feed[*at].code)
        .collect();
    let mut pages: HashMap<&String, usize> = HashMap::new();
    for code in &visited.profile.opened {
        *pages.entry(code).or_default() += 1;
    }
    for post in &feed {
        let times = if again.contains(&post.code) { 2 } else { 1 };
        assert_eq!(pages.get(&post.code), Some(&times), "{}", place(&post.code));
    }
    // Back to the first dates. The newest ones are wanted again, and only their pages are opened.
    visited.profile.overrides(range(59, 0)).await;
    let before = visited.profile.opened.len();
    let run = visited.visit().await;
    // Those after the end of the dates of before stayed new, so the reading goes past them.
    assert!(
        run.mode == "head" && run.loaded <= 48,
        "{} {}",
        run.mode,
        run.loaded
    );
    visited.until_the_end().await;
    assert_eq!(visited.profile.handled, codes(&feed[..=89]));
    let opened: HashSet<usize> = visited.profile.opened[before..].iter().map(place).collect();
    assert_eq!(opened, (0..30).filter(|at| !first.contains(at)).collect());
}

/// The owner asks for a reading of everything between two visits. That job takes no share: it
/// opens every post that is left. The visits after it find only what is new.
pub(super) async fn a_full_rescan_between_two_visits_takes_everything(world: &World) {
    let mut visited = Visited::new(world, "visit_rescan", 120).await;
    let run = visited.visit().await;
    assert_eq!(run.claim.visit_contract, Some(1));
    assert_eq!(visited.last().len(), 50);
    world.activate(true).await;
    let run = visited.visit().await;
    world.activate(false).await;
    assert_eq!((run.mode, run.loaded), ("full_rescan", 120));
    assert_eq!(
        (run.claim.job_type.as_str(), run.claim.visit_contract),
        ("scan", None)
    );
    assert_eq!(visited.last().len(), 70);
    assert_eq!(visited.left_by(run.claim.job_id).await, 0);
    once(&visited.profile, &visited.feed);
    let new = visited.publish_some(3);
    let run = visited.visit().await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    assert_eq!(run.claim.visit_contract, Some(1));
    assert_eq!(visited.last(), new);
    assert_eq!(visited.until_the_end().await, 0);
    once(&visited.profile, &visited.feed);
}

/// The share of a visit is fifty posts, or the limit of the profile when that is smaller. An app
/// that knows no visits has the limit alone.
pub(super) async fn the_share_is_the_smaller_of_the_limit_and_fifty(world: &World) {
    let limit_of = async |run: &Run| -> Option<i64> {
        sqlx::query_scalar("SELECT (resolved_config->'run'->>'post_limit')::bigint FROM library.job_runs WHERE id=$1")
            .bind(run.claim.run_id)
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    let mut small = Visited::new(world, "visit_limit_20", 70).await;
    small
        .profile
        .overrides(json!({"run":{"post_limit":20}}))
        .await;
    for opened in [20, 40] {
        let run = small.visit().await;
        assert_eq!(
            (run.claim.visit_contract, limit_of(&run).await),
            (Some(1), Some(20))
        );
        assert_eq!(small.profile.opened.len(), opened);
    }
    // Cut and resumed, it is still twenty.
    let campaign = Uuid::new_v4();
    for (until, opened) in [
        (Until::Worked(12), 52),
        (Until::Closed, 60),
        (Until::Done, 60),
    ] {
        small.go(campaign, until).await;
        assert_eq!(small.profile.opened.len(), opened);
    }
    assert_eq!(small.until_the_end().await, 1);
    small.within(20);
    once(&small.profile, &small.feed);

    let mut large = Visited::new(world, "visit_limit_100", 230).await;
    large
        .profile
        .overrides(json!({"run":{"post_limit":100}}))
        .await;
    for opened in [50, 100] {
        let run = large.visit().await;
        assert_eq!(
            (run.claim.visit_contract, limit_of(&run).await),
            (Some(1), Some(50))
        );
        assert_eq!(large.profile.opened.len(), opened);
    }
    // The app of before takes a hundred, as the owner set it.
    large.profile.visits = false;
    let run = large.visit().await;
    assert_eq!(
        (run.claim.visit_contract, limit_of(&run).await),
        (None, Some(100))
    );
    assert_eq!(large.profile.opened.len(), 200);
    large.profile.visits = true;
    assert_eq!(large.until_the_end().await, 1);
    once(&large.profile, &large.feed);
}

/// Chapter 3 of the design: a post that fails does not hold the visit, and it is tried once
/// more at the end of the next one. With fewer posts than a visit takes, as every profile has
/// them once it is caught up, the job has to end all the same.
pub(super) async fn a_post_that_fails_does_not_hold_a_short_visit(world: &World) {
    let mut visited = Visited::new(world, "visit_short_fails", 20).await;
    visited.visit().await;
    let new = visited.publish_some(3);
    visited.profile.fails.insert(new[1].clone());
    visited.profile.waits_for_failed = true;
    let run = visited.visit().await;
    assert_eq!(visited.last(), new);
    assert!(
        !visited.profile.held,
        "a post that failed keeps a visit open that has not opened its fifty posts"
    );
    assert_eq!(visited.state_of(run.claim.job_id).await, "succeeded");
    // The next visit opens it once more, after the newer ones.
    let newer = visited.publish_some(1);
    visited.profile.fails.clear();
    visited.visit().await;
    assert_eq!(visited.last(), [newer[0].clone(), new[1].clone()]);
    assert_eq!(visited.profile.handled, codes(&visited.feed));
}

/// The real app reads the list of a run at its start and at its end, and fails the run when the
/// posts of both do not stand in the same order. Whatever the run does to its posts, they stay
/// where they were.
pub(super) async fn the_order_of_a_run_stays_the_same(world: &World) {
    let mut visited = Visited::new(world, "visit_order", 130).await;
    let broken = visited.feed[7].code.clone();
    visited.profile.fails.insert(broken.clone());
    visited.profile.skips.insert(visited.feed[11].code.clone());
    // The same posts in the same order, whichever of them the run has opened since.
    async fn read_twice(visited: &mut Visited<'_>, claim: &ClaimResponse, most: usize) -> usize {
        let before = visited.profile.worklist(claim).await;
        let opened = visited.profile.opened.len();
        visited.profile.work(claim, most).await;
        visited.note(claim.job_id, opened);
        let after = visited.profile.worklist(claim).await;
        assert_eq!(before.len(), after.len());
        assert_eq!(before, after, "the order changed within a run");
        before.len()
    }
    // The first job reads the whole list. Its first run is cut before that is closed.
    let campaign = Uuid::new_v4();
    visited.go(campaign, Until::Worked(0)).await;
    for (most, opened) in [(20, 20), (25, 45), (usize::MAX, 50)] {
        let claim = visited.profile.claim(campaign).await;
        assert!(claim.resume_discovery.is_some());
        assert_eq!(read_twice(&mut visited, &claim, most).await, 130);
        let pages: HashSet<_> = visited.last().iter().collect();
        assert_eq!(pages.len(), opened);
        visited.profile.release(&claim).await;
    }
    visited.go(campaign, Until::Done).await;
    // A job for the new posts: its list is not read to the end, so the app goes the other way.
    let new = visited.publish_some(5);
    visited.profile.fails.insert(new[2].clone());
    let campaign = Uuid::new_v4();
    let run = visited.go(campaign, Until::Worked(0)).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
    for most in [3, 30, usize::MAX] {
        let claim = visited.profile.claim(campaign).await;
        read_twice(&mut visited, &claim, most).await;
        visited.profile.release(&claim).await;
    }
    assert_eq!(visited.last()[..3], new[..3]);
    visited.go(campaign, Until::Done).await;
    visited.profile.fails.clear();
    visited.until_the_end().await;
    visited.within(50);
    assert_eq!(visited.profile.handled, codes(&visited.feed));
}

/// How a run of the soak ends.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// The job is done.
    Done,
    /// Cut. The same job goes on.
    Cut,
    /// Cut, and the computer gives the job up.
    GivenUp,
}
/// A long history of one profile from a seed, and what has to be true at each step of it.
struct Soak<'a> {
    seed: u64,
    random: Random,
    visited: Visited<'a>,
    /// How often each of these posts fails from now on, and how often it did at most.
    fails: HashMap<String, (usize, usize)>,
    /// Failed in an earlier run. Such a post waits for the others.
    failed: HashSet<String>,
    /// Seen by a reading of the list that closed, so no reading has to reach it again.
    known: HashSet<String>,
    /// The whole list was read by a reading that closed.
    read_whole: bool,
    /// What the reading of the whole list saw that is not closed yet, and its job.
    open_list: Option<(Uuid, Vec<String>)>,
    /// Deleted from the profile before they were opened. The list does not show them any more.
    gone: Vec<Post>,
    /// How many posts each job may open.
    shares: HashMap<Uuid, usize>,
    runs: usize,
    /// Posts that all the readings after the first whole one loaded.
    loaded: usize,
}
impl<'a> Soak<'a> {
    async fn new(world: &'a World, seed: u64, posts: usize) -> Self {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut visited = Visited::new(world, &format!("visit_soak_{seed}"), 0).await;
        visited.profile.waits_for_failed = true;
        visited.feed = dated_posts(Utc::now() - Duration::days(30), Duration::hours(6), posts);
        let mut fails = HashMap::new();
        for post in &visited.feed {
            match random.below(50) {
                0 => drop(visited.profile.skips.insert(post.code.clone())),
                1 => drop(fails.insert(post.code.clone(), (1 + random.below(3), 0))),
                _ => {}
            }
        }
        Self {
            seed,
            random,
            visited,
            fails,
            failed: HashSet::new(),
            known: HashSet::new(),
            read_whole: false,
            open_list: None,
            gone: Vec::new(),
            shares: HashMap::new(),
            runs: 0,
            loaded: 0,
        }
    }
    /// New posts between two visits: some of the last days, and now and then an older one that
    /// the profile shows only now. Some of them cannot be opened, or not at once.
    fn publish(&mut self) {
        let recent = self.random.below(6);
        let older = usize::from(self.random.below(3) == 0);
        for at in 0..recent + older {
            let ago = if at < recent {
                Duration::minutes(1 + self.random.below(5000) as i64)
            } else {
                Duration::days(8 + self.random.below(12) as i64)
            };
            let code = self.visited.publish(ago).code;
            match self.random.below(10) {
                0 => drop(self.visited.profile.skips.insert(code)),
                1 => drop(self.fails.insert(code, (1 + self.random.below(3), 0))),
                _ => {}
            }
        }
        // Now and then a post is deleted that a reading saw and no job opened yet.
        let profile = &mut self.visited.profile;
        let waiting: Vec<usize> = (0..self.visited.feed.len())
            .filter(|at| {
                let code = &self.visited.feed[*at].code;
                self.known.contains(code) && !profile.handled.contains(code)
            })
            .collect();
        if self.random.below(3) == 0 && !waiting.is_empty() {
            let at = waiting[self.random.below(waiting.len())];
            let post = self.visited.feed.remove(at);
            profile.skips.insert(post.code.clone());
            if let Some(fails) = self.fails.get_mut(&post.code) {
                fails.0 = 0;
            }
            self.gone.push(post);
        }
    }
    /// Every post that the profile ever had.
    fn all(&self) -> HashSet<String> {
        let gone = codes(&self.gone);
        codes(&self.visited.feed).union(&gone).cloned().collect()
    }
    /// One run of the job of this campaign, cut at a place of chance. `first`: the job begins.
    async fn run(&mut self, campaign: Uuid, first: bool) -> End {
        self.runs += 1;
        let at = format!("seed {}, run {}", self.seed, self.runs);
        // An app of before begins the job now and then, and the app of today goes on with it.
        let before_visits = first && self.random.below(10) == 0;
        let until = match self.random.below(8) {
            _ if before_visits => Until::Worked(self.random.below(80)),
            0 => Until::Loading,
            1..=3 => Until::Worked(self.random.below(60)),
            4 => Until::Closed,
            _ => Until::Done,
        };
        // Posts that are published while the run is on its way. The app of before opens them
        // for nothing, as it ever did.
        let late = match self.random.below(4) {
            0 if !before_visits => 1 + self.random.below(2),
            _ => 0,
        };
        let profile = &mut self.visited.profile;
        profile.visits = !before_visits;
        profile.goes_dark = until != Until::Done && self.random.below(4) == 0;
        // Another browser goes on with the job now and then. It reads the list itself.
        profile.reads_anew = !first && self.random.below(10) == 0;
        profile.fails = self
            .fails
            .iter()
            .filter(|(_, left)| left.0 > 0)
            .map(|(code, _)| code.clone())
            .collect();
        let handled = profile.handled.clone();
        let opened = profile.opened.len();
        let mut shown = self.visited.feed.clone();
        let number = self.visited.number;
        self.visited.number += late as i64;
        let run = profile
            .run_on(campaign, 12, until, || {
                for n in 1..=late as i64 {
                    let soon = Utc::now() + Duration::milliseconds(3 + 2 * n);
                    shown.insert(0, dated_post(soon, number + n));
                }
                shown.clone()
            })
            .await;
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let job = run.claim.job_id;
        self.visited.profile.reads_anew = false;
        self.visited.feed = shown;
        self.visited.note(job, opened);
        let pages = self.visited.profile.opened[opened..].to_vec();
        assert_eq!(
            run.claim.visit_contract,
            (!before_visits).then_some(1),
            "{at}"
        );
        self.check_share(job, before_visits, &at);
        self.check_pages(&pages, &at);
        let cutoff = run
            .claim
            .scope
            .as_ref()
            .unwrap()
            .published_at_or_before
            .utc();
        if first && until != Until::Loading {
            self.check_order(&pages, &handled, cutoff, &at);
        }
        for code in &pages {
            if let Some(left) = self.fails.get_mut(code).filter(|left| left.0 > 0) {
                *left = (left.0 - 1, left.1 + 1);
                self.failed.insert(code.clone());
            }
        }
        self.check_list(&run, until, cutoff, &at);
        // A post that failed keeps a job open that has room for it. The next run tries it again.
        if until == Until::Done && !self.visited.profile.held {
            return End::Done;
        }
        if self.random.below(5) > 0 {
            return End::Cut;
        }
        self.visited.profile.goes_dark = false;
        let claim = self.visited.profile.claim(campaign).await;
        assert_eq!(claim.job_id, job, "{at}");
        self.visited.profile.give_up(&claim).await;
        self.visited.profile.check_before_the_next_job().await;
        self.open_list = None;
        End::GivenUp
    }
    /// A job opens the posts of one visit and no more. What an app of before opened stays.
    fn check_share(&mut self, job: Uuid, before_visits: bool, at: &str) {
        let pages = &self
            .visited
            .jobs
            .iter()
            .find(|(known, _)| *known == job)
            .unwrap()
            .1;
        let posts = pages.iter().collect::<HashSet<_>>().len();
        let share = self.shares.entry(job).or_insert(50);
        if before_visits {
            *share = posts.max(50);
        }
        assert!(posts <= *share, "{at}: {posts} posts in one job");
    }
    /// A page is opened once, and once more each time that it failed.
    fn check_pages(&self, pages: &[String], at: &str) {
        for code in pages {
            let times = self
                .visited
                .profile
                .opened
                .iter()
                .filter(|page| *page == code)
                .count();
            let failed = self.fails.get(code).map_or(0, |fails| fails.1);
            assert!(
                times <= 1 + failed,
                "{at}: {code} was opened {times} times after {failed} failures"
            );
        }
    }
    /// The new posts are the first pages of a job, the newest first: those that came after the
    /// whole list was read, and those of the last week.
    fn check_order(
        &self,
        pages: &[String],
        handled: &HashSet<String>,
        began: DateTime<Utc>,
        at: &str,
    ) {
        let recent = began - Duration::days(7);
        let mut new: Vec<_> = self
            .visited
            .feed
            .iter()
            // The server cannot know that a post was deleted before its page is asked for.
            .chain(&self.gone)
            .filter(|post| !handled.contains(&post.code) && !self.failed.contains(&post.code))
            .filter(|post| post.published <= began && (self.later(post) || post.published > recent))
            .collect();
        new.sort_by_key(|post| std::cmp::Reverse(post.published));
        let new: Vec<_> = new.into_iter().map(|post| post.code.clone()).collect();
        let first = pages.len().min(new.len());
        assert_eq!(
            pages[..first],
            new[..first],
            "{at}: the new posts are not the first"
        );
    }
    /// It came after the first posts of the profile.
    fn later(&self, post: &Post) -> bool {
        post.published > Utc::now() - Duration::days(29)
    }
    /// Once the whole list was read, a reading goes as far as the posts that no closed reading
    /// saw, and a little further to be sure.
    fn check_list(&mut self, run: &Run, until: Until, cutoff: DateTime<Utc>, at: &str) {
        let job = run.claim.job_id;
        let seen: Vec<String> = self.visited.feed[..run.loaded]
            .iter()
            .filter(|post| post.published <= cutoff)
            .map(|post| post.code.clone())
            .collect();
        if self.read_whole {
            let unknown = self
                .visited
                .feed
                .iter()
                .filter(|post| !self.known.contains(&post.code))
                .count();
            assert_ne!(run.mode, "bootstrap", "{at}: the whole list is read again");
            assert!(
                run.loaded <= unknown + 24,
                "{at}: {} posts loaded for {unknown} new ones",
                run.loaded
            );
            self.loaded += run.loaded;
        }
        let worked = matches!(until, Until::Worked(_));
        let closes = match run.mode {
            "head" if until != Until::Loading => {
                self.known.extend(seen);
                false
            }
            "bootstrap" => {
                self.open_list = (until != Until::Loading).then_some((job, seen));
                !worked
            }
            // It ends the reading that an earlier run of the job made.
            "continued" => !worked,
            _ => false,
        };
        if closes && let Some((_, seen)) = self.open_list.take_if(|(reader, _)| *reader == job) {
            self.known.extend(seen);
            self.read_whole = true;
        }
    }
    /// The history to its end: every post is collected or skipped.
    async fn until_the_end(&mut self) {
        let mut campaign = Uuid::new_v4();
        let mut first = true;
        while !first || self.visited.profile.handled != self.all() {
            assert!(
                self.runs < 400,
                "seed {}: the visits do not come to an end",
                self.seed
            );
            // Mostly between two visits, and now and then while a job rests.
            if self.read_whole && (first || self.random.below(3) == 0) {
                self.publish();
            }
            first = self.run(campaign, first).await != End::Cut;
            if first {
                campaign = Uuid::new_v4();
            }
        }
    }
    /// Two visits more find nothing, and the database has each post once.
    async fn check_the_end(&mut self, world: &World) -> (usize, usize, usize) {
        let profile = &mut self.visited.profile;
        (profile.visits, profile.goes_dark) = (true, false);
        profile.fails.clear();
        let pages = profile.opened.len();
        for _ in 0..2 {
            let run = self.visited.visit().await;
            assert_eq!((run.mode, run.loaded), ("head", 24), "seed {}", self.seed);
        }
        let profile = &self.visited.profile;
        assert_eq!(profile.opened.len(), pages, "seed {}", self.seed);
        let failures: usize = self.fails.values().map(|fails| fails.1).sum();
        let posts = self.visited.feed.len() + self.gone.len();
        assert_eq!(pages, posts + failures, "seed {}", self.seed);
        assert!(self.fails.values().all(|fails| fails.0 == 0));
        let rows: Vec<(String, i64, i64, String)> = sqlx::query_as("SELECT p.shortcode,count(*) FILTER (WHERE t.job_state='accepted'),count(*) FILTER (WHERE t.job_state='acquisition_skipped'),p.status FROM library.posts p JOIN library.profiles f ON f.id=p.profile_id LEFT JOIN library.job_posts t ON t.post_id=p.id WHERE f.username=$1 GROUP BY p.id")
            .bind(&profile.name)
            .fetch_all(&world.pool)
            .await
            .unwrap();
        assert_eq!(rows.len(), posts, "seed {}", self.seed);
        for (code, accepted, skipped, status) in rows {
            let skip = profile.skips.contains(&code);
            assert_eq!(accepted, i64::from(!skip), "seed {}: {code}", self.seed);
            assert_eq!(skipped > 0, skip, "seed {}: {code}", self.seed);
            assert_eq!(status == "complete", !skip, "seed {}: {code}", self.seed);
        }
        (self.visited.jobs.len(), self.runs, self.loaded)
    }
}

/// A profile is collected in visits, and everything happens to it that can: the runs are cut
/// at any place and resumed or given up, the computer is switched off, another browser goes on,
/// new posts come between the visits and during them, posts are deleted, some pages fail a few
/// times and some never open, and an app of before begins a job now and then. No post is lost
/// and none is opened twice, no job opens more than its share, the whole list is read once, and
/// the new posts of each visit are its first pages.
///
/// The cuts come from the seed. Which old posts a job takes comes from its number, which the
/// server makes, so a seed does not give the same history twice.
async fn histories(world: &World, seeds: std::ops::RangeInclusive<u64>, posts: usize) {
    for seed in seeds {
        let started = std::time::Instant::now();
        let mut soak = Soak::new(world, seed, posts).await;
        soak.until_the_end().await;
        let posts = soak.all().len();
        let (jobs, runs, loaded) = soak.check_the_end(world).await;
        println!(
            "seed {seed}: {posts} posts in {jobs} jobs and {runs} runs, {loaded} posts of the list loaded after the first reading, {} s",
            started.elapsed().as_secs()
        );
    }
}
pub(super) async fn a_profile_survives_every_cut(world: &World) {
    histories(world, 1..=6, 200).await;
}
/// The list takes more than one request, and the work list of a job more than one page.
pub(super) async fn a_thousand_posts_survive_every_cut(world: &World) {
    histories(world, 7..=7, 1000).await;
}
