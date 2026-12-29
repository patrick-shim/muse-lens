//! Which jobs begin and end, and which profile comes next.
use super::*;

/// An app that does not ask gets no list, and the rule from before still decides.
/// The next run of all these profiles, in its order.
pub(super) async fn run_of_all(world: &World) -> Vec<String> {
    let campaign = Uuid::new_v4();
    let request = ClaimRequest::decode(
        json!({"campaign_id":campaign,"browser_preference":"chrome","capabilities":capabilities(&world.config,true)}),
    )
    .unwrap();
    let claim = world.jobs.claim_job(&world.agent, &request, Uuid::new_v4());
    let ClaimOutcome::Fresh(claim) = claim.await.unwrap() else {
        panic!("The profiles must have work")
    };
    let order: Vec<String> = sqlx::query_scalar(
        "SELECT profiles.username FROM library.jobs
         JOIN library.profiles ON profiles.id=jobs.profile_id
         WHERE jobs.campaign_id=$1 ORDER BY jobs.campaign_position",
    )
    .bind(campaign)
    .fetch_all(&world.pool)
    .await
    .unwrap();
    assert_eq!(claim.profile.username, order[0]);
    sqlx::query(
        "UPDATE library.job_runs SET lease_expires_at=clock_timestamp()-interval '1 second'
         WHERE state IN ('leased','running')",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE campaign_id=$1")
        .bind(campaign)
        .execute(&world.pool)
        .await
        .unwrap();
    order
}
pub(super) async fn a_run_starts_with_profiles_that_need_only_new_posts(world: &World) {
    sqlx::query("UPDATE library.profiles SET enabled=false")
        .execute(&world.pool)
        .await
        .unwrap();
    // Created in another order than they are checked, and one never.
    let _never = world.profile("order_never").await;
    let mut later = world.profile("order_later").await;
    let mut moved = world.profile("order_moved").await;
    let mut early = world.profile("order_early").await;
    let from = |date: &str| json!({"selection":{"date_from":date,"date_to":"2030-01-01"}});
    moved.overrides(from("2024-05-30")).await;
    for profile in [&mut moved, &mut early, &mut later] {
        let feed = posts(&format!("{}x", profile.name.replace('_', "")), 14);
        profile.run(&feed).await;
    }
    assert_eq!(
        run_of_all(world).await,
        ["order_moved", "order_early", "order_later", "order_never"]
    );
    // A look that saw all new posts counts, although the job then failed.
    let campaign = Uuid::new_v4();
    let feed = posts("orderearlyx", 14);
    early.run_on(campaign, 12, Until::Worked(0), || feed).await;
    let claim = early.claim(campaign, true).await;
    early.give_up(&claim).await;
    assert_eq!(
        run_of_all(world).await,
        ["order_moved", "order_later", "order_early", "order_never"]
    );
    // Its complete pass left out older posts that the new start asks for.
    moved.overrides(from("2024-05-01")).await;
    assert_eq!(
        run_of_all(world).await,
        ["order_later", "order_early", "order_never", "order_moved"]
    );
    // The post limit left posts out of this complete pass, so another one is owed.
    let mut limited = from("2024-05-01");
    limited["run"] = json!({"post_limit":2});
    moved.overrides(limited).await;
    moved.run(&posts("ordermovedx", 20)).await;
    moved.overrides(from("2024-05-01")).await;
    assert_eq!(
        run_of_all(world).await,
        ["order_later", "order_early", "order_never", "order_moved"]
    );
    moved.run(&posts("ordermovedx", 20)).await;
    assert_eq!(
        run_of_all(world).await,
        ["order_later", "order_early", "order_moved", "order_never"]
    );
    // The owner asked for a complete pass of all.
    world.activate(true).await;
    assert_eq!(
        run_of_all(world).await,
        ["order_never", "order_later", "order_early", "order_moved"]
    );
    world.activate(false).await;
}

