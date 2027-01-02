//! Ignored, explicitly socket-gated. Profiles and progress of `/web/v1` through the
//! runtime account on invented rows. Run by tests/compact-library.sh --typed.
use chrono::{Duration as Days, Utc};
use muselens_core::{
    ErrorKind,
    base::security::hash_token,
    contracts::{
        Validate,
        pace::PaceSlowDownRequest,
        web::{PaceReason, ProblemKind, ProfilePriority, ProfileState, WaitReason},
    },
    services::{
        control::{
            AdminSessions, JobAdministration, JobListPosition, JobListQuery, JobListView, Pace,
            ProfileSettings, Profiles,
        },
        web_views::{
            Caller, Change, ChangeOutcome, LibraryOverview, ProfileDirectory, ProfileFilter,
            ProgressReader, WatchKind,
        },
    },
};
use muselens_postgres::{
    archive::part_facts::PartFactsRepository,
    collection::{jobs::JobAdministrationRepository, pace::PaceRepository},
    computers::admin_sessions::AdminSessionRepository,
    profiles::directory::ProfileRepository,
    screens::{library::LibraryRepository, progress::ProgressRepository},
};
use serde_json::json;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use uuid::Uuid;

const TOKEN: &str = "web-views-fixture-session";

async fn pool() -> PgPool {
    pool_as("muselens_runtime").await
}

/// Rows the runtime account may not write are prepared by the owner of the fixture.
async fn pool_as(role: &str) -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username(role)
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    PgPoolOptions::new()
        .max_connections(6)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET search_path=pg_catalog,library")
                    .execute(connection)
                    .await
                    .map(drop)
            })
        })
        .connect_with(options)
        .await
        .unwrap()
}

fn change(request_id: Uuid) -> Change<'static> {
    Change {
        caller: Caller::Session(TOKEN),
        actor: "fixture-admin",
        request_id,
    }
}

fn done(outcome: ChangeOutcome) -> muselens_core::contracts::web::Profile {
    match outcome {
        ChangeOutcome::Done(profile) => *profile,
        ChangeOutcome::Changed(profile) => panic!("unexpectedly changed: {profile:?}"),
    }
}

async fn signed_in(pool: &PgPool) {
    let sessions = AdminSessionRepository::new(pool.clone());
    if sessions.admin_session(TOKEN).await.unwrap().is_none() {
        sessions
            .create_admin_session("fixture-admin", TOKEN, Utc::now() + Days::hours(1))
            .await
            .unwrap();
    }
}

