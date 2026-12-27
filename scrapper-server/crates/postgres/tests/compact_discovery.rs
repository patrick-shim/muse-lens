//! New posts through the real repositories: which posts are covered, when a scan may
//! stop, and that no post is missed. Ignored, explicitly socket-gated synthetic rows.
use chrono::{DateTime, Duration, SecondsFormat, TimeZone, Utc};
use scrapper_core::{
    configuration::{ValidatedConfiguration, default_configuration},
    contracts::{Validate, agents::*, discovery::*, jobs::*},
    control::*,
    coverage::{LoadedPost, NextStep, Pin, ScanMode, next_step},
};
use scrapper_postgres::{
    agents::{AgentAdministrationRepository, AgentRepository},
    archives::ArchiveRegistryRepository,
    configurations::ConfigurationRepository,
    discovery::DiscoveryRepository,
    jobs::{JobAdministrationRepository, JobRepository},
    posts::PostRepository,
    profiles::ProfileRepository,
    schema::BrowserCapacity,
    worker::{jobs::JobFinalizer, registry::WorkerRegistry},
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone)]
struct Post {
    code: String,
    pin: Pin,
    published: DateTime<Utc>,
}
/// Newest first, each one six hours older than the one before.
fn posts(prefix: &str, count: usize) -> Vec<Post> {
    let newest = Utc.with_ymd_and_hms(2024, 6, 1, 3, 0, 0).unwrap();
    (0..count)
        .map(|n| Post {
            code: format!("{prefix}{n:04}"),
            pin: Pin::Unpinned,
            published: newest - Duration::hours(6 * n as i64),
        })
        .collect()
}
fn codes(posts: &[Post]) -> HashSet<String> {
    posts.iter().map(|post| post.code.clone()).collect()
}
fn wire(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Micros, true)
}

struct World {
    pool: PgPool,
    config: ValidatedConfiguration,
    configs: ConfigurationRepository,
    agent: AuthenticatedAgent,
    jobs: JobRepository,
    scans: DiscoveryRepository,
    posts: PostRepository,
    finalizer: JobFinalizer,
}
/// How far one run goes.
#[derive(Clone, Copy, PartialEq)]
enum Until {
    Done,
    /// This many posts of the work list, then the computer gives the job back.
    Worked(usize),
    /// Before the scan can close.
    Loading,
    /// The first of the two passes of a full rescan.
    FirstPass,
    /// Closed and every post opened, but the job is not completed.
    Closed,
}
struct Run {
    claim: ClaimResponse,
    mode: &'static str,
    loaded: usize,
}