/// A job that waited for a month starts with the settings and the posts of today, also
/// when its own run goes on. One that started before keeps the time of its run.
pub(super) async fn a_job_begins_when_it_starts(world: &World) {
    sqlx::query("UPDATE library.profiles SET enabled=false")
        .execute(&world.pool)
        .await
        .unwrap();
    let started = world.profile("begin_started").await;
    let mut chosen = world.profile("begin_chosen").await;
    let _waits = world.profile("begin_waits").await;
    let campaign = Uuid::new_v4();
    let of_all = async || {
        let request = ClaimRequest::decode(
            json!({"campaign_id":campaign,"browser_preference":"chrome","capabilities":capabilities(&world.config,true)}),
        )
        .unwrap();
        let claim = world.jobs.claim_job(&world.agent, &request, Uuid::new_v4());
        match claim.await.unwrap() {
            ClaimOutcome::Fresh(claim) => *claim,
            _ => panic!("The profiles must have work"),
        }
    };
    let first = of_all().await;
    assert_eq!(first.profile.username, "begin_started");
    started.release(&first).await;
    // As the jobs that were made and started by the version before.
    let month = "interval '30 days'";
    for change in [
        format!("UPDATE library.campaigns SET created_at=created_at-{month} WHERE id=$1"),
        format!(
            "UPDATE library.jobs SET created_at=created_at-{month}-interval '1 second',started_at=started_at-{month} WHERE campaign_id=$1"
        ),
    ] {
        let change = sqlx::query(&change).bind(campaign);
        change.execute(&world.pool).await.unwrap();
    }
    world.set(json!({"logging":{"level":"WARNING"}})).await;
    let active: i64 = sqlx::query_scalar(
        "SELECT id FROM library.settings WHERE category='policy' AND name='download' AND active",
    )
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_ne!(first.configuration.revision_id, active);
    let cutoff = |claim: &ClaimResponse| claim.scope.as_ref().unwrap().published_at_or_before.utc();
    let now = Utc::now();
    // It was reserved in the old run, under another name. Its post of yesterday is collected.
    let mut yesterday = posts("Begin", 5);
    for post in &mut yesterday {
        post.published = now - Duration::days(1);
    }
    let rename = async |from: &str, to: &str| {
        sqlx::query("UPDATE library.profiles SET username=$2 WHERE username=$1")
            .bind(from)
            .bind(to)
            .execute(&world.pool)
            .await
            .unwrap();
    };
    rename("begin_chosen", "begin_renamed").await;
    chosen.name = "begin_renamed".into();
    let run = chosen.run(&yesterday).await;
    assert_eq!(run.claim.profile.username, "begin_renamed");
    let job: i64 = sqlx::query_scalar("SELECT count(*) FROM library.jobs JOIN library.profiles ON profiles.id=profile_id WHERE username='begin_renamed'")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(job, 1, "The waiting job was used");
    assert_eq!(run.claim.configuration.revision_id, active);
    assert!(cutoff(&run.claim) >= now);
    assert_eq!(chosen.handled, codes(&yesterday));
    assert_eq!(chosen.next().await.1, codes(&yesterday));
    // The old run goes on with the job that had started, and then with the waiting one.
    let again = of_all().await;
    assert_eq!(again.job_id, first.job_id);
    assert_eq!(
        again.configuration.revision_id,
        first.configuration.revision_id
    );
    let made: DateTime<Utc> =
        sqlx::query_scalar("SELECT created_at FROM library.campaigns WHERE id=$1")
            .bind(campaign)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert_eq!(cutoff(&again), made);
    started.give_up(&again).await;
    let last = of_all().await;
    assert_eq!(last.profile.username, "begin_waits");
    assert_eq!(last.configuration.revision_id, active);
    assert!(cutoff(&last) >= now);
    // Interrupted and continued, it stays the same.
    started.release(&last).await;
    let again = of_all().await;
    assert_eq!(cutoff(&again), cutoff(&last));
    started.give_up(&again).await;
    // An app that waits for one profile knows it under the name that it asked for.
    let campaign = Uuid::new_v4();
    let request = ClaimRequest::decode(json!({"campaign_id":campaign,"browser_preference":"chrome","profile_username":"begin_renamed","capabilities":capabilities(&world.config,true)})).unwrap();
    let checking = world.jobs.clone().with_archive_check();
    let refused = checking.claim_job(&world.agent, &request, Uuid::new_v4());
    assert!(refused.await.is_err());
    rename("begin_renamed", "begin_once_more").await;
    let claim = world.jobs.claim_job(&world.agent, &request, Uuid::new_v4());
    let ClaimOutcome::Fresh(claim) = claim.await.unwrap() else {
        panic!("The profile must have work")
    };
    assert_eq!(claim.profile.username, "begin_renamed");
    started.give_up(&claim).await;
    world.activate(false).await;
}