fn search(text: &str) -> ProfileFilter {
    ProfileFilter {
        search: text.into(),
        ..ProfileFilter::default()
    }
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn a_change_is_answered_once_and_never_overwrites_another() {
    let pool = pool().await;
    signed_in(&pool).await;
    let profiles = ProfileRepository::new(pool.clone());

    let request = Uuid::new_v4();
    let first = done(
        profiles
            .create(change(request), "@Web.One", " 웹폴더 ")
            .await
            .unwrap(),
    );
    assert_eq!(
        (first.username.as_str(), first.folder.as_deref()),
        ("web.one", Some("웹폴더"))
    );
    assert_eq!(first.state, ProfileState::On);
    assert_eq!(first.photos, 0);
    assert!(first.work.is_none() && first.last_check.is_none());
    // The same request again gives the same answer and makes nothing.
    let again = done(
        profiles
            .create(change(request), "web.one", "웹폴더")
            .await
            .unwrap(),
    );
    assert_eq!(again, first);
    // The same ID with other content is refused.
    let error = profiles
        .create(change(request), "web.two", "other")
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    for (username, folder, code) in [
        ("web.one", "other", "profile_exists"),
        ("web.two", "웹폴더", "folder_taken"),
        ("web.two", &"긴".repeat(48), "folder_name_long"),
    ] {
        let error = profiles
            .create(change(Uuid::new_v4()), username, folder)
            .await
            .unwrap_err();
        assert_eq!(error.code, code);
    }

    // The present page changes the profile after the new page read it.
    profiles
        .update_profile_settings(
            first.id,
            ProfileSettings {
                username: "web.one",
                folder: "웹폴더",
                enabled: true,
                display_order: 1000,
                selection_weight: 7,
                overrides: &json!({}),
                row_version: first.version,
            },
            "old-page",
        )
        .await
        .unwrap();
    let update = profiles
        .update(
            change(Uuid::new_v4()),
            first.id,
            first.version,
            "web.renamed",
            "웹폴더",
        )
        .await
        .unwrap();
    let ChangeOutcome::Changed(present) = update else {
        panic!("a stale version was accepted");
    };
    assert_eq!(present.username, "web.one");
    for outcome in [
        profiles
            .set_on(change(Uuid::new_v4()), first.id, first.version, false)
            .await,
        profiles
            .archive(change(Uuid::new_v4()), first.id, first.version)
            .await,
    ] {
        assert!(matches!(outcome.unwrap(), ChangeOutcome::Changed(_)));
    }
    // With the present version the edit keeps what the new page does not show.
    let renamed = done(
        profiles
            .update(
                change(Uuid::new_v4()),
                first.id,
                present.version,
                "web.renamed",
                "웹폴더",
            )
            .await
            .unwrap(),
    );
    let (weight, order): (i32, i32) =
        sqlx::query_as("SELECT selection_weight,display_order FROM library.profiles WHERE id=$1")
            .bind(first.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((weight, order), (7, 1000));
    // Renaming to a name that is taken says so.
    let other = done(
        profiles
            .create(change(Uuid::new_v4()), "web.taken", "taken")
            .await
            .unwrap(),
    );
    let error = profiles
        .update(
            change(Uuid::new_v4()),
            other.id,
            other.version,
            "web.renamed",
            "taken",
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, "profile_exists");
    // A deleted profile returns with its old folder however that was typed.
    let decomposed = "\u{1106}\u{1169}\u{11a8}";
    sqlx::query(
        "INSERT INTO library.profiles(username,download_folder_name,enabled,display_order,selection_weight,
           settings_updated_at,created_at,updated_at,deleted_at)
         VALUES('web.gone',$1,false,1500,1,clock_timestamp(),'x','x',clock_timestamp())",
    )
    .bind(decomposed)
    .execute(&pool)
    .await
    .unwrap();
    let back = done(
        profiles
            .create(change(Uuid::new_v4()), "web.gone", decomposed)
            .await
            .unwrap(),
    );
    assert_eq!(back.folder.as_deref(), Some(decomposed));
    // And the present page cannot overwrite it with what it read before.
    assert!(
        profiles
            .update_profile_settings(
                first.id,
                ProfileSettings {
                    username: "web.one",
                    folder: "웹폴더",
                    enabled: true,
                    display_order: 1000,
                    selection_weight: 7,
                    overrides: &json!({}),
                    row_version: present.version,
                },
                "old-page",
            )
            .await
            .is_err()
    );

    let paused = done(
        profiles
            .set_on(change(Uuid::new_v4()), first.id, renamed.version, false)
            .await
            .unwrap(),
    );
    assert_eq!(paused.state, ProfileState::Paused);
    let resumed = done(
        profiles
            .set_on(change(Uuid::new_v4()), first.id, paused.version, true)
            .await
            .unwrap(),
    );
    assert_eq!(resumed.state, ProfileState::On);
    let request = Uuid::new_v4();
    let archived = done(
        profiles
            .archive(change(request), first.id, resumed.version)
            .await
            .unwrap(),
    );
    assert_eq!(archived.state, ProfileState::Archived);
    let replay = done(
        profiles
            .archive(change(request), first.id, resumed.version)
            .await
            .unwrap(),
    );
    assert_eq!(replay, archived);
    let error = profiles
        .set_on(change(Uuid::new_v4()), first.id, archived.version, true)
        .await
        .unwrap_err();
    assert_eq!(error.code, "profile_archived");
    // A session that ended changes nothing.
    AdminSessionRepository::new(pool.clone())
        .revoke_admin_session(TOKEN)
        .await
        .unwrap();
    let error = profiles
        .create(change(Uuid::new_v4()), "web.three", "three")
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unauthorized);
    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.clients WHERE token_sha256=$1")
            .bind(hash_token(TOKEN))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sessions, 1);
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn pages_hold_every_profile_once_and_search_names_and_folders() {
    let pool = pool().await;
    let profiles = ProfileRepository::new(pool.clone());
    sqlx::query(
        "INSERT INTO library.profiles(username,download_folder_name,enabled,display_order,selection_weight,
           settings_updated_at,created_at,updated_at)
         SELECT 'page.'||n,'목록 '||n,n%10<>0,2000+n,1,clock_timestamp(),'x','x' FROM generate_series(1,250) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut filter = search("page.");
    loop {
        let page = profiles.page(&filter).await.unwrap();
        assert_eq!(page.total, 250);
        for profile in &page.profiles {
            assert!(seen.insert(profile.id));
        }
        let Some(cursor) = page.next_cursor else {
            break;
        };
        filter.cursor = Some(cursor);
    }
    assert_eq!(seen.len(), 250);
    // The higher priority comes first, whatever was set on the old page.
    sqlx::query(
        "UPDATE library.profiles SET selection_weight=CASE username WHEN 'page.200' THEN 7
           WHEN 'page.220' THEN 3 ELSE 2 END WHERE username IN ('page.200','page.210','page.220')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut names = Vec::new();
    let mut filter = search("page.");
    loop {
        let page = profiles.page(&filter).await.unwrap();
        names.extend(page.profiles.into_iter().map(|p| (p.username, p.priority)));
        let Some(cursor) = page.next_cursor else {
            break;
        };
        filter.cursor = Some(cursor);
    }
    assert_eq!(names.len(), 250);
    assert_eq!(
        names[..4],
        [
            ("page.200".into(), ProfilePriority::Highest),
            ("page.220".into(), ProfilePriority::Highest),
            ("page.210".into(), ProfilePriority::High),
            ("page.1".into(), ProfilePriority::Normal),
        ]
    );
    let mut paused = search("page.");
    paused.state = Some(ProfileState::Paused);
    assert_eq!(profiles.page(&paused).await.unwrap().total, 25);
    // A folder typed in the decomposed form, and a name with its at sign.
    let decomposed = "\u{1106}\u{1169}\u{11a8}\u{1105}\u{1169}\u{11a8} 250";
    assert_eq!(profiles.page(&search(decomposed)).await.unwrap().total, 1);
    assert_eq!(profiles.page(&search("@PAGE.250")).await.unwrap().total, 1);
    // Wildcard characters are only characters.
    assert_eq!(profiles.page(&search("%")).await.unwrap().total, 0);
    assert!(
        profiles
            .page(&ProfileFilter {
                cursor: Some("bad".into()),
                ..ProfileFilter::default()
            })
            .await
            .is_err()
    );
}

/// A profile with one photo and work that waits, and two computers of which one was
/// disconnected.
const FROM_APP: &str = r#"
INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at,last_seen_at,revoked_at)
 VALUES('90000000-0000-4000-8000-0000000000a1','desktop','App Mac','macos',1,true,clock_timestamp(),clock_timestamp(),NULL),
  ('90000000-0000-4000-8000-0000000000a2','desktop','Old Mac','macos',1,false,clock_timestamp(),clock_timestamp(),clock_timestamp());
INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
 VALUES('from-app','local_archive','Fixture','x',gen_random_uuid(),true,'healthy');
INSERT INTO library.profiles(id,username,download_folder_name,enabled,display_order,selection_weight,settings_updated_at,created_at,updated_at)
 VALUES(9101,'app.waiting','app waiting',true,4001,1,clock_timestamp(),'x','x');
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at)
 VALUES(9101,'policy','download-from-app',1,'{}','fixture',clock_timestamp());
INSERT INTO library.jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
  config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at)
 VALUES('91000000-0000-4000-8000-0000000000a1',9101,'sync',9101,'from-app','{}','{}','fixture','queued',50,
  clock_timestamp()+interval '8 hours','fixture',false,clock_timestamp());
INSERT INTO library.posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,
  force_rescan,attempts,discovered_at,last_seen_at,updated_at)
 VALUES(900009101,9101,'FromApp','https://www.instagram.com/p/FromApp/',1,'fixture','discovered',false,false,0,'x','x','x');
"#;

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_connected_app_adds_removes_returns_and_orders_profiles() {
    let pool = pool().await;
    let owner = pool_as("postgres").await;
    sqlx::raw_sql(FROM_APP).execute(&owner).await.unwrap();
    let profiles = ProfileRepository::new(pool.clone());
    let from = |last: u128| {
        let id = Uuid::from_u128(0x90000000_0000_4000_8000_000000000000 + last);
        move |request_id| Change {
            caller: Caller::App(id),
            actor: "fixture-app",
            request_id,
        }
    };
    let (app, old, unknown) = (from(0xa1), from(0xa2), from(0xa3));
    for change in [old(Uuid::new_v4()), unknown(Uuid::new_v4())] {
        let error = profiles.create(change, "app.no", "app no").await;
        assert_eq!(error.unwrap_err().kind, ErrorKind::Unauthorized);
    }
    let request = Uuid::new_v4();
    let made = done(
        profiles
            .create(app(request), "app.new", "app new")
            .await
            .unwrap(),
    );
    assert_eq!(made.priority, ProfilePriority::Normal);
    let again = profiles.create(app(request), "app.new", "app new").await;
    assert_eq!(done(again.unwrap()), made);

    let high = done(
        profiles
            .prioritize(
                app(Uuid::new_v4()),
                made.id,
                made.version,
                ProfilePriority::High,
            )
            .await
            .unwrap(),
    );
    assert_eq!(
        (high.priority, high.version > made.version),
        (ProfilePriority::High, true)
    );
    // An old version changes nothing, and the same priority again makes no new version.
    let stale = profiles
        .prioritize(
            app(Uuid::new_v4()),
            made.id,
            made.version,
            ProfilePriority::Highest,
        )
        .await
        .unwrap();
    assert!(matches!(stale, ChangeOutcome::Changed(now) if *now == high));
    let same = profiles
        .prioritize(
            app(Uuid::new_v4()),
            made.id,
            high.version,
            ProfilePriority::High,
        )
        .await
        .unwrap();
    assert_eq!(done(same).version, high.version);

    // Waiting work does not hold a profile back, and its records stay.
    let page = profiles.page(&search("app.waiting")).await.unwrap();
    let waiting = page.profiles[0].clone();
    assert!(waiting.work.is_some());
    sqlx::query("UPDATE library.jobs SET state='processing' WHERE profile_id=9101")
        .execute(&owner)
        .await
        .unwrap();
    let busy = profiles
        .archive(app(Uuid::new_v4()), waiting.id, waiting.version)
        .await;
    assert_eq!(busy.unwrap_err().code, "profile_busy");
    sqlx::query("UPDATE library.jobs SET state='queued' WHERE profile_id=9101")
        .execute(&owner)
        .await
        .unwrap();
    let away = done(
        profiles
            .archive(app(Uuid::new_v4()), waiting.id, waiting.version)
            .await
            .unwrap(),
    );
    assert_eq!(away.state, ProfileState::Archived);
    let kept: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM library.posts WHERE profile_id=9101),
          (SELECT count(*) FROM library.jobs WHERE profile_id=9101 AND state='queued')",
    )
    .fetch_one(&owner)
    .await
    .unwrap();
    assert_eq!(kept, (1, 1));
    let page = profiles.page(&search("app.waiting")).await.unwrap();
    assert_eq!(page.total, 0);
    let refused = profiles
        .prioritize(
            app(Uuid::new_v4()),
            away.id,
            away.version,
            ProfilePriority::High,
        )
        .await;
    assert_eq!(refused.unwrap_err().code, "profile_archived");
    let back = done(
        profiles
            .restore(app(Uuid::new_v4()), away.id, away.version)
            .await
            .unwrap(),
    );
    assert_eq!(back.state, ProfileState::On);
    assert_eq!(back.folder.as_deref(), Some("app waiting"));

    // The history names the computer.
    let actors: Vec<(String, String)> = sqlx::query_as(
        "SELECT detail->>'actor_type',actor FROM library.events WHERE event_type='audit'
           AND detail->>'target_type'='profile' AND detail->>'target_id'=$1",
    )
    .bind(made.id.to_string())
    .fetch_all(&owner)
    .await
    .unwrap();
    assert_eq!(
        actors,
        vec![("agent".to_owned(), "fixture-app".to_owned()); 2]
    );
}

