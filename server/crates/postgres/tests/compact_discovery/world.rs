//! A server with one app and profiles that are collected as the app does it.
use super::*;

#[derive(Clone)]
pub(super) struct Post {
    pub(super) code: String,
    pub(super) pin: Pin,
    pub(super) published: DateTime<Utc>,
}
/// Newest first, each one six hours older than the one before.
pub(super) fn posts(prefix: &str, count: usize) -> Vec<Post> {
    let newest = Utc.with_ymd_and_hms(2024, 6, 1, 3, 0, 0).unwrap();
    (0..count)
        .map(|n| Post {
            code: format!("{prefix}{n:04}"),
            pin: Pin::Unpinned,
            published: newest - Duration::hours(6 * n as i64),
        })
        .collect()
}
pub(super) fn codes(posts: &[Post]) -> HashSet<String> {
    posts.iter().map(|post| post.code.clone()).collect()
}
pub(super) fn wire(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub(super) struct World {
    pub(super) pool: PgPool,
    pub(super) config: ValidatedConfiguration,
    pub(super) configs: ConfigurationRepository,
    pub(super) agent: AuthenticatedAgent,
    pub(super) jobs: JobRepository,
    pub(super) scans: DiscoveryRepository,
    pub(super) posts: PostRepository,
    pub(super) finalizer: JobFinalizer,
}
/// How far one run goes.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Until {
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
pub(super) struct Run {
    pub(super) claim: ClaimResponse,
    pub(super) mode: &'static str,
    pub(super) loaded: usize,
}

impl World {
    pub(super) async fn connect() -> Self {
        let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
            .expect("Explicit disposable socket is required for this ignored test");
        let options = PgConnectOptions::new()
            .socket(&socket)
            .port(5432)
            .username("muselens_runtime")
            .database("muselens_review")
            .ssl_mode(PgSslMode::Disable);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .expect("Connect explicit fixture socket");
        let disconnected: bool = sqlx::query_scalar(
            "SELECT current_database()='muselens_review' AND current_setting('listen_addresses')=''",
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
            let registry = WorkerRegistry::new(pool.clone(), "discovery".into(), "fixture".into());
            let (life, _) = registry.admit_archive(archive, None).await.unwrap();
            registry
                .admit_archive(archive, Some(life.id))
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
                &EnrollmentRequest::decode(json!({"name":format!("discovery {}",Uuid::new_v4()),"os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":capabilities(&config),"enrollment_code":code})).unwrap(),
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
    pub(super) async fn profile(&self, name: &str) -> Profile<'_> {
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
            unopened: HashSet::new(),
            published: HashMap::new(),
            handled: HashSet::new(),
            reads_anew: false,
        }
    }
    pub(super) async fn activate(&self, rescan: bool) {
        let level = if rescan { "DEBUG" } else { "INFO" };
        self.set(json!({"run":{"rescan":rescan},"logging":{"level":level}}))
            .await;
    }
    pub(super) async fn set(&self, changes: Value) {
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
/// What an app of today says it can do.
pub(super) fn capabilities(config: &ValidatedConfiguration) -> Value {
    json!({"browser":"chrome","browsers":["chrome"],"client_processing_contracts":[1],"profile_scope_contracts":[1],"pace_contracts":[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[config.analysis_policy().unwrap().model_manifest_sha256],"analysis_policy_contracts":[2,3],"analysis_providers":["onnx_cpu"],"post_skip_contracts":[2,1],"queued_profile_selection_contracts":[1],"covered_posts_contracts":[1],"known_posts_contracts":[1],"resume_discovery_contracts":[1],"open_list_contracts":[1],"ownership_skip_contracts":[1],"claim_readiness_contracts":[1],"claim_conflict_reasons":true})
}
pub(super) fn lease(claim: &ClaimResponse) -> Value {
    json!({"run_id":claim.run_id,"lease_token":claim.lease_token,"fence_generation":claim.fence_generation})
}
/// The covered posts that the claim lists.
pub(super) fn covered(claim: &ClaimResponse) -> Option<HashSet<String>> {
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
pub(super) struct Profile<'a> {
    pub(super) world: &'a World,
    pub(super) name: String,
    /// Posts that the app cannot open.
    pub(super) skips: HashSet<String>,
    /// Posts that a job left for the next one, before their pages were opened.
    pub(super) unopened: HashSet<String>,
    pub(super) published: HashMap<String, DateTime<Utc>>,
    /// Collected or skipped, by any run.
    pub(super) handled: HashSet<String>,
    /// The earlier runs were made with another browser. Its reading of the list is not one to go
    /// on with, so the next run reads the list itself.
    pub(super) reads_anew: bool,
}
impl Profile<'_> {
    pub(super) async fn overrides(&self, value: Value) {
        sqlx::query("UPDATE library.profiles SET overrides=$1 WHERE username=$2")
            .bind(value)
            .bind(&self.name)
            .execute(&self.world.pool)
            .await
            .unwrap();
    }
    pub(super) async fn claim(&self, campaign: Uuid) -> ClaimResponse {
        let world = self.world;
        if self.reads_anew {
            sqlx::query("UPDATE library.job_runs SET browser_name='webkit' WHERE job_id IN (SELECT id FROM library.jobs WHERE campaign_id=$1)")
                .bind(campaign)
                .execute(&world.pool)
                .await
                .unwrap();
        }
        let capabilities = capabilities(&world.config);
        let request = ClaimRequest::decode(json!({"campaign_id":campaign,"browser_preference":"chrome","profile_username":self.name,"capabilities":capabilities})).unwrap();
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
    pub(super) async fn send(
        &self,
        claim: &ClaimResponse,
        scan: Value,
        posts: &[Post],
    ) -> muselens_core::Result<String> {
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
    pub(super) async fn give_up(&self, claim: &ClaimResponse) {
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
    pub(super) async fn release(&self, claim: &ClaimResponse) {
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
    pub(super) async fn work(&mut self, claim: &ClaimResponse, most: usize) {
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
            // An app refuses the whole answer when one value of it breaks the contract.
            page.validate().unwrap();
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
    pub(super) async fn post(&mut self, claim: &ClaimResponse, id: i64, code: &str) {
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
        // As the app does it: a post that the job leaves is not opened.
        let known = world
            .posts
            .resume_post(
                claim.job_id,
                world.agent.id,
                Uuid::new_v4(),
                code,
                &PostResumeRequest::decode(body.clone()).unwrap(),
            )
            .await
            .unwrap();
        let MutationReply::Fresh(known) = known else {
            panic!("Not repeated")
        };
        known.validate().unwrap();
        if known.terminal_for_job {
            assert_eq!(known.date_action.as_str(), "deferred_limit");
            self.unopened.insert(code.into());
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
    /// A run on the posts that `feed` returns after
    /// the claim, `per_load` at a time.
    pub(super) async fn run_on(
        &mut self,
        campaign: Uuid,
        per_load: usize,
        until: Until,
        feed: impl FnOnce() -> Vec<Post>,
    ) -> Run {
        let claim = self.claim(campaign).await;
        let feed = feed();
        self.published
            .extend(feed.iter().map(|post| (post.code.clone(), post.published)));
        let covered = covered(&claim).expect("The claim lists the covered posts");
        let most = match until {
            Until::Worked(count) => count,
            _ => usize::MAX,
        };
        let restart = if let Some(found) = claim.resume_discovery.clone() {
            // What an earlier run found comes first, whether its list ended or not.
            self.work(&claim, most).await;
            let run = |claim| Run {
                claim,
                mode: "continued",
                loaded: 0,
            };
            if matches!(until, Until::Worked(_)) {
                self.release(&claim).await;
                return run(claim);
            }
            if found.state != ResumeDiscoveryMode::Refresh {
                for pass in found.passes {
                    let scan = json!({"mode":found.mode,"pass_number":pass.pass_number,"reload_id":pass.reload_id,"batch_sequence":pass.next_batch_sequence,"final_batch":true,"reached_end":true,"coverage_incomplete":false});
                    self.send(&claim, scan, &[]).await.unwrap();
                }
                if until == Until::Done {
                    self.complete(&claim).await;
                } else {
                    self.release(&claim).await;
                }
                return run(claim);
            }
            // Nothing of an open list can end the job.
            assert!(self.seal(&claim).await.is_err());
            true
        } else {
            false
        };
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
        let first = |pass: i64, reload: Option<Uuid>, end: bool| {
            let mut scan = scan(pass, 1, reload, false, end);
            if restart && pass == 1 {
                scan["restart_checkpoint"] = json!(true);
            }
            scan
        };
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
            self.send(claim, first(1, passes[0].1, false), half)
                .await
                .unwrap();
            self.release(claim).await;
            return run;
        }
        for (pass, reload) in &passes {
            self.send(claim, first(*pass, *reload, end), seen)
                .await
                .unwrap();
        }
        // New posts first close and then work. A pass to the end inspects before.
        if mode == "head" {
            let state = self.send(claim, scan(1, 2, None, true, end), &[]).await;
            assert_eq!(state.unwrap(), "closed");
        }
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
        self.complete(claim).await;
        run
    }
    pub(super) async fn seal(&self, claim: &ClaimResponse) -> muselens_core::Result<()> {
        let request = JobCompleteRequest::decode(lease(claim)).unwrap();
        self.world
            .jobs
            .complete_job(claim.job_id, self.world.agent.id, &request, Uuid::new_v4())
            .await
            .map(|_| ())
    }
    pub(super) async fn complete(&self, claim: &ClaimResponse) {
        let world = self.world;
        self.seal(claim).await.unwrap();
        world.finalizer.finalize_sealed_jobs().await.unwrap();
        let state = world
            .jobs
            .job_status(claim.job_id, world.agent.id)
            .await
            .unwrap();
        assert_eq!(state.state.as_str(), "succeeded");
    }
    pub(super) async fn run(&mut self, feed: &[Post]) -> Run {
        self.run_on(Uuid::new_v4(), 12, Until::Done, || feed.to_vec())
            .await
    }
    /// What the next run would be told, without a run.
    pub(super) async fn next(&self) -> (String, HashSet<String>) {
        let claim = self.claim(Uuid::new_v4()).await;
        self.give_up(&claim).await;
        (
            claim.head_sync.bootstrap_status.as_str().to_owned(),
            covered(&claim).expect("The claim lists the covered posts"),
        )
    }
}