/// The posts of a list that was closed are opened by the next run, when the job was
/// cancelled at work or while it waited.
pub(super) async fn a_cancelled_job_leaves_no_post_behind(world: &World) {
    let admin = JobAdministrationRepository::new(world.pool.clone());
    for (at, (opened, waiting)) in [(0, false), (3, false), (0, true), (3, true)]
        .into_iter()
        .enumerate()
    {
        let mut profile = world.profile(&format!("cancelled_{at}")).await;
        let old = posts(&format!("Cancel{at}x"), 60);
        profile.run(&old).await;
        let mut feed = posts(&format!("Cancel{at}n"), 40);
        for post in &mut feed {
            post.published += Duration::days(30);
        }
        feed.extend(old);
        let campaign = Uuid::new_v4();
        let run = profile
            .run_on(campaign, 12, Until::Worked(opened), || feed.clone())
            .await;
        assert_eq!(run.mode, "head");
        // Three more were only looked at: they have a date but are not finished.
        let claim = profile.claim(campaign, true).await;
        let scan = |batch, last| json!({"mode":"head","pass_number":1,"reload_id":null,"batch_sequence":batch,"final_batch":last,"reached_end":false,"coverage_incomplete":false});
        let sent = profile.send(&claim, scan(1, false), &feed[..run.loaded]);
        sent.await.unwrap();
        let closed = profile.send(&claim, scan(2, true), &[]).await;
        assert_eq!(closed.unwrap(), "closed");
        for post in &feed[10..13] {
            let mut body = lease(&claim);
            body["published_at_utc"] = json!(wire(post.published));
            body["observed_at"] = json!(wire(Utc::now()));
            let request = PostInspectionRequest::decode(body).unwrap();
            let (job, key) = (claim.job_id, Uuid::new_v4());
            let reply = world
                .posts
                .inspect_post(job, world.agent.id, key, &post.code, &request);
            reply.await.unwrap();
        }
        profile.release(&claim).await;
        if waiting {
            let queue = admin.preview_queue_cancel(&[run.claim.job_id]).await;
            let targets: Vec<_> = queue.unwrap().iter().map(|job| job.target).collect();
            let done = admin.cancel_queue_jobs(&targets, "fixture").await;
            assert_eq!(done.unwrap(), 1);
        } else {
            let claim = profile.claim(campaign, true).await;
            admin.cancel_job(claim.job_id, "fixture").await.unwrap();
            profile.release(&claim).await;
        }
        let state: String = sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
            .bind(run.claim.job_id)
            .fetch_one(&world.pool)
            .await
            .unwrap();
        assert_eq!(state, "cancelled");
        // Newer posts on top, so that the grid is not even scrolled to all old ones.
        let mut newer = posts(&format!("Cancel{at}z"), 1);
        newer[0].published += Duration::days(60);
        newer.extend(feed);
        let dated: i64 = sqlx::query_scalar("SELECT count(*) FROM library.posts WHERE shortcode LIKE $1 AND published_at_utc IS NOT NULL AND status<>'complete'")
            .bind(format!("Cancel{at}n%"))
            .fetch_one(&world.pool)
            .await
            .unwrap();
        assert_eq!(dated, 3 + opened as i64);
        profile.run(&newer).await;
        assert_eq!(profile.handled, codes(&newer), "{opened} {waiting}");
    }
}