/// One invented campaign: a computer collecting `progress.run`, `progress.limit` waiting
/// after a 429 and `progress.failed` ended without success.
const PROGRESS: &str = r#"
-- Earlier suites of the same fixture may hold the three browser places.
UPDATE library.job_runs SET state='released' WHERE state IN ('leased','running');
INSERT INTO library.clients(id,kind,name,os_name,app_version,protocol_version,enabled,created_at,last_seen_at)
 VALUES('90000000-0000-4000-8000-000000000001','desktop','Fixture Mac','macos','0.00.15',1,true,clock_timestamp(),clock_timestamp());
INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
 VALUES('progress','local_archive','Fixture','x',gen_random_uuid(),true,'healthy');
INSERT INTO library.profiles(id,username,download_folder_name,enabled,display_order,selection_weight,settings_updated_at,created_at,updated_at)
 VALUES(9001,'progress.run','run',true,3001,1,clock_timestamp(),'x','x'),
  (9002,'progress.limit','limit',true,3002,1,clock_timestamp(),'x','x'),
  (9003,'progress.failed','failed',true,3003,1,clock_timestamp(),'x','x'),
  (9004,'progress.stopped','stopped',true,3004,1,clock_timestamp(),'x','x');
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at)
 VALUES(9001,'policy','download-fixture',1,'{}','fixture',clock_timestamp());
INSERT INTO library.jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
  config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,finished_at,last_error_type)
 SELECT ('91000000-0000-4000-8000-00000000000'||n)::uuid,9000+n,'sync',9001,'progress','{}','{}','fixture',state,50,
  clock_timestamp()+wait,'fixture',false,clock_timestamp(),ended,error
 FROM (VALUES(1,'running',interval '0',NULL::timestamptz,NULL),
   (2,'queued',interval '8 hours',NULL,'RateLimited'),
   (3,'failed',interval '0',clock_timestamp(),'Media'),
   (4,'queued',interval '8 hours',NULL,'RateLimited')) v(n,state,wait,ended,error);
-- After its 429 the last job was collected again and then stopped by the owner.
INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,
  storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,finished_at,
  error_type,browser_slot)
 -- This run got further before it was stopped. The one that goes on begins at the first post again.
 VALUES('92000000-0000-4000-8000-000000000005','91000000-0000-4000-8000-000000000001',1,
  '90000000-0000-4000-8000-000000000001','chromium','{}','x','{}','released',1,sha256('earlier'),
  clock_timestamp(),'{"phase":"posts","post":7,"total":9}',clock_timestamp(),clock_timestamp(),clock_timestamp(),'Released',2),
 ('92000000-0000-4000-8000-000000000004','91000000-0000-4000-8000-000000000004',1,
  '90000000-0000-4000-8000-000000000001','chromium','{}','x','{}','released',1,sha256('other'),
  clock_timestamp(),'{}',clock_timestamp(),clock_timestamp(),clock_timestamp(),'Released',2);
INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,
  storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,browser_slot)
 VALUES('92000000-0000-4000-8000-000000000001','91000000-0000-4000-8000-000000000001',2,
  '90000000-0000-4000-8000-000000000001','chromium','{}','x','{}','running',2,sha256('lease'),
  clock_timestamp()+interval '1 hour','{"phase":"posts","post":3,"total":9}',clock_timestamp(),clock_timestamp(),3);
