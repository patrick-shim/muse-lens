//! An app refuses an answer that breaks the contract as a whole.
use super::*;

async fn worklist(world: &World, claim: &ClaimResponse) -> JobWorklistResponse {
    let mut body = lease(claim);
    body["after_post_id"] = json!(0);
    body["limit"] = json!(200);
    body["post_skips"] = json!(true);
    let request = JobWorklistRequest::decode(body).unwrap();
    let list = world
        .jobs
        .job_worklist(claim.job_id, world.agent.id, &request);
    list.await.unwrap()
}
fn head(batch: i64, incomplete: bool) -> Value {
    json!({"mode":"head","pass_number":1,"reload_id":null,"batch_sequence":batch,"final_batch":false,"reached_end":false,"coverage_incomplete":incomplete})
}

/// A post that was skipped, then collected, and whose owner the grid cannot tell now.
pub(super) async fn a_skip_of_another_job_is_of_a_verified_post(world: &World) {
    let mut profile = world.profile("skip_kept").await;
    profile.continues = true;
    let feed = posts("Kept", 3);
    profile.skips = [feed[0].code.clone()].into();
    profile.run(&feed).await;
    sqlx::query("UPDATE library.posts SET status='complete' WHERE shortcode=$1")
        .bind(&feed[0].code)
        .execute(&world.pool)
        .await
        .unwrap();
    let claim = profile.claim(Uuid::new_v4(), true).await;
    let mut body = lease(&claim);
    body["scan"] = head(1, false);
    body["posts"] = json!([{"shortcode":feed[0].code,"position":1,"pin_state":"unpinned","membership_state":"unresolved",
        "canonical_url":format!("https://www.instagram.com/p/{}/",feed[0].code)}]);
    let request = DiscoveryRequest::decode(body).unwrap();
    let sent = world
        .scans
        .discover_posts(claim.job_id, world.agent.id, Uuid::new_v4(), &request);
    sent.await.unwrap();
    let state = "SELECT membership_state FROM library.job_posts WHERE job_id=$1 AND job_state='acquisition_skipped'";
    let state = sqlx::query_scalar::<_, String>(state).bind(claim.job_id);
    assert_eq!(state.fetch_one(&world.pool).await.unwrap(), "verified");
    // As the server of before kept it.
    sqlx::query("UPDATE library.job_posts SET membership_state='unresolved' WHERE job_id=$1")
        .bind(claim.job_id)
        .execute(&world.pool)
        .await
        .unwrap();
    let list = worklist(world, &claim).await;
    list.validate().unwrap();
    assert_eq!(list.posts.len(), 1);
    assert_eq!(list.posts[0].membership_state, MembershipState::Verified);
    // A pass that could not see everything ends with nothing more, and stays open.
    let state = profile.send(&claim, head(2, true), &[]).await;
    assert_eq!(state.unwrap(), "accepting");
    profile.give_up(&claim).await;
}