/// A profile that is switched off or removed holds up nobody. Nothing that was collected is
/// lost, and once it is back the next run opens every post that was not finished.
pub(super) async fn a_profile_that_is_off_is_skipped(world: &World) {
    let enable = |name: &'static str, on: bool, archived: bool| {
        sqlx::query("UPDATE library.profiles SET enabled=$2,archived_at=CASE WHEN $3 THEN clock_timestamp() END WHERE username=$1")
            .bind(name)
            .bind(on)
            .bind(archived)
            .execute(&world.pool)
    };
    sqlx::query("UPDATE library.profiles SET enabled=false")
        .execute(&world.pool)
        .await
        .unwrap();
    let mut capable = capabilities(&world.config, true);
    capable["claim_readiness_contracts"] = json!([1]);
    let ask = async |campaign: Uuid, held: Option<Uuid>, one: Option<&str>| {
        let mut capable = capable.clone();
        capable["held_job"] = json!(held);
        let request = ClaimRequest::decode(
            json!({"campaign_id":campaign,"browser_preference":"chrome","capabilities":capable,"profile_username":one}),
        )
        .unwrap();
        world
            .jobs
            .claim_job(&world.agent, &request, Uuid::new_v4())
            .await
    };
    let claim = async |campaign: Uuid| ask(campaign, None, None).await;
    let fresh = |outcome| match outcome {
        Ok(ClaimOutcome::Fresh(claim)) => claim,
        _ => panic!("There must be work"),
    };
    let state = async |job: Uuid| -> String {
        sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
            .bind(job)
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    let mut first = world.profile("off_1").await;
    let _second = world.profile("off_2").await;
    let mut third = world.profile("off_3").await;
    sqlx::query("UPDATE library.profiles SET selection_weight=CASE username WHEN 'off_1' THEN 3 WHEN 'off_2' THEN 2 ELSE 1 END WHERE username LIKE 'off\\__'")
        .execute(&world.pool)
        .await
        .unwrap();
    let campaign = Uuid::new_v4();
    let begun = fresh(claim(campaign).await);
    assert_eq!(begun.profile.username, "off_1");
    let feed = posts("OffOnex", 14);
    let scan = |batch, last| json!({"mode":"bootstrap","pass_number":1,"reload_id":null,"batch_sequence":batch,"final_batch":last,"reached_end":last,"coverage_incomplete":false});
    first.send(&begun, scan(1, false), &feed).await.unwrap();
    first.send(&begun, scan(2, true), &[]).await.unwrap();
    first.published = feed.iter().map(|p| (p.code.clone(), p.published)).collect();
    first.work(&begun, 5).await;
    let done = first.handled.clone();
    assert_eq!(done.len(), 5);
    first.release(&begun).await;

    // One was begun and is removed now, one never began and is switched off.
    enable("off_1", false, true).await.unwrap();
    enable("off_2", false, false).await.unwrap();
    // Another run ends them. The app that holds the first one learns it however often it
    // asks, and gets no other job before it let go.
    let another = world.profile("off_0").await;
    let one = fresh(ask(Uuid::new_v4(), None, Some("off_0")).await);
    assert_eq!(state(begun.job_id).await, "cancelled");
    another.give_up(&one).await;
    enable("off_0", false, false).await.unwrap();
    for _ in 0..2 {
        let told = ask(campaign, Some(begun.job_id), None).await.err().unwrap();
        assert_eq!(told.code, "claim_profile_unavailable");
    }
    let status = world.jobs.job_status(begun.job_id, world.agent.id).await;
    assert!(status.unwrap().terminal);
    let next = fresh(claim(campaign).await);
    assert_eq!(next.profile.username, "off_3");
    third.give_up(&next).await;
    assert!(matches!(claim(campaign).await, Ok(ClaimOutcome::NoWork)));
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.jobs WHERE campaign_id=$1 AND state NOT IN ('cancelled','failed')",
    )
    .bind(campaign)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.job_posts states JOIN library.post_photos photos USING(post_id)
         WHERE states.job_id=$1 AND states.job_state='accepted' AND photos.status='skipped_video'",
    )
    .bind(begun.job_id)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(kept, 5);

    // Back again: both take part, and no post is missing.
    enable("off_1", true, false).await.unwrap();
    enable("off_2", true, false).await.unwrap();
    first.run(&feed).await;
    assert_eq!(first.handled, codes(&feed));
    let campaign = Uuid::new_v4();
    let job = fresh(claim(campaign).await);
    assert_eq!(job.profile.username, "off_1");
    // While a computer works on it, a profile that is switched off goes on to its end.
    enable("off_1", false, false).await.unwrap();
    assert!(!matches!(
        claim(Uuid::new_v4()).await,
        Ok(ClaimOutcome::Fresh(_))
    ));
    assert_eq!(state(job.job_id).await, "leased");
    first.give_up(&job).await;
    let after = fresh(claim(campaign).await);
    assert_eq!(after.profile.username, "off_2");
    third.name = "off_2".into();
    third.give_up(&after).await;

    // A run of this one profile waits for it instead, and goes on with the same job.
    enable("off_1", true, false).await.unwrap();
    enable("off_2", true, false).await.unwrap();
    let single = Uuid::new_v4();
    let one = fresh(ask(single, None, Some("off_1")).await);
    first.release(&one).await;
    enable("off_1", false, true).await.unwrap();
    let told = ask(single, Some(one.job_id), Some("off_1")).await;
    assert_eq!(told.err().unwrap().code, "claim_profile_unavailable");
    let other = fresh(claim(Uuid::new_v4()).await);
    assert_eq!(other.profile.username, "off_2");
    third.give_up(&other).await;
    assert_eq!(state(one.job_id).await, "queued");
    enable("off_1", true, false).await.unwrap();
    let again = fresh(ask(single, Some(one.job_id), Some("off_1")).await);
    assert_eq!(again.job_id, one.job_id);
    first.give_up(&again).await;
}