impl World {
    async fn connect() -> Self {
        let socket = std::env::var_os("SCRAPPER_COMPACT_FIXTURE_SOCKET")
            .expect("Explicit disposable socket is required for this ignored test");
        let options = PgConnectOptions::new()
            .socket(&socket)
            .port(5432)
            .username("instagram_runtime")
            .database("scrapper_u10_review")
            .ssl_mode(PgSslMode::Disable);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .expect("Connect explicit fixture socket");
        let disconnected: bool = sqlx::query_scalar(
            "SELECT current_database()='scrapper_u10_review' AND current_setting('listen_addresses')=''",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(disconnected);
        // Other tests of this fixture may have left computers at work.
        sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp()-interval '1 second' WHERE state IN ('leased','running')")
            .execute(&pool).await.unwrap();
        let config = default_configuration().unwrap();
        let configs = ConfigurationRepository::new(pool.clone());
        let revision = configs
            .create_config_revision(&config, "fixture", None)
            .await
            .unwrap();
        configs
            .activate_config(revision.id, "fixture")
            .await
            .unwrap();
        let archives = ArchiveRegistryRepository::new(pool.clone());
        if archives.list_server_archives().await.unwrap().is_empty() {
            let archive = Uuid::new_v4();
            archives
                .register_server_archive(
                    ArchiveRegistration {
                        location_key: "compact_fixture",
                        archive_uuid: archive,
                        enabled: true,
                        scanner_source_id: None,
                        scanner_relative_prefix: None,
                        clear_scanner_binding: false,
                    },
                    "fixture",
                )
                .await
                .unwrap();
            WorkerRegistry::new(pool.clone(), "discovery".into(), "fixture".into())
                .mark_archive_healthy(archive)
                .await
                .unwrap();
        }
        let code = AgentAdministrationRepository::new(pool.clone())
            .create_enrollment_code("fixture", None, 15)
            .await
            .unwrap();
        let agents = AgentRepository::new(pool.clone(), 1, vec![42; 64]).unwrap();
        let enrolled = agents
            .enroll_agent(
                &EnrollmentRequest::decode(json!({"name":format!("discovery {}",Uuid::new_v4()),"os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":capabilities(&config,true),"enrollment_code":code})).unwrap(),
                Uuid::new_v4(),
            )
            .await
            .unwrap();
        let agent = agents
            .authenticate_agent(
                enrolled.agent_id,
                &enrolled.agent_token,
                AuthenticationMode::ReadOnly,
            )
            .await
            .unwrap();
        Self {
            jobs: JobRepository::new(pool.clone(), 600, vec![42; 64])
                .unwrap()
                .with_capacity(BrowserCapacity::Dedicated),
            scans: DiscoveryRepository::new(pool.clone()),
            posts: PostRepository::new(pool.clone()),
            finalizer: JobFinalizer::new(pool.clone()),
            pool,
            config,
            configs,
            agent,
        }
    }
    async fn profile(&self, name: &str) -> Profile<'_> {
        ProfileRepository::new(self.pool.clone())
            .create_profile(
                NewProfile {
                    username: name,
                    folder: name,
                    enabled: true,
                    selection_weight: 1,
                },
                "fixture",
            )
            .await
            .unwrap();
        Profile {
            world: self,
            name: name.into(),
            skips: HashSet::new(),
            published: HashMap::new(),
            handled: HashSet::new(),
        }
    }
    async fn activate(&self, rescan: bool) {
        let level = if rescan { "DEBUG" } else { "INFO" };
        self.set(json!({"run":{"rescan":rescan},"logging":{"level":level}}))
            .await;
    }
    async fn set(&self, changes: Value) {
        let mut document = self.config.as_value().clone();
        for (section, values) in changes.as_object().unwrap() {
            for (name, value) in values.as_object().unwrap() {
                document[section][name] = value.clone();
            }
        }
        let config = ValidatedConfiguration::new(document).unwrap();
        let revision = self
            .configs
            .create_config_revision(&config, "fixture", None)
            .await
            .unwrap();
        self.configs
            .activate_config(revision.id, "fixture")
            .await
            .unwrap();
    }
}
fn capabilities(config: &ValidatedConfiguration, covered: bool) -> Value {
    let mut value = json!({"browser":"webkit","browsers":["webkit"],"client_processing_contracts":[1],"profile_scope_contracts":[1],"pace_contracts":[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[config.analysis_policy().unwrap().model_manifest_sha256],"analysis_policy_contracts":[2],"analysis_providers":["onnx_cpu"],"post_skip_contracts":[2,1],"queued_profile_selection_contracts":[1]});
    if covered {
        value["covered_posts_contracts"] = json!([1]);
    }
    value
}
fn lease(claim: &ClaimResponse) -> Value {
    json!({"run_id":claim.run_id,"lease_token":claim.lease_token,"fence_generation":claim.fence_generation})
}
/// What the claim tells an app that asked for covered posts.
fn covered(claim: &ClaimResponse) -> Option<HashSet<String>> {
    let value = serde_json::to_value(claim).unwrap();
    let list = value.get("covered_posts")?.as_array().unwrap().clone();
    let set: HashSet<_> = list
        .iter()
        .map(|code| code.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(set.len(), list.len(), "no post is listed twice");
    Some(set)
}

/// One profile and an app that behaves as the specification says.
struct Profile<'a> {
    world: &'a World,
    name: String,
    /// Posts that the app cannot open.
    skips: HashSet<String>,
    published: HashMap<String, DateTime<Utc>>,
    /// Collected or skipped, by any run.
    handled: HashSet<String>,
}
impl Profile<'_> {
    async fn overrides(&self, value: Value) {
        sqlx::query("UPDATE library.profiles SET overrides=$1 WHERE username=$2")
            .bind(value)
            .bind(&self.name)
            .execute(&self.world.pool)
            .await
            .unwrap();
    }
    async fn claim(&self, campaign: Uuid, covered: bool) -> ClaimResponse {
        let world = self.world;
        let request = ClaimRequest::decode(json!({"campaign_id":campaign,"profile_username":self.name,"capabilities":capabilities(&world.config,covered)})).unwrap();
        match world
            .jobs
            .claim_job(&world.agent, &request, Uuid::new_v4())
            .await
            .unwrap()
        {
            ClaimOutcome::Fresh(value) => *value,
            _ => panic!("The profile must have work"),
        }
    }
    async fn send(
        &self,
        claim: &ClaimResponse,
        scan: Value,
        posts: &[Post],
    ) -> scrapper_core::Result<String> {
        let mut value = lease(claim);
        value["scan"] = scan;
        value["posts"] = posts
            .iter()
            .enumerate()
            .map(|(at, post)| {
                let pin = match post.pin {
                    Pin::Unknown => "unknown",
                    Pin::Pinned => "pinned",
                    Pin::Unpinned => "unpinned",
                };
                json!({"shortcode":post.code,"canonical_url":format!("https://www.instagram.com/p/{}/",post.code),"position":at+1,"pin_state":pin,"membership_state":"verified"})
            })
            .collect();
        let request = DiscoveryRequest::decode(value).unwrap();
        self.world
            .scans
            .discover_posts(claim.job_id, self.world.agent.id, Uuid::new_v4(), &request)
            .await
            .map(|reply| match reply {
                MutationReply::Fresh(value) => value.scan_state.as_str().to_owned(),
                MutationReply::Replayed(_) => panic!("Not repeated"),
            })
    }
    async fn give_up(&self, claim: &ClaimResponse) {
        let mut body = lease(claim);
        body["error_type"] = json!("Fixture");
        body["error_message"] = json!("Given up");
        body["retryable"] = json!(false);
        self.world
            .jobs
            .fail_job(
                claim.job_id,
                self.world.agent.id,
                &JobFailRequest::decode(body).unwrap(),
                Uuid::new_v4(),
            )
            .await
            .unwrap();
    }
    async fn release(&self, claim: &ClaimResponse) {
        let mut body = lease(claim);
        body["reason"] = json!("Fixture");
        self.world
            .jobs
            .release_job(
                claim.job_id,
                self.world.agent.id,
                &JobReleaseRequest::decode(body).unwrap(),
                Uuid::new_v4(),
            )
            .await
            .unwrap();
    }
    async fn work(&mut self, claim: &ClaimResponse, most: usize) {
        let mut after = 0;
        let mut open = Vec::new();
        loop {
            let mut body = lease(claim);
            body["after_post_id"] = json!(after);
            body["limit"] = json!(200);
            body["post_skips"] = json!(true);
            let page = self
                .world
                .jobs
                .job_worklist(
                    claim.job_id,
                    self.world.agent.id,
                    &JobWorklistRequest::decode(body).unwrap(),
                )
                .await
                .unwrap();
            open.extend(
                page.posts
                    .into_iter()
                    .map(|p| (p.discovery_position, p.post_id, p.shortcode)),
            );
            match page.next_after_post_id {
                Some(next) => after = next,
                None => break,
            }
        }
        open.sort();
        let undecided: Vec<i64> = sqlx::query_scalar(
            "SELECT post_id FROM library.job_posts WHERE job_id=$1 AND job_state='discovered'",
        )
        .bind(claim.job_id)
        .fetch_all(&self.world.pool)
        .await
        .unwrap();
        for (_, id, code) in open
            .into_iter()
            .filter(|(_, id, _)| undecided.contains(id))
            .take(most)
        {
            self.post(claim, id, &code).await;
        }
    }
    async fn post(&mut self, claim: &ClaimResponse, id: i64, code: &str) {
        let world = self.world;
        let mut body = lease(claim);
        if self.skips.contains(code) {
            body["stage"] = json!("navigation");
            body["reason"] = json!("navigation_failed");
            body["attempts"] = json!(3);
            world
                .posts
                .skip_post(
                    claim.job_id,
                    world.agent.id,
                    Uuid::new_v4(),
                    code,
                    &PostSkipRequest::decode(body).unwrap(),
                )
                .await
                .unwrap();
            self.handled.insert(code.into());
            return;
        }
        body["published_at_utc"] = json!(wire(self.published[code]));
        body["observed_at"] = json!(wire(Utc::now()));
        let reply = world
            .posts
            .inspect_post(
                claim.job_id,
                world.agent.id,
                Uuid::new_v4(),
                code,
                &PostInspectionRequest::decode(body).unwrap(),
            )
            .await
            .unwrap();
        let MutationReply::Fresh(reply) = reply else {
            panic!("Not repeated")
        };
        if reply.date_action.as_str() == "process" {
            // One video stands for the photos. Their way to the archive is tested elsewhere.
            sqlx::query("INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at) VALUES($1,1,'video','video','skipped_video',false,0,'x','x') ON CONFLICT DO NOTHING")
                .bind(id).execute(&world.pool).await.unwrap();
            sqlx::query("UPDATE library.job_posts SET job_state='accepted',carousel_complete=true,expected_assets=1 WHERE job_id=$1 AND post_id=$2")
                .bind(claim.job_id).bind(id).execute(&world.pool).await.unwrap();
            self.handled.insert(code.into());
        }
    }
    /// A run of an app that knows covered posts, on the posts that `feed` returns after
    /// the claim, `per_load` at a time.
    async fn run_on(
        &mut self,
        campaign: Uuid,
        per_load: usize,
        until: Until,
        feed: impl FnOnce() -> Vec<Post>,
    ) -> Run {
        let claim = self.claim(campaign, true).await;
        let feed = feed();
        self.published
            .extend(feed.iter().map(|post| (post.code.clone(), post.published)));
        let covered = covered(&claim).expect("The claim lists the covered posts");
        let mode = if claim.job_type.as_str() == "scan" {
            "full_rescan"
        } else if claim.head_sync.bootstrap_status.as_str() == "ready" {
            "head"
        } else {
            "bootstrap"
        };
        let loaded: Vec<_> = feed
            .iter()
            .map(|post| LoadedPost {
                post_code: &post.code,
                pin: post.pin,
                covered: covered.contains(&post.code),
            })
            .collect();
        let scan_mode = if mode == "head" {
            ScanMode::NewPosts
        } else {
            ScanMode::Everything
        };
        let mut count = 0;
        let step = loop {
            count = (count + per_load).min(feed.len());
            let step = next_step(scan_mode, &loaded[..count], count == feed.len());
            if step != NextStep::Scroll {
                break step;
            }
        };
        let seen = &feed[..count];
        let end = step == NextStep::StopAtProfileEnd;
        let scan = |pass: i64, batch: i64, reload: Option<Uuid>, last: bool, end: bool| json!({"mode":mode,"pass_number":pass,"reload_id":reload,"batch_sequence":batch,"final_batch":last,"reached_end":end,"coverage_incomplete":false});
        let passes: Vec<_> = if mode == "full_rescan" {
            vec![(1, Some(Uuid::new_v4())), (2, Some(Uuid::new_v4()))]
        } else {
            vec![(1, None)]
        };
        let run = Run {
            claim,
            mode,
            loaded: count,
        };
        let claim = &run.claim;
        if until == Until::Loading {
            let half = &seen[..count / 2];
            self.send(claim, scan(1, 1, passes[0].1, false, false), half)
                .await
                .unwrap();
            self.release(claim).await;
            return run;
        }
        for (pass, reload) in &passes {
            self.send(claim, scan(*pass, 1, *reload, false, end), seen)
                .await
                .unwrap();
        }
        // New posts first close and then work. A pass to the end inspects before.
        if mode == "head" {
            let state = self.send(claim, scan(1, 2, None, true, end), &[]).await;
            assert_eq!(state.unwrap(), "closed");
        }
        let most = match until {
            Until::Worked(count) => count,
            _ => usize::MAX,
        };
        self.work(claim, most).await;
        if matches!(until, Until::Worked(_)) {
            self.release(claim).await;
            return run;
        }
        if mode != "head" {
            for (pass, reload) in passes {
                let state = self
                    .send(claim, scan(pass, 2, reload, true, true), &[])
                    .await
                    .unwrap();
                let expected = if mode == "full_rescan" && pass == 1 {
                    "reload_required"
                } else {
                    "closed"
                };
                assert_eq!(state, expected);
                if until == Until::FirstPass {
                    self.release(claim).await;
                    return run;
                }
            }
        }
        if until == Until::Closed {
            self.release(claim).await;
            return run;
        }
        let world = self.world;
        world
            .jobs
            .complete_job(
                claim.job_id,
                world.agent.id,
                &JobCompleteRequest::decode(lease(claim)).unwrap(),
                Uuid::new_v4(),
            )
            .await
            .unwrap();
        world.finalizer.finalize_sealed_jobs().await.unwrap();
        let state = world
            .jobs
            .job_status(claim.job_id, world.agent.id)
            .await
            .unwrap();
        assert_eq!(state.state.as_str(), "succeeded");
        run
    }
    async fn run(&mut self, feed: &[Post]) -> Run {
        self.run_on(Uuid::new_v4(), 12, Until::Done, || feed.to_vec())
            .await
    }
    /// What the next run would be told, without a run.
    async fn next(&self) -> (String, HashSet<String>) {
        let claim = self.claim(Uuid::new_v4(), true).await;
        self.give_up(&claim).await;
        (
            claim.head_sync.bootstrap_status.as_str().to_owned(),
            covered(&claim).expect("The claim lists the covered posts"),
        )
    }
}