/// The app hears a refusal that it can go on from, and nothing is kept. Once the server is right,
/// the same request gets its answer.
pub(super) async fn an_answer_that_breaks_the_contract_changes_nothing(world: &World) {
    let mut profile = world.profile("broken_answer").await;
    let feed = posts("Broken", 2);
    profile.run(&feed).await;
    let generation = async |value: i32| {
        sqlx::query("UPDATE library.profiles SET anchor_generation=$1 WHERE username=$2")
            .bind(value)
            .bind("broken_answer")
            .execute(&world.pool)
            .await
            .unwrap();
    };
    let mut capabilities = capabilities(&world.config, true);
    capabilities["resume_discovery_contracts"] = json!([1]);
    capabilities["open_list_contracts"] = json!([1]);
    let request = ClaimRequest::decode(json!({"campaign_id":Uuid::new_v4(),"browser_preference":"chrome","profile_username":"broken_answer","capabilities":capabilities})).unwrap();
    let id = Uuid::new_v4();
    let claim = || world.jobs.claim_job(&world.agent, &request, id);
    generation(-1).await;
    let error = claim().await.err().expect("The answer breaks the contract");
    assert_eq!(error.reason(), Some(Refusal::RecordBroken));
    generation(1).await;
    let ClaimOutcome::Fresh(claim) = claim().await.unwrap() else {
        panic!("Nothing was kept of the first answer")
    };
    profile
        .send(&claim, head(1, false), &posts("BrokenNew", 1))
        .await
        .unwrap();
    let post = worklist(world, &claim).await.posts.remove(0);
    profile.skips = [post.shortcode.clone()].into();
    profile.post(&claim, post.post_id, &post.shortcode).await;
    let slides = async |value: Option<i32>| {
        sqlx::query("UPDATE library.job_posts SET expected_assets=$1 WHERE job_id=$2")
            .bind(value)
            .bind(claim.job_id)
            .execute(&world.pool)
            .await
            .unwrap();
    };
    let mut body = lease(&claim);
    body["post_skips"] = json!(true);
    let request = PostResumeRequest::decode(body).unwrap();
    let (job, code, id) = (claim.job_id, &post.shortcode, Uuid::new_v4());
    let resume = || {
        world
            .posts
            .resume_post(job, world.agent.id, id, code, &request)
    };
    // Counted, and not known to be all. Only this post is left out.
    slides(Some(5)).await;
    let error = resume().await.err().expect("Its fields contradict");
    assert_eq!(error.reason(), Some(Refusal::PostClosed));
    slides(None).await;
    assert!(matches!(resume().await, Ok(MutationReply::Fresh(_))));
    profile.give_up(&claim).await;
}

/// An app of before says membership of it, and nobody who reads what waits knows that word.
pub(super) async fn a_post_of_another_account_only_waits(world: &World) {
    let profile = world.profile("others_post").await;
    let feed = posts("Others", 2);
    let claim = profile.claim(Uuid::new_v4(), true).await;
    let mut scan = head(1, false);
    scan["mode"] = json!("bootstrap");
    profile.send(&claim, scan, &feed).await.unwrap();
    let mut body = lease(&claim);
    body["stage"] = json!("membership");
    body["reason"] = json!("membership_unverified");
    let request = PostDeferRequest::decode(body).unwrap();
    let id = Uuid::new_v4();
    let defer = || {
        world
            .posts
            .defer_post(claim.job_id, world.agent.id, id, &feed[0].code, &request)
    };
    let MutationReply::Fresh(reply) = defer().await.unwrap() else {
        panic!("Not repeated")
    };
    assert_eq!(reply.state, PostDeferResponseState::DeferredError);
    assert!(matches!(defer().await, Ok(MutationReply::Replayed(_))));
    let kept: (String, String, String) = sqlx::query_as(
        "SELECT job_state,defer_stage,defer_reason FROM library.job_posts WHERE job_id=$1 AND post_id=$2",
    )
    .bind(claim.job_id)
    .bind(reply.post_id)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    let kept = (kept.0.as_str(), kept.1.as_str(), kept.2.as_str());
    assert_eq!(kept, ("deferred_error", "navigation", "navigation_failed"));
    profile.give_up(&claim).await;
}

pub(super) async fn a_computer_has_a_name_that_can_be_read(world: &World) {
    let code = AgentAdministrationRepository::new(world.pool.clone())
        .create_enrollment_code("fixture", None, 15)
        .await
        .unwrap();
    let agents = AgentRepository::new(world.pool.clone(), 1, vec![42; 64]).unwrap();
    let request = EnrollmentRequest::decode(json!({"name":"거실\u{202e}  맥","os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":{},"enrollment_code":code})).unwrap();
    let enrolled = agents.enroll_agent(&request, Uuid::new_v4()).await.unwrap();
    let name: String = sqlx::query_scalar("SELECT name FROM library.clients WHERE id=$1")
        .bind(enrolled.agent_id)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(name, "거실 맥");
}