INSERT INTO library.posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,
  force_rescan,attempts,discovered_at,last_seen_at,updated_at)
 VALUES(900009001,9001,'Fixture','https://www.instagram.com/p/Fixture/',1,'fixture','discovered',false,false,0,'x','x','x');
INSERT INTO library.post_photos(id,post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at)
 SELECT 900009000+n,900009001,n,'s'||n,'image','discovered',false,0,'x','x' FROM generate_series(1,3) n;
INSERT INTO library.receipts(kind,agent_id,created_at,job_id,asset_id,created_run_id,last_run_id,descriptor,descriptor_sha256,
  byte_size,sha256,sha512,blake3,state,updated_at)
 SELECT 'asset','90000000-0000-4000-8000-000000000001',clock_timestamp(),'91000000-0000-4000-8000-000000000001',900009000+n,
  '92000000-0000-4000-8000-000000000001','92000000-0000-4000-8000-000000000001','{}',repeat('a',64),
  1,repeat('a',64),repeat('a',128),repeat('a',64),state,clock_timestamp()
 FROM (VALUES(1,'awaiting_upload'),(2,'awaiting_analysis'),(3,'deferred_error')) v(n,state);
"#;

/// Two more computers beside the Mac that collects. One of them is closed.
async fn every_computer_is_told_with_its_work(pool: &PgPool, owner: &PgPool) {
    let [mac, pc, laptop] = [1, 3, 4]
        .map(|n| Uuid::parse_str(&format!("90000000-0000-4000-8000-00000000000{n}")).unwrap());
    sqlx::query(
        "INSERT INTO library.clients(id,kind,name,os_name,app_version,protocol_version,enabled,created_at,last_seen_at)
         SELECT id,'desktop',name,'windows','0.00.15',1,true,clock_timestamp(),clock_timestamp()-ago
         FROM (VALUES($1,'Fixture PC',interval '0'),($2,'Fixture Laptop',interval '1 day')) v(id,name,ago)",
    )
    .bind(pc)
    .bind(laptop)
    .execute(owner)
    .await
    .unwrap();
    let had = async |run: i32, job: i32, state: &str, error: Option<&str>| {
        sqlx::query(
            "INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,
               storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,
               finished_at,error_type,browser_slot)
             VALUES(('92000000-0000-4000-8000-0000000001'||lpad($1::text,2,'0'))::uuid,('91000000-0000-4000-8000-00000000000'||$2)::uuid,
               50+$1,$3,'chromium','{}','x','{}',$4,50+$1,sha256(('run'||$1)::bytea),clock_timestamp(),
               '{\"phase\":\"posts\",\"post\":96,\"total\":350}',clock_timestamp(),clock_timestamp(),clock_timestamp(),$5,1)",
        )
        .bind(run)
        .bind(job)
        .bind(pc)
        .bind(state)
        .bind(error)
        .execute(owner)
        .await
        .unwrap();
    };
    let library = LibraryRepository::new(pool.clone());
    let now = async || {
        let all = library.computers(mac).await.unwrap().computers;
        let own: Vec<_> = all.iter().filter(|one| one.own).map(|one| one.id).collect();
        assert_eq!(own, [mac]);
        move |id| all.iter().find(|one| one.id == id).unwrap().clone()
    };

    let of = now().await;
    let work = of(mac).work.unwrap();
    assert_eq!((&*work.username, &*work.folder), ("progress.run", "run"));
    assert_eq!(
        (work.reason, work.post, work.posts),
        (None, Some(7), Some(9)),
        "the furthest run counts"
    );
    assert_eq!((of(pc).online, of(pc).work), (true, None));

    // It goes further, and then opens an album or looks at the list once more. Its app says how
    // far the posts are also then. One from before this does not, and its earlier run counts.
    for (progress, post) in [
        (
            r#"{"phase":"carousel_ingest","slide":2,"post":8,"total":9}"#,
            8,
        ),
        (r#"{"phase":"discovery","pass":2,"observed":36}"#, 7),
    ] {
        sqlx::query(
            "UPDATE library.job_runs SET progress=$1::jsonb WHERE id='92000000-0000-4000-8000-000000000001'",
        )
        .bind(progress)
        .execute(owner)
        .await
        .unwrap();
        let work = now().await(mac).work.unwrap();
        assert_eq!((work.post, work.posts), (Some(post), Some(9)), "{progress}");
    }

    // Instagram stops it, and its work waits.
    had(1, 2, "released", Some("RateLimited")).await;
    let of = now().await;
    let work = of(pc).work.unwrap();
    assert_eq!(
        (&*work.username, work.reason, work.post, work.posts),
        (
            "progress.limit",
            Some(WaitReason::RateLimited),
            Some(96),
            Some(350)
        )
    );
    assert!(work.until.is_some());
    assert_eq!((of(laptop).online, of(laptop).work), (false, None));
    assert_eq!(of(mac).work.unwrap().username, "progress.run");

    // What it left before its last work, which has ended, is no longer what it does.
    had(2, 3, "failed", Some("Media")).await;
    assert_eq!(now().await(pc).work, None);
}