/// The table of core/src/coverage.rs, asked of the server.
async fn the_server_checks_the_stop_rule(world: &World) {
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
        let claim = profile.claim(Uuid::new_v4(), true).await;
        assert_eq!(claim.head_sync.bootstrap_status.as_str(), "ready", "{why}");
        assert_eq!(covered(&claim), Some(codes(&known)), "{why}");
        let scan = json!({"mode":"head","pass_number":1,"reload_id":null,"batch_sequence":1,"final_batch":true,"reached_end":false,"coverage_incomplete":false});
        let state = profile.send(&claim, scan, &feed).await;
        assert_eq!(state.is_ok(), closes, "{why}");
        profile.give_up(&claim).await;
    }
}

async fn an_interrupted_scan_covers_nothing(world: &World) {
    let mut profile = world.profile("interrupted").await;
    let feed = posts("Stop", 60);
    let campaign = Uuid::new_v4();
    for until in [Until::Loading, Until::Worked(20)] {
        let run = profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(run.mode, "bootstrap");
        assert_eq!(covered(&run.claim), Some(HashSet::new()));
    }
    let run = profile
        .run_on(campaign, 12, Until::Done, || feed.clone())
        .await;
    assert_eq!(run.loaded, 60);
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    // Nothing to collect: one look at the top is enough.
    assert_eq!(profile.run(&feed).await.loaded, 24);
    // A scan that closed and then stopped decided only about the posts it opened.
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
    let claim = profile.claim(campaign, true).await;
    let mut expected = codes(&feed);
    expected.extend(codes(&grown[..3]));
    assert_eq!(covered(&claim), Some(expected));
    profile.give_up(&claim).await;
}