/// A list that never closed covers nothing, and the app still sees whose profile it is.
pub(super) async fn known_posts_come_without_a_closed_list(world: &World) {
    let mut profile = world.profile("known_posts").await;
    profile.continues = true;
    let feed = posts("Known", 9);
    profile
        .published
        .extend(feed.iter().map(|post| (post.code.clone(), post.published)));
    // Ends with the list open.
    let claim = profile.claim(Uuid::new_v4(), true).await;
    let mut scan = head(1, false);
    scan["mode"] = json!("bootstrap");
    profile.send(&claim, scan, &feed).await.unwrap();
    let list = worklist(world, &claim).await.posts;
    let id = |at: usize| {
        let post = list.iter().find(|post| post.shortcode == feed[at].code);
        post.unwrap().post_id
    };
    // The first has a photo and was then not found any more, the next two only did not open,
    // and the fourth has only videos.
    let photo: i64 = sqlx::query_scalar("INSERT INTO library.photos(byte_size,sha256,blake3,hash_completeness,created_at,first_observed_at) VALUES(1,repeat('c',64),repeat('d',64),'legacy_dual_hash','x','x') RETURNING id")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at,file_id) VALUES($1,1,'one','photo','saved',false,1,'x','x',$2)")
        .bind(id(0))
        .bind(photo)
        .execute(&world.pool)
        .await
        .unwrap();
    for post in &feed[..3] {
        let mut body = lease(&claim);
        body["stage"] = json!("navigation");
        body["reason"] = json!("navigation_failed");
        let request = PostDeferRequest::decode(body).unwrap();
        let (job, agent) = (claim.job_id, world.agent.id);
        let defer = world
            .posts
            .defer_post(job, agent, Uuid::new_v4(), &post.code, &request);
        defer.await.unwrap();
    }
    profile.post(&claim, id(3), &feed[3].code).await;
    // The list did not say whose this one is.
    sqlx::query(
        "UPDATE library.job_posts SET membership_state='unresolved' WHERE job_id=$1 AND post_id=$2",
    )
    .bind(claim.job_id)
    .bind(id(8))
    .execute(&world.pool)
    .await
    .unwrap();
    profile.give_up(&claim).await;

    let request = |known: bool, name: &str| {
        let mut capabilities = capabilities(&world.config, true);
        if known {
            capabilities["known_posts_contracts"] = json!([1]);
        }
        ClaimRequest::decode(json!({"campaign_id":Uuid::new_v4(),"browser_preference":"chrome","profile_username":name,"capabilities":capabilities})).unwrap()
    };
    let claim = async |request: &ClaimRequest, id: Uuid| {
        let ClaimOutcome::Fresh(claim) = world
            .jobs
            .claim_job(&world.agent, request, id)
            .await
            .unwrap()
        else {
            panic!("The profile must have work")
        };
        *claim
    };
    let older = claim(&request(false, "known_posts"), Uuid::new_v4()).await;
    assert!(older.known_posts.is_none());
    profile.give_up(&older).await;

    let (asked, once) = (request(true, "known_posts"), Uuid::new_v4());
    let told = claim(&asked, once).await;
    assert!(covered(&told).unwrap().is_empty());
    let expected: Vec<_> = [0, 3, 4, 5, 6, 7].map(|at| feed[at].code.clone()).into();
    assert_eq!(told.known_posts.as_ref(), Some(&expected));
    let ClaimOutcome::Replayed(again) = world
        .jobs
        .claim_job(&world.agent, &asked, once)
        .await
        .unwrap()
    else {
        panic!("The same request gets the same answer")
    };
    assert_eq!(again.body, serde_json::to_value(&told).unwrap());
    profile.give_up(&told).await;

    // Posts of another profile are not known here.
    let stranger = world.profile("known_nothing").await;
    let nothing = claim(&request(true, "known_nothing"), Uuid::new_v4()).await;
    assert_eq!(nothing.known_posts, Some(vec![]));
    stranger.give_up(&nothing).await;

    let mut closed = world.profile("known_closed").await;
    closed.run(&posts("KnownClosed", 5)).await;
    let enough = claim(&request(true, "known_closed"), Uuid::new_v4()).await;
    assert_eq!(covered(&enough).unwrap().len(), 5);
    assert_eq!(enough.known_posts.as_ref().map(Vec::len), Some(5));
    closed.give_up(&enough).await;
}