/// As the app counts: what a computer sent is saved, and what the NAS had is told apart.
async fn a_photo_that_was_there_already_is_not_told_as_saved(
    reader: &ProgressRepository,
    owner: &PgPool,
) {
    for (sent, counts) in [(false, (0, Some(1))), (true, (1, Some(0)))] {
        sqlx::query(
            "UPDATE library.receipts SET state='retained',verified_file_version_id=1,verification_origin='archive_file',
               report_id=id,terminal_at=clock_timestamp(),upload_id=CASE WHEN $1 THEN id END WHERE asset_id=900009003",
        )
        .bind(sent)
        .execute(owner)
        .await
        .unwrap();
        let progress = reader.progress().await.unwrap();
        let job = progress
            .running
            .iter()
            .find(|job| job.username == "progress.run")
            .unwrap();
        assert_eq!((job.photos_saved, job.photos_there), counts, "{sent}");
    }
    sqlx::query(
        "UPDATE library.receipts SET state='deferred_error',verified_file_version_id=NULL,verification_origin=NULL,
           report_id=NULL,terminal_at=NULL,upload_id=NULL WHERE asset_id=900009003",
    )
    .execute(owner)
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn progress_says_what_runs_what_waits_and_what_went_wrong() {
    let pool = pool().await;
    let owner = pool_as("postgres").await;
    sqlx::raw_sql(PROGRESS).execute(&owner).await.unwrap();
    let reader = ProgressRepository::new(pool.clone());
    let progress = reader.progress().await.unwrap();

    let running = progress
        .running
        .iter()
        .find(|job| job.username == "progress.run")
        .unwrap();
    assert_eq!(running.computer, "Fixture Mac");
    assert_eq!((running.post, running.posts), (Some(7), Some(9)));
    assert_eq!(
        (
            running.photos_saved,
            running.photos_left,
            running.photos_failed
        ),
        (0, 2, 1)
    );
    a_photo_that_was_there_already_is_not_told_as_saved(&reader, &owner).await;
    let waiting = progress
        .waiting
        .iter()
        .find(|job| job.username == "progress.limit")
        .unwrap();
    assert_eq!(waiting.reason, WaitReason::RateLimited);
    assert!(waiting.until.is_some());
    let stopped = progress
        .waiting
        .iter()
        .find(|job| job.username == "progress.stopped")
        .unwrap();
    assert_eq!(stopped.reason, WaitReason::Scheduled);
    assert!(progress.waiting_total >= 1);
    for (kind, username) in [
        (ProblemKind::FailedJob, "progress.failed"),
        (ProblemKind::FailedPhotos, "progress.run"),
    ] {
        assert!(
            progress
                .problems
                .iter()
                .any(|p| p.kind == kind && p.username.as_deref() == Some(username)),
            "{kind:?}"
        );
    }
    assert!(progress.today.photos_failed >= 1);
    // The next collection brought it.
    let photo = "UPDATE library.post_photos SET status=$1 WHERE id=900009003";
    for (status, tells) in [("filtered", false), ("discovered", true)] {
        sqlx::query(photo)
            .bind(status)
            .execute(&owner)
            .await
            .unwrap();
        let progress = reader.progress().await.unwrap();
        let told = progress.problems.iter().any(|problem| {
            problem.kind == ProblemKind::FailedPhotos
                && problem.username.as_deref() == Some("progress.run")
        });
        assert_eq!(told, tells, "{status}");
    }
    assert!(
        progress.computers.iter().any(|c| c.name == "Fixture Mac"
            && c.online
            && c.version.as_deref() == Some("0.00.15"))
    );
    // An app that rests has no work to tell about, but its key still asks. One that is closed
    // does not.
    for (key, open) in [("1 second", true), ("1 hour", false)] {
        sqlx::query(
            "WITH computer AS (UPDATE library.clients SET last_seen_at=clock_timestamp()-interval '1 day'
               WHERE id='90000000-0000-4000-8000-000000000001' RETURNING id)
             INSERT INTO library.clients(kind,id,client_id,token_sha256,created_at,last_seen_at)
             SELECT 'credential','90000000-0000-4000-8000-000000000002',id,sha256('fixture key'),clock_timestamp(),clock_timestamp()-$1::interval
             FROM computer ON CONFLICT(id) DO UPDATE SET last_seen_at=EXCLUDED.last_seen_at",
        )
        .bind(key)
        .execute(&owner)
        .await
        .unwrap();
        let progress = reader.progress().await.unwrap();
        let mac = progress.computers.iter().find(|c| c.name == "Fixture Mac");
        let mac = mac.unwrap();
        assert_eq!(mac.online, open, "{key}");
        let seen = Utc::now() - mac.last_seen.as_ref().unwrap().utc();
        assert!(seen < chrono::Duration::hours(2), "{key}: {seen}");
    }

    // Photos that the server has in hand and does not save. Nothing else of the fixture is one.
    let hand = async |state: &str, ago: &str| {
        sqlx::query(
            "UPDATE library.receipts SET state=$1,updated_at=clock_timestamp()-$2::interval
             WHERE asset_id=900009001 AND job_id='91000000-0000-4000-8000-000000000001'",
        )
        .bind(state)
        .bind(ago)
        .execute(&owner)
        .await
        .unwrap();
        reader.stuck_photos().await.unwrap().map(|(count, _)| count)
    };
    sqlx::query("UPDATE library.photos SET added_at=added_at-interval '2 hours'")
        .execute(&owner)
        .await
        .unwrap();
    sqlx::query("UPDATE library.storage_roots SET verification_status='healthy',last_verified_at=NULL WHERE enabled")
        .execute(&owner)
        .await
        .unwrap();
    assert_eq!(hand("publishing", "50 minutes").await, None);
    assert_eq!(hand("publishing", "70 minutes").await, Some(1));
    assert_eq!(hand("awaiting_upload", "70 minutes").await, None);
    let archive = async |status: &str| {
        sqlx::query(
            "UPDATE library.storage_roots SET verification_status=$1 WHERE location_key='progress'",
        )
        .bind(status)
        .execute(&owner)
        .await
        .unwrap();
    };
    let parts = PartFactsRepository::new(pool.clone());
    let never = parts.read().await.unwrap();
    assert!(never.has_archive && never.archive.is_none(), "{never:?}");
    sqlx::query(
        "UPDATE library.storage_roots SET last_verified_at=clock_timestamp() WHERE enabled",
    )
    .execute(&owner)
    .await
    .unwrap();
    let now = parts.read().await.unwrap();
    assert!(now.archive.is_some() && !now.captioning, "{now:?}");
    // A photo whose caption only failed so far waits for nobody.
    let without = async |state: &str| {
        sqlx::query(state).execute(&owner).await.unwrap();
        parts.read().await.unwrap().captions_waiting
    };
    let new = without(
        "WITH new AS (INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
           VALUES(1,repeat('e',64),repeat('e',128),repeat('e',64),'complete_triple_hash','x','x',clock_timestamp()-interval '3 hours','collected') RETURNING id)
         INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at)
           SELECT id,'progress','','waits.jpg','retained','x','x','x' FROM new",
    )
    .await;
    assert_eq!(new, now.captions_waiting + 1);
    let since = parts.read().await.unwrap().captions_since.unwrap();
    assert!(chrono::Utc::now() - since >= chrono::Duration::hours(3));
    let tried = without(
        "INSERT INTO library.processing_tasks(kind,state,file_id,error_type)
         SELECT 'caption','waiting',id,'fixture' FROM library.photos WHERE sha256=repeat('e',64)",
    )
    .await;
    assert_eq!(tried, now.captions_waiting);
    sqlx::query(
        "DELETE FROM library.processing_tasks WHERE kind='caption' AND error_type='fixture'",
    )
    .execute(&owner)
    .await
    .unwrap();
    archive("unavailable").await;
    assert_eq!(hand("publishing", "2 days").await, None);
    archive("healthy").await;
    // While others are saved, one may wait for a day.
    sqlx::query(
        "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
         VALUES(1,repeat('c',64),repeat('c',128),repeat('c',64),'complete_triple_hash','x','x',clock_timestamp(),'collected')",
    )
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(hand("publishing", "20 hours").await, None);
    assert_eq!(hand("verifying_existing", "25 hours").await, Some(1));
    hand("awaiting_upload", "0").await;

    // The profile list says the same about the work.
    let page = ProfileRepository::new(pool.clone())
        .page(&search("progress."))
        .await
        .unwrap();
    let work = |name: &str| {
        page.profiles
            .iter()
            .find(|p| p.username == name)
            .unwrap()
            .work
            .clone()
    };
    let runs = work("progress.run").unwrap();
    assert_eq!(runs.waiting, None);
    assert_eq!(
        (runs.post, runs.posts, runs.photos_saved),
        (running.post, running.posts, Some(running.photos_saved))
    );
    assert_eq!(work("progress.limit").unwrap().photos_saved, None);
    assert_eq!(
        work("progress.limit").unwrap().waiting,
        Some(WaitReason::RateLimited)
    );
    assert!(work("progress.failed").is_none());

    // A heartbeat alone is no change. A new post is one.
    let job = (
        WatchKind::Progress,
        "91000000-0000-4000-8000-000000000001".to_owned(),
    );
    let before = reader.watermarks().await.unwrap();
    sqlx::query(
        "UPDATE library.job_runs SET last_heartbeat_at=clock_timestamp() WHERE browser_slot=3",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(reader.watermarks().await.unwrap()[&job], before[&job]);
    sqlx::query(
        "UPDATE library.job_runs SET progress='{\"phase\":\"posts\",\"post\":4,\"total\":9}' WHERE browser_slot=3",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_ne!(reader.watermarks().await.unwrap()[&job], before[&job]);
    assert!(before.contains_key(&(WatchKind::Profile, "9001".to_owned())));

    every_computer_is_told_with_its_work(&pool, &owner).await;

    // A computer that stopped answering leaves its job waiting.
    sqlx::query(
        "UPDATE library.job_runs SET lease_expires_at=clock_timestamp() WHERE browser_slot=3",
    )
    .execute(&pool)
    .await
    .unwrap();
    let progress = reader.progress().await.unwrap();
    assert!(
        progress
            .running
            .iter()
            .all(|job| job.username != "progress.run")
    );
    assert_eq!(
        progress
            .waiting
            .iter()
            .find(|job| job.username == "progress.run")
            .unwrap()
            .reason,
        WaitReason::ComputerNotAnswering
    );

    // The computer whose Instagram login has to slow down says why and until when.
    let computer: Uuid =
        sqlx::query_scalar("SELECT id FROM library.clients WHERE name='Fixture Mac'")
            .fetch_one(&owner)
            .await
            .unwrap();
    let records: Vec<i64> =
        sqlx::query_scalar("SELECT id::bigint FROM library.settings WHERE category LIKE 'pace%'")
            .fetch_all(&owner)
            .await
            .unwrap();
    let mark = (WatchKind::Progress, "pace".to_owned());
    let before = reader.watermarks().await.unwrap()[&mark].clone();
    let request =
        PaceSlowDownRequest::decode(serde_json::json!({"login":"79000000001","round":0})).unwrap();
    PaceRepository::new(pool.clone(), vec![7; 64])
        .unwrap()
        .slow_down(computer, Uuid::new_v4(), &request)
        .await
        .unwrap();
    assert_ne!(reader.watermarks().await.unwrap()[&mark], before);
    let progress = reader.progress().await.unwrap();
    let held = progress
        .computers
        .iter()
        .find(|c| c.name == "Fixture Mac")
        .unwrap()
        .waiting
        .as_ref()
        .unwrap();
    assert_eq!(held.reason, PaceReason::SlowDown);
    assert!(held.until.is_some());
    sqlx::query(
        "DELETE FROM library.settings WHERE category LIKE 'pace%' AND NOT(id::bigint=ANY($1))",
    )
    .bind(records)
    .execute(&owner)
    .await
    .unwrap();
}

/// Two visits to one profile that ended just now. The first left two posts to the second.
const VISITS: &str = r#"
INSERT INTO library.profiles(id,username,download_folder_name,enabled,display_order,selection_weight,settings_updated_at,created_at,updated_at)
 VALUES(9801,'visits.left','visits.left',true,3801,1,clock_timestamp(),'x','x');
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at)
 VALUES(9801,'policy','download',9801,'{}','fixture',clock_timestamp());
