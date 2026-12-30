//! Ignored, explicitly socket-gated synthetic integration; no production transport.
use muselens_core::{
    computers::connecting::{ComputerDesk, ConnectionDesk, ConnectionKey},
    contracts::{Validate, agents::*, computers::ConnectionAsk, discovery::*, jobs::*},
    photos::photo_catalog::PhotoCatalog,
    services::control::*,
    setup::configuration::{ValidatedConfiguration, default_configuration},
};
use muselens_postgres::{
    archive::archives::ArchiveRegistryRepository,
    base::{connection::SESSION, schema::BrowserCapacity},
    collection::{
        discovery::DiscoveryRepository,
        jobs::{JobAdministrationRepository, JobRepository},
    },
    computers::{
        agents::{AgentAdministrationRepository, AgentRepository},
        connections::Connections,
    },
    photos::worker::registry::WorkerRegistry,
    profiles::{configurations::ConfigurationRepository, directory::ProfileRepository},
    screens::administration::AdministrationReadRepository,
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use uuid::Uuid;

fn capabilities(config: &ValidatedConfiguration) -> Value {
    json!({"browser":"webkit","browsers":["webkit"],"client_processing_contracts":[1],"profile_scope_contracts":[1],"pace_contracts":[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[config.analysis_policy().unwrap().model_manifest_sha256],"analysis_policy_contracts":[2],"analysis_providers":["onnx_cpu"],"claim_readiness_contracts":[1],"claim_conflict_reasons":true})
}
fn claim_value(value: ClaimOutcome) -> ClaimResponse {
    match value {
        ClaimOutcome::Fresh(value) => *value,
        ClaimOutcome::Replayed(value) => serde_json::from_value(value.body).unwrap(),
        ClaimOutcome::NoWork => panic!("Synthetic profile must be eligible"),
    }
}
fn lease(claim: &ClaimResponse) -> Value {
    json!({"run_id":claim.run_id,"lease_token":claim.lease_token,"fence_generation":claim.fence_generation})
}
async fn enroll(pool: &PgPool, config: &ValidatedConfiguration, name: &str) -> AuthenticatedAgent {
    let code = AgentAdministrationRepository::new(pool.clone())
        .create_enrollment_code("fixture", None, 15)
        .await
        .unwrap();
    let repository = AgentRepository::new(pool.clone(), 1, vec![42; 64]).unwrap();
    let request=EnrollmentRequest::decode(json!({"name":name,"os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":capabilities(config),"enrollment_code":code})).unwrap();
    let id = Uuid::new_v4();
    let enrolled = repository.enroll_agent(&request, id).await.unwrap();
    let replay = repository.enroll_agent(&request, id).await.unwrap();
    assert_eq!(enrolled.agent_id, replay.agent_id);
    assert!(enrolled.agent_token == replay.agent_token);
    assert!(
        repository
            .authenticate_agent(enrolled.agent_id, "invalid", AuthenticationMode::ReadOnly)
            .await
            .is_err()
    );
    repository
        .authenticate_agent(
            enrolled.agent_id,
            &enrolled.agent_token,
            AuthenticationMode::ReadOnly,
        )
        .await
        .unwrap()
}
fn discovery(claim: &ClaimResponse) -> DiscoveryRequest {
    let mut value = lease(claim);
    value["scan"] = json!({"mode":"bootstrap","pass_number":1,"reload_id":null,"batch_sequence":1,"final_batch":false,"reached_end":false,"coverage_incomplete":false});
    value["posts"] = json!([{"shortcode":"CompactFixture","canonical_url":"https://www.instagram.com/p/CompactFixture/","position":1,"pin_state":"unpinned","membership_state":"verified"}]);
    DiscoveryRequest::decode(value).unwrap()
}

async fn connect() -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let socket = std::path::PathBuf::from(socket);
    assert!(
        socket.is_absolute() && socket.is_dir(),
        "Fixture socket must be an absolute directory"
    );
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username("muselens_runtime")
        .database("muselens_review")
        .options(SESSION)
        .ssl_mode(PgSslMode::Disable);
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .expect("Connect explicit fixture socket")
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn compact_repository_runtime_contracts() {
    let pool = connect().await;
    let boundary:(String,String,i32)=sqlx::query_as("SELECT current_database(),current_setting('listen_addresses'),current_setting('server_version_num')::integer/10000")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(boundary, ("muselens_review".into(), String::new(), 18));
    let compiles: String = sqlx::query_scalar("SHOW jit")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(compiles, "off");
    let tables:i64=sqlx::query_scalar("SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='library' AND c.relkind IN ('r','p')").fetch_one(&pool).await.unwrap();
    assert_eq!(tables, 18);
    let restricted: bool = sqlx::query_scalar(
        "SELECT current_user='muselens_runtime' AND NOT rolsuper AND NOT rolcreatedb
         FROM pg_roles WHERE rolname=current_user",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(restricted);
    let profiles = ProfileRepository::new(pool.clone());
    for name in [
        "compact_one",
        "compact_two",
        "compact_three",
        "compact_four",
    ] {
        profiles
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
    }
    assert_eq!(profiles.list_profiles().await.unwrap().len(), 4);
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
    assert_eq!(configs.list_config_revisions().await.unwrap().len(), 1);
    let archive = Uuid::new_v4();
    let archives = ArchiveRegistryRepository::new(pool.clone());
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
    let registry = WorkerRegistry::new(pool.clone(), "compact-fixture".into(), "fixture".into());
    let (life, _) = registry.admit_archive(archive, None).await.unwrap();
    registry
        .admit_archive(archive, Some(life.id))
        .await
        .unwrap();
    assert_eq!(archives.list_server_archives().await.unwrap().len(), 1);
    // The empty photo view is a real repository read; no fake accepted media is seeded.
    let _ = AdministrationReadRepository::new(pool.clone())
        .photo_page(None)
        .await
        .unwrap();
    let mut agents = Vec::new();
    let mut requests = Vec::new();
    for name in [
        "compact_one",
        "compact_two",
        "compact_three",
        "compact_four",
    ] {
        agents.push(enroll(&pool, &config, name).await);
        requests.push(ClaimRequest::decode(json!({"campaign_id":Uuid::new_v4(),"profile_username":name,"capabilities":capabilities(&config)})).unwrap());
    }
    // A name that is in use gets a number, also when the owner took that computer out.
    let clients = AgentAdministrationRepository::new(pool.clone());
    for name in ["Compact_One 2", "Compact_One 3"] {
        let again = enroll(&pool, &config, "Compact_One").await;
        assert_eq!(again.name, name);
        clients
            .revoke_agent(again.id, Default::default(), "fixture")
            .await
            .unwrap();
    }
    let catalog = profiles
        .list_agent_profiles(
            agents[0].id,
            &AgentProfilesQuery {
                after_profile_id: 0,
                limit: 20,
                search: String::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(catalog.profiles.len(), 4);
    // An old folder in the other Unicode form loses its label, not its profile.
    let rename = async |folder: &str| {
        sqlx::query(
            "UPDATE library.profiles SET download_folder_name=$1 WHERE username='compact_four'",
        )
        .bind(folder)
        .execute(&pool)
        .await
        .unwrap();
    };
    rename("Cafe\u{301}").await;
    let query = AgentProfilesQuery {
        after_profile_id: 0,
        limit: 20,
        search: String::new(),
    };
    let decomposed = profiles
        .list_agent_profiles(agents[0].id, &query)
        .await
        .unwrap();
    let folders: Vec<_> = decomposed
        .profiles
        .iter()
        .map(|profile| profile.folder.as_deref())
        .collect();
    assert_eq!(
        folders,
        [
            Some("compact_one"),
            Some("compact_two"),
            Some("compact_three"),
            None
        ]
    );
    // The page is still valid for an app that checks it.
    AgentProfilesResponse::decode(serde_json::to_value(&decomposed).unwrap()).unwrap();
    rename("compact_four").await;
    let jobs = JobRepository::new(pool.clone(), 600, vec![42; 64])
        .unwrap()
        .with_capacity(BrowserCapacity::Dedicated);
    let request_id = Uuid::new_v4();
    let first = claim_value(
        jobs.claim_job(&agents[0], &requests[0], request_id)
            .await
            .unwrap(),
    );
    let replay = claim_value(
        jobs.claim_job(&agents[0], &requests[0], request_id)
            .await
            .unwrap(),
    );
    assert_eq!(first.run_id, replay.run_id);
    assert!(first.lease_token == replay.lease_token);
    let mut changed = requests[0].clone();
    changed.profile_username = Some("compact_two".into());
    assert!(
        jobs.claim_job(&agents[0], &changed, request_id)
            .await
            .is_err()
    );
    let (a, b) = tokio::join!(
        jobs.claim_job(&agents[1], &requests[1], Uuid::new_v4()),
        jobs.claim_job(&agents[2], &requests[2], Uuid::new_v4()),
    );
    let a = claim_value(a.unwrap());
    let b = claim_value(b.unwrap());
    assert_ne!(a.job_id, b.job_id);
    assert_ne!(a.job_id, first.job_id);
    assert_ne!(b.job_id, first.job_id);
    assert_eq!(
        jobs.claim_job(&agents[3], &requests[3], Uuid::new_v4())
            .await
            .err()
            .expect("Fourth active browser must wait")
            .code,
        "browser_busy"
    );
    let scans = DiscoveryRepository::new(pool.clone());
    let observed = discovery(&first);
    let discovery_id = Uuid::new_v4();
    assert!(matches!(
        scans
            .discover_posts(first.job_id, agents[0].id, discovery_id, &observed)
            .await
            .unwrap(),
        MutationReply::Fresh(_)
    ));
    assert!(matches!(
        scans
            .discover_posts(first.job_id, agents[0].id, discovery_id, &observed)
            .await
            .unwrap(),
        MutationReply::Replayed(_)
    ));
    let mut release = lease(&first);
    release["reason"] = json!("Synthetic fixture release");
    jobs.release_job(
        first.job_id,
        agents[0].id,
        &JobReleaseRequest::decode(release).unwrap(),
        Uuid::new_v4(),
    )
    .await
    .unwrap();
    let second = claim_value(
        jobs.claim_job(&agents[0], &requests[0], Uuid::new_v4())
            .await
            .unwrap(),
    );
    assert_eq!(first.job_id, second.job_id);
    assert_eq!(first.fence_generation + 1, second.fence_generation);
    assert_ne!(first.run_id, second.run_id);
    // The list was open, so the second run may read it from the top.
    assert!(second.resume_discovery.is_some());
    let mut restarted = discovery(&second);
    restarted.scan.restart_checkpoint = Some(true);
    assert!(
        jobs.heartbeat_job(
            first.job_id,
            agents[0].id,
            &JobHeartbeatRequest::decode(lease(&first)).unwrap(),
            Uuid::new_v4()
        )
        .await
        .is_err()
    );
    assert!(
        scans
            .discover_posts(first.job_id, agents[0].id, Uuid::new_v4(), &observed)
            .await
            .is_err()
    );
    assert!(matches!(
        scans
            .discover_posts(second.job_id, agents[0].id, Uuid::new_v4(), &restarted)
            .await
            .unwrap(),
        MutationReply::Fresh(_)
    ));
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.processing_tasks WHERE kind='scan'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 2);
    let states: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM library.processing_tasks WHERE kind='scan' AND
         ((state='interrupted' AND finished_at IS NOT NULL) OR
          (state='running' AND finished_at IS NULL)) ORDER BY scan_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(states, ["interrupted", "running"]);
    let mut pause = lease(&second);
    pause["reason"] = json!("Synthetic batch test");
    jobs.release_job(
        second.job_id,
        agents[0].id,
        &JobReleaseRequest::decode(pause).unwrap(),
        Uuid::new_v4(),
    )
    .await
    .unwrap();
    let mut batch = requests[3].clone();
    batch.profile_username = None;
    batch.campaign_id = Uuid::new_v4();
    let batch_request = Uuid::new_v4();
    let fourth = claim_value(
        jobs.claim_job(&agents[3], &batch, batch_request)
            .await
            .unwrap(),
    );
    assert_eq!(fourth.profile.username, "compact_four");
    let admin = JobAdministrationRepository::new(pool.clone());
    let page = admin
        .list_jobs(&JobListQuery {
            view: JobListView::Active,
            pinned_username: None,
            position: JobListPosition::Newest,
        })
        .await
        .unwrap();
    let schedule = page.all_enabled_schedule.unwrap();
    assert_eq!(schedule.campaign_id, batch.campaign_id);
    assert_eq!(schedule.scheduled_count, 1);
    let mut skipped = schedule.skipped_profiles;
    skipped.sort();
    assert_eq!(skipped, ["compact_one", "compact_three", "compact_two"]);
    assert_eq!(page.jobs.len(), 4);
    assert_eq!(
        claim_value(
            jobs.claim_job(&agents[3], &batch, batch_request)
                .await
                .unwrap()
        )
        .run_id,
        fourth.run_id
    );
    pool.close().await;
}

/// Runs after the other suites of this fixture, whose archive it uses.
#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn uncertain_photos_are_switched_on_and_back() {
    let pool = connect().await;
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
    // The leases of the other suites.
    sqlx::query(
        "UPDATE library.job_runs SET lease_expires_at=clock_timestamp()-interval '1 second'
         WHERE state IN ('leased','running')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let profiles = ProfileRepository::new(pool.clone());
    let mut agents = Vec::new();
    for name in ["uncertain_old", "uncertain_new"] {
        profiles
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
        agents.push(enroll(&pool, &config, name).await);
    }
    agents.push(enroll(&pool, &config, "uncertain_old").await);
    let jobs = JobRepository::new(pool.clone(), 600, vec![42; 64])
        .unwrap()
        .with_capacity(BrowserCapacity::Dedicated);
    let claim = async |agent: usize, name: &str, campaign: Uuid, policies: Value| {
        let mut capabilities = capabilities(&config);
        capabilities["analysis_policy_contracts"] = policies;
        let request = ClaimRequest::decode(
            json!({"campaign_id":campaign,"profile_username":name,"capabilities":capabilities}),
        )
        .unwrap();
        // The app reports the same abilities in its heartbeat before it asks for work.
        let agent = AuthenticatedAgent {
            capabilities: request.capabilities.clone(),
            ..agents[agent].clone()
        };
        jobs.claim_job(&agent, &request, Uuid::new_v4()).await
    };
    let filter = |claim: &ClaimResponse| {
        serde_json::to_value(&claim.configuration).unwrap()["document"]["processing"]
            ["person_filter"]
            .clone()
    };
    let refused = async |lower: f64| {
        configs
            .save_uncertain_photos(revision.id, "fixture", lower)
            .await
            .err()
            .unwrap()
            .message
    };
    let old_work = Uuid::new_v4();
    let first = claim_value(
        claim(0, "uncertain_old", old_work, json!([2]))
            .await
            .unwrap(),
    );
    // The work that goes on keeps what it began with, as told below.
    configs
        .save_uncertain_photos(revision.id, "fixture", 0.291)
        .await
        .unwrap();
    configs
        .activate_config(revision.id, "fixture")
        .await
        .unwrap();
    let mut end = lease(&first);
    end["reason"] = json!("Synthetic fixture release");
    jobs.release_job(
        first.job_id,
        agents[0].id,
        &JobReleaseRequest::decode(end).unwrap(),
        Uuid::new_v4(),
    )
    .await
    .unwrap();
    let edit = async |overrides: Value| {
        let profile = profiles
            .list_profiles()
            .await
            .unwrap()
            .into_iter()
            .find(|profile| profile.username == "uncertain_new")
            .unwrap();
        profiles
            .update_profile_settings(
                profile.id,
                ProfileSettings {
                    username: "uncertain_new",
                    folder: "uncertain_new",
                    enabled: true,
                    display_order: profile.display_order.unwrap(),
                    selection_weight: profile.selection_weight.unwrap(),
                    overrides: &overrides,
                    row_version: profile.row_version.unwrap(),
                },
                "fixture",
            )
            .await
    };
    let own = |value: f64| json!({"person_filter":{"confidence_threshold":value}});
    edit(own(0.2)).await.unwrap();
    assert!(refused(0.291).await.contains("@uncertain_new"));
    // An archived profile gets no work, so its values do not matter.
    let archived = profiles
        .create_profile(
            NewProfile {
                username: "uncertain_archived",
                folder: "uncertain_archived",
                enabled: true,
                selection_weight: 1,
            },
            "fixture",
        )
        .await
        .unwrap();
    sqlx::query("UPDATE library.profiles SET overrides=$1 WHERE id=$2")
        .bind(own(0.2))
        .bind(archived)
        .execute(&pool)
        .await
        .unwrap();
    profiles.archive_profile(archived, "fixture").await.unwrap();
    edit(own(0.6)).await.unwrap();
    let change = configs
        .save_uncertain_photos(revision.id, "fixture", 0.291)
        .await
        .unwrap();
    let active = async || {
        configs
            .list_config_revisions()
            .await
            .unwrap()
            .into_iter()
            .find(|revision| revision.active)
            .unwrap()
    };
    let both = active().await;
    assert_eq!(both.id, change);
    assert_eq!(both.schema_version, 5);
    assert_eq!(
        both.document["person_filter"],
        json!({"confidence_threshold":0.4,"uncertain_threshold":0.291,"device":"auto","max_decode_pixels":80_000_000})
    );
    assert!(refused(0.291).await.contains("changed"));
    // A value of its own that leaves no room for uncertain photos.
    assert!(edit(own(0.2)).await.is_err());
    // A job that started before keeps its settings, also for an app that knows one value.
    let kept = claim_value(
        claim(0, "uncertain_old", old_work, json!([2]))
            .await
            .unwrap(),
    );
    assert_eq!(kept.job_id, first.job_id);
    assert!(filter(&kept).get("uncertain_threshold").is_none());
    let new_work = Uuid::new_v4();
    let old_app = claim(1, "uncertain_new", new_work, json!([2])).await;
    assert_eq!(old_app.err().unwrap().code, "invalid_request");
    let started = claim_value(
        claim(1, "uncertain_new", new_work, json!([2, 3]))
            .await
            .unwrap(),
    );
    assert_eq!(filter(&started)["confidence_threshold"], json!(0.6));
    assert_eq!(filter(&started)["uncertain_threshold"], json!(0.291));
    // Going back is the ordinary activation of the earlier revision. It waits for a claim
    // without holding anything that the claim still needs.
    let mut claiming = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(1144711904),set_config('lock_timeout','3s',true)")
        .execute(&mut *claiming)
        .await
        .unwrap();
    let finish_claim = async {
        loop {
            let waits: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM pg_locks WHERE locktype='advisory' AND NOT granted)",
            )
            .fetch_one(&mut *claiming)
            .await
            .unwrap();
            if waits {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        sqlx::query(
            "SELECT id FROM library.settings WHERE category='policy' AND name='download' AND active FOR SHARE",
        )
        .fetch_one(&mut *claiming)
        .await
        .unwrap();
        sqlx::query("SELECT id FROM library.profiles FOR SHARE")
            .fetch_all(&mut *claiming)
            .await
            .unwrap();
        claiming.commit().await.unwrap();
    };
    let (gone_back, ()) = tokio::join!(
        configs.activate_config(revision.id, "fixture"),
        finish_claim
    );
    gone_back.unwrap();
    assert_eq!(active().await.schema_version, 4);
    edit(own(0.2)).await.unwrap();
    assert!(configs.activate_config(both.id, "fixture").await.is_err());
    assert_eq!(active().await.id, revision.id);
    // The owner takes the first computer out while it collects. Another one, or the same one
    // under a new name, begins with that profile at once.
    AgentAdministrationRepository::new(pool.clone())
        .revoke_agent(agents[0].id, Default::default(), "fixture")
        .await
        .unwrap();
    let after = claim_value(
        claim(2, "uncertain_old", Uuid::new_v4(), json!([2]))
            .await
            .unwrap(),
    );
    assert_ne!(after.job_id, kept.job_id);
    let old: String = sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
        .bind(kept.job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(old, "cancelled");
    // The third one is wiped while it collects, and connected again as what it was. Nothing of
    // before keeps it or anybody else waiting.
    let (request, key) = (Uuid::new_v4(), ConnectionKey::new([77; 32]));
    let desk = Connections::new(pool.clone());
    let asked = ConnectionAsk {
        request_id: request,
        key_sha256: hex::encode(key.hash()),
        name: "Wiped".into(),
        os_name: "macos".into(),
        app_version: "1".into(),
        protocol_version: 1,
        capabilities: capabilities(&config),
        number: None,
    };
    desk.ask(&asked, None).await.unwrap();
    let same = desk.accept(request, Some(agents[2].id), "fixture").await;
    assert_eq!(same.unwrap(), agents[2].id);
    let again = claim_value(
        claim(2, "uncertain_old", Uuid::new_v4(), json!([2]))
            .await
            .unwrap(),
    );
    let mut runs: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT jobs.id,jobs.state FROM library.jobs JOIN library.profiles ON profiles.id=jobs.profile_id
         WHERE profiles.username='uncertain_old' AND jobs.state IN ('queued','leased','running','processing','paused')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(runs.pop().unwrap().0, again.job_id);
    assert!(runs.is_empty(), "{runs:?}");
    pool.close().await;
}