async fn a_skipped_post_is_covered(world: &World) {
    let mut profile = world.profile("skipped").await;
    let feed = posts("Skip", 80);
    // Every other post, so that the rule before could not find its marks.
    profile.skips = feed.iter().step_by(2).map(|p| p.code.clone()).collect();
    profile.run(&feed).await;
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    let run = profile.run(&feed).await;
    assert_eq!((run.mode, run.loaded), ("head", 24));
}

async fn a_post_after_the_cutoff_is_collected_next(world: &World) {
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

async fn a_post_limit_leaves_no_gap(world: &World) {
    let mut profile = world.profile("limited").await;
    let feed = posts("Limit", 50);
    profile.overrides(json!({"run":{"post_limit":20}})).await;
    // A limited first pass covers nothing and is repeated until one leaves out nothing.
    for (handled, status, count) in [(20, "partial", 0), (40, "partial", 0), (50, "ready", 50)] {
        let run = profile.run(&feed).await;
        assert_eq!((run.mode, run.loaded), ("bootstrap", 50));
        assert_eq!(profile.handled.len(), handled);
        let next = profile.next().await;
        assert_eq!((next.0.as_str(), next.1.len()), (status, count));
    }
    // More new posts than the limit.
    let mut newer = posts("Newer", 30);
    for post in &mut newer {
        post.published += Duration::days(30);
    }
    let grown = [newer.clone(), feed.clone()].concat();
    // Stopped before the limit was reached: it may still leave out posts.
    let campaign = Uuid::new_v4();
    profile
        .run_on(campaign, 12, Until::Worked(5), || grown.clone())
        .await;
    let claim = profile.claim(campaign, true).await;
    assert_eq!(covered(&claim), Some(codes(&feed)));
    profile.give_up(&claim).await;
    let run = profile.run(&grown).await;
    assert_eq!((run.mode, run.loaded), ("head", 48));
    assert_eq!(profile.next().await, ("ready".into(), codes(&feed)));
    profile.run(&grown).await;
    assert!(profile.handled.is_superset(&codes(&newer)));
    assert_eq!(profile.next().await.1, codes(&grown));
}

/// The posts that the second scan of a job adds do not undo its first one.
async fn a_limited_job_scans_twice(world: &World) {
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
        let run = profile
            .run_on(campaign, 24, Until::Done, || feed.clone())
            .await;
        assert_eq!((run.mode, run.loaded), ("head", 24), "{name}");
        assert_eq!(profile.handled, codes(&feed), "{name}");
    }
}