INSERT INTO library.posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,
  force_rescan,attempts,discovered_at,last_seen_at,updated_at)
 SELECT 980100000+n,9801,'Visit'||n,'https://www.instagram.com/p/Visit'||n||'/',n,'fixture','discovered',false,false,0,'x','x','x'
 FROM generate_series(1,3) n;
"#;
const VISIT: &str = r#"
WITH job AS (INSERT INTO library.jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
  config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,started_at,finished_at)
 VALUES(gen_random_uuid(),9801,'sync',9801,'compact_fixture','{"username":"visits.left"}','{}','fixture','succeeded',50,
  clock_timestamp(),'fixture',false,clock_timestamp(),clock_timestamp(),clock_timestamp()) RETURNING id)
INSERT INTO library.job_posts(job_id,scan_id,post_id,discovery_position,discovery_disposition,frontier_member,job_state,
  carousel_complete,created_at,updated_at,membership_state)
 SELECT job.id,1,980100000+n,n,'new',false,state,false,clock_timestamp(),clock_timestamp(),'verified'
 FROM job, unnest($1::text[]) WITH ORDINALITY post(state,n)
"#;

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn a_visit_that_left_posts_says_how_many_and_its_profile_is_not_done() {
    let pool = pool().await;
    let owner = pool_as("postgres").await;
    sqlx::raw_sql(VISITS).execute(&owner).await.unwrap();
    let progress = ProgressRepository::new(pool.clone());
    let jobs = JobAdministrationRepository::new(pool);
    let done = async || progress.progress().await.unwrap().today.profiles_finished;
    let before = done().await;
    let mut told = Vec::new();
    for (states, posts_left, finished) in [
        (["accepted", "deferred_limit", "deferred_limit"], Some(2), 0),
        (["history_terminal", "accepted", "outside_window"], None, 1),
    ] {
        sqlx::query(VISIT)
            .bind(states)
            .execute(&owner)
            .await
            .unwrap();
        told.insert(0, posts_left);
        let page = jobs
            .list_jobs(&JobListQuery {
                view: JobListView::History,
                pinned_username: Some("visits.left".into()),
                position: JobListPosition::Newest,
            })
            .await
            .unwrap();
        let left: Vec<_> = page.jobs.iter().map(|job| job.posts_left).collect();
        assert_eq!(left, told, "what a visit left stays in its record");
        assert_eq!(done().await, before + finished);
    }
}