pub(super) async fn an_older_app_sees_no_change(world: &World) {
    let mut profile = world.profile("older").await;
    let feed = posts("Older", 60);
    profile.skips = feed
        .iter()
        .take(30)
        .step_by(3)
        .map(|p| p.code.clone())
        .collect();
    profile.run(&feed).await;
    let claim = profile.claim(Uuid::new_v4(), false).await;
    assert_eq!(covered(&claim), None);
    // Its own rule still decides: 24 posts without the 8 skipped ones are too few.
    let scan = |batch, last| json!({"mode":"head","pass_number":1,"reload_id":null,"batch_sequence":batch,"final_batch":last,"reached_end":false,"coverage_incomplete":false});
    assert!(
        profile
            .send(&claim, scan(1, true), &feed[..24])
            .await
            .is_err()
    );
    profile
        .send(&claim, scan(1, false), &feed[..24])
        .await
        .unwrap();
    let state = profile.send(&claim, scan(2, true), &feed[..36]).await;
    assert_eq!(state.unwrap(), "closed");
    profile.give_up(&claim).await;
}

/// A computer has three of four profiles for itself. A run of all goes past them, also when it had
/// them already, and takes them when nobody came for days.
pub(super) async fn a_run_of_all_leaves_out_what_a_computer_chose(world: &World) {
    let store = ChosenRepository::new(world.pool.clone());
    let owner = world.pool.connect_options().as_ref().clone();
    let owner = PgPool::connect_with(owner.username("postgres"))
        .await
        .unwrap();
    let set = async |sql: &'static str| {
        sqlx::raw_sql(sql).execute(&world.pool).await.unwrap();
    };
    set("UPDATE library.profiles SET enabled=false").await;
    let mut profiles = Vec::new();
    for name in ["kept_1", "kept_2", "kept_3", "kept_4"] {
        profiles.push(world.profile(name).await);
    }
    set("UPDATE library.profiles SET selection_weight=CASE username WHEN 'kept_1' THEN 3 WHEN 'kept_2' THEN 2 ELSE 1 END WHERE username LIKE 'kept%'").await;
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id::bigint FROM library.profiles WHERE username LIKE 'kept%' ORDER BY username",
    )
    .fetch_all(&world.pool)
    .await
    .unwrap();
    let claim = async |campaign: Uuid| {
        let request = ClaimRequest::decode(
            json!({"campaign_id":campaign,"browser_preference":"chrome","capabilities":capabilities(&world.config,true)}),
        )
        .unwrap();
        let id = Uuid::new_v4();
        match world.jobs.claim_job(&world.agent, &request, id).await {
            Ok(ClaimOutcome::Fresh(claim)) => Some(*claim),
            Ok(ClaimOutcome::NoWork) => None,
            _ => panic!("There must be an answer"),
        }
    };
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at)
         VALUES(gen_random_uuid(),'desktop','other','macos',1,true,clock_timestamp()) RETURNING id",
    )
    .fetch_one(&owner)
    .await
    .unwrap();
    let choose = async |computer: Uuid, set: u8, profiles: &[i64]| {
        let change = ChosenChange {
            profiles: profiles.to_vec(),
            every: Every::Week,
            set: Some(set),
            take: profiles.to_vec(),
            computer: None,
            was: None,
        };
        store.choose(computer, &change).await.unwrap();
    };

    // The run began the first one and has the others in line when three of them are chosen.
    let campaign = Uuid::new_v4();
    let begun = claim(campaign).await.unwrap();
    assert_eq!(begun.profile.username, "kept_1");
    choose(other, 1, &[ids[0], ids[1], ids[3]]).await;
    profiles[0].release(&begun).await;
    let again = claim(campaign).await.unwrap();
    assert_eq!(again.job_id, begun.job_id, "what was begun is finished");
    profiles[0].give_up(&again).await;
    let next = claim(campaign).await.unwrap();
    assert_eq!(next.profile.username, "kept_3");
    assert_eq!(store.late().await.unwrap(), None);

    // Four days later its computer has not come. The same run takes back what it had left out.
    store.there().await.unwrap();
    set("UPDATE library.settings SET document=jsonb_set(document,'{since}','1') WHERE category='chosen' AND name='there';
         UPDATE library.settings SET document=(SELECT jsonb_object_agg(key,jsonb_set(value,'{due}',to_jsonb((value->>'due')::bigint-345600))) FROM jsonb_each(document)) WHERE category='chosen' AND name='plans';
         UPDATE library.job_runs SET last_heartbeat_at=last_heartbeat_at-interval '4 days' WHERE state NOT IN ('leased','running')").await;
    assert_eq!(store.late().await.unwrap(), None, "a run of all goes on");
    profiles[2].give_up(&next).await;
    assert_eq!(store.late().await.unwrap().unwrap().0, 3);
    let taken = claim(campaign).await.unwrap();
    assert_eq!(taken.profile.username, "kept_2");

    // That this computer helped out with one of them leaves the others late.
    profiles[1].give_up(&taken).await;
    let taken = claim(campaign).await.unwrap();
    assert_eq!(taken.profile.username, "kept_4");

    // This computer has two of them now, in a set each, and only what it does by itself counts for its part of the day.
    profiles[3].give_up(&taken).await;
    assert!(claim(campaign).await.is_none());
    choose(world.agent.id, 1, &ids[1..2]).await;
    choose(world.agent.id, 2, &ids[..1]).await;
    // Another suite may have met a 429 in this database, and the next one counts for itself.
    let forget = async || {
        sqlx::raw_sql("DELETE FROM library.settings WHERE category LIKE 'pace%'")
            .execute(&owner)
            .await
            .unwrap();
    };
    forget().await;
    let pace = PaceRepository::new(world.pool.clone(), vec![7; 32]).unwrap();
    let action = PaceAskRequest::decode(json!({"login":"71000000009","wants":"action"})).unwrap();
    let counted = async || -> i64 {
        let answer = pace.ask(world.agent.id, Uuid::new_v4(), &action).await;
        assert!(
            answer.as_ref().is_ok_and(|answer| answer.granted),
            "{answer:?}"
        );
        sqlx::query_scalar("SELECT coalesce(sum((one->>1)::bigint),0)::bigint FROM library.settings, jsonb_array_elements(document->'chosen') one WHERE category='pace_together'")
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    assert_eq!(counted().await, 0);
    let own = profiles[0].claim(Uuid::new_v4(), true).await;
    assert_eq!(counted().await, 1);
    profiles[0].give_up(&own).await;
    for set in [1, 2] {
        choose(world.agent.id, set, &[]).await;
    }
    choose(other, 1, &[]).await;
    forget().await;
    owner.close().await;
    // For the suite of the chosen ones, which starts without it.
    set("UPDATE library.settings SET document='{\"since\":0,\"seen\":0}' WHERE category='chosen' AND name='there'").await;
}