async fn a_date_range_can_move(world: &World) {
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

    // The start moves back. An interrupted and a limited full pass do not end that.
    profile.overrides(range(90, 0)).await;
    let (status, known) = profile.next().await;
    assert_eq!(status, "partial");
    assert!(known.contains(&feed[99].code) && !known.contains(&feed[80].code));
    let campaign = Uuid::new_v4();
    let run = profile
        .run_on(campaign, 12, Until::Worked(3), || feed.clone())
        .await;
    assert_eq!((run.mode, run.loaded), ("bootstrap", 100));
    let claim = profile.claim(campaign, true).await;
    assert_eq!(claim.head_sync.bootstrap_status.as_str(), "partial");
    profile.give_up(&claim).await;
    let mut limited = range(90, 0);
    limited["run"] = json!({"post_limit":5});
    profile.overrides(limited).await;
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
    assert_eq!(profile.next().await.0, "partial");
    profile.overrides(range(90, 0)).await;
    assert_eq!(profile.run(&feed).await.mode, "bootstrap");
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

async fn a_requested_full_pass_is_repeated_until_one_closes(world: &World) {
    let mut profile = world.profile("requested").await;
    let feed = posts("Asked", 40);
    profile.run(&feed).await;
    for until in [Until::Worked(0), Until::FirstPass] {
        world.activate(true).await;
        let campaign = Uuid::new_v4();
        let run = profile.run_on(campaign, 12, until, || feed.clone()).await;
        assert_eq!(run.mode, "full_rescan");
        let claim = profile.claim(campaign, true).await;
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

/// An app that does not ask gets no list, and the rule from before still decides.
/// The next run of all these profiles, in its order.
async fn run_of_all(world: &World) -> Vec<String> {
    let campaign = Uuid::new_v4();
    let request = ClaimRequest::decode(
        json!({"campaign_id":campaign,"capabilities":capabilities(&world.config,true)}),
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
async fn a_run_starts_with_profiles_that_need_only_new_posts(world: &World) {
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
async fn a_job_begins_when_it_starts(world: &World) {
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
            json!({"campaign_id":campaign,"capabilities":capabilities(&world.config,true)}),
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
    let request = ClaimRequest::decode(json!({"campaign_id":campaign,"profile_username":"begin_renamed","capabilities":capabilities(&world.config,true)})).unwrap();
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
async fn a_cancelled_job_leaves_no_post_behind(world: &World) {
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
async fn a_profile_that_is_off_is_skipped(world: &World) {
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
            json!({"campaign_id":campaign,"capabilities":capable,"profile_username":one}),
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
    assert!(claim(Uuid::new_v4()).await.is_err() || state(begun.job_id).await == "cancelled");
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

async fn an_older_app_sees_no_change(world: &World) {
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

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}
/// The histories of the design simulation with everything that ends a scan early:
/// interruptions, late posts, skips, post limits, moved ranges and older jobs resumed.
async fn random_histories_miss_no_post(world: &World) {
    let (mut heads, mut to_the_end) = (0, 0);
    for seed in 1..=4_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut profile = world.profile(&format!("random_{seed}")).await;
        let length = 40 + random.below(40);
        let mut feed = posts(&format!("Random{seed}x"), length);
        let mut added = 0;
        let mut campaign = Uuid::new_v4();
        let mut resumed = false;
        let mut setting = json!({});
        // Seen by a scan that closed, while its job stopped before it opened all of them.
        let mut unopened = HashSet::new();
        for round in 0..=10 {
            // The last run has no limit and no range, so every post has to be there.
            let last = round == 10;
            if last && resumed {
                let claim = profile.claim(campaign, true).await;
                profile.give_up(&claim).await;
                (campaign, resumed) = (Uuid::new_v4(), false);
            }
            let per_load = [12, 24, 48][random.below(3)];
            let mut fresh = |count: usize, random: &mut Random, skips: &mut HashSet<String>| {
                (0..count)
                    .map(|_| {
                        added += 1;
                        let code = format!("Random{seed}n{added}");
                        if random.below(8) == 0 {
                            skips.insert(code.clone());
                        }
                        Post {
                            code,
                            pin: Pin::Unpinned,
                            published: Utc::now(),
                        }
                    })
                    .collect::<Vec<_>>()
            };
            let count = random.below(20);
            for post in fresh(count, &mut random, &mut profile.skips) {
                feed.insert(0, post);
            }
            for _ in 0..random.below(3) {
                let at = random.below(feed.len());
                feed.remove(at);
            }
            if !resumed {
                setting = json!({});
                if !last && random.below(6) == 0 {
                    let from = feed[random.below(feed.len())].published;
                    let to = Utc::now() + Duration::days([-1, 2][random.below(2)]);
                    let day = |time| world.config.publication_date(&time).unwrap().to_string();
                    if day(from) <= day(to) {
                        setting["selection"] = json!({"date_from":day(from),"date_to":day(to)});
                    }
                }
                if !last && random.below(5) == 0 {
                    setting["run"] = json!({"post_limit":1+random.below(12)});
                }
                profile.overrides(setting.clone()).await;
            }
            let until = match random.below(6) {
                0 => Until::Loading,
                1 | 2 => Until::Worked(random.below(20)),
                _ => Until::Done,
            };
            let until = if last { Until::Done } else { until };
            let late = if random.below(3) == 0 {
                random.below(5)
            } else {
                0
            };
            let mut skips = std::mem::take(&mut profile.skips);
            // The posts have to be known before the run, so publish them ahead of time.
            for mut post in fresh(late, &mut random, &mut skips) {
                post.published += Duration::milliseconds(1_500);
                feed.insert(0, post);
            }
            profile.skips = skips;
            let mut shown = feed.clone();
            for _ in 0..random.below(4) {
                let at = random.below(shown.len());
                let mut post = shown.remove(at);
                post.pin = Pin::Pinned;
                shown.insert(0, post);
            }
            let before = profile.handled.clone();
            let run = profile
                .run_on(campaign, per_load, until, || shown.clone())
                .await;
            if late > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(1_600)).await;
            }
            // Covered means collected, skipped or older than the start that applies now.
            let mut merged = world.config.as_value().clone();
            if setting["selection"].is_object() {
                merged["selection"] = setting["selection"].clone();
            }
            let config = ValidatedConfiguration::new(merged).unwrap();
            let from = config.as_value()["selection"]["date_from"].as_str();
            for code in covered(&run.claim).unwrap().difference(&before) {
                let day = config.publication_date(&profile.published[code]).unwrap();
                assert!(
                    unopened.contains(code) || from.is_some_and(|from| *day.to_string() < *from),
                    "seed {seed}, round {round}: {code} is not covered"
                );
            }
            if run.mode == "head" && matches!(until, Until::Worked(_)) {
                unopened.extend(shown[..run.loaded].iter().map(|post| post.code.clone()));
            }
            if until != Until::Done {
                resumed = random.below(2) == 0;
                if !resumed {
                    let claim = profile.claim(campaign, true).await;
                    profile.give_up(&claim).await;
                    campaign = Uuid::new_v4();
                }
                continue;
            }
            campaign = Uuid::new_v4();
            resumed = false;
            if run.mode == "head" {
                heads += 1;
                to_the_end += usize::from(run.loaded == shown.len());
            }
            let cutoff = run
                .claim
                .scope
                .as_ref()
                .unwrap()
                .published_at_or_before
                .utc();
            let limited = setting["run"]["post_limit"].is_number();
            let missed: Vec<_> = feed
                .iter()
                .filter(|post| {
                    let day = config.publication_date(&post.published).unwrap();
                    post.published <= cutoff
                        && config.select_post(day, 0).as_str() == "process"
                        && !profile.handled.contains(&post.code)
                })
                .map(|post| &post.code)
                .collect();
            assert!(
                limited || missed.is_empty(),
                "seed {seed}, round {round}: {} missed {missed:?}",
                run.mode
            );
        }
    }
    println!("{heads} runs for new posts, {to_the_end} of them to the end");
    assert!(heads > 5 && to_the_end * 2 < heads);
}

/// The tests share one database with one active configuration.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
macro_rules! database_tests {
    ($($name:ident: $check:ident),+ $(,)?) => {$(
        #[tokio::test]
        #[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
        async fn $name() {
            let _turn = ONE_AT_A_TIME.lock().await;
            let world = World::connect().await;
            $check(&world).await;
            world.pool.close().await;
        }
    )+};
}
database_tests! {
    older_app: an_older_app_sees_no_change,
    stop_rule: the_server_checks_the_stop_rule,
    interrupted: an_interrupted_scan_covers_nothing,
    skipped: a_skipped_post_is_covered,
    cutoff: a_post_after_the_cutoff_is_collected_next,
    post_limit: a_post_limit_leaves_no_gap,
    limited_twice: a_limited_job_scans_twice,
    date_range: a_date_range_can_move,
    requested: a_requested_full_pass_is_repeated_until_one_closes,
    random_histories: random_histories_miss_no_post,
    begins: a_job_begins_when_it_starts,
    off: a_profile_that_is_off_is_skipped,
    cancelled: a_cancelled_job_leaves_no_post_behind,
    run_order: a_run_starts_with_profiles_that_need_only_new_posts,
}
