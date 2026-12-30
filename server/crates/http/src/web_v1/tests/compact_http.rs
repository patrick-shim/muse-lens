//! Same disconnected fixture as compact_runtime. No TCP, user state or real archives.
use super::*;
use crate::{
    api::{self, ApiState},
    web_v1::{ComputersState, computer_routes, operator_routes},
};
use muselens_core::{
    services::control::{NewProfile, Profiles},
    setup::configuration::default_configuration,
};
use muselens_postgres as pg;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};

async fn get(
    app: &Router,
    path: &str,
    auth: Option<(&str, String)>,
    expected: StatusCode,
) -> String {
    let mut request = Request::builder().uri(path);
    if let Some((key, value)) = auth {
        request = request.header(key, value);
    }
    let reply = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(reply.status(), expected);
    String::from_utf8(
        to_bytes(reply.into_body(), 1_048_576)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

/// The owner of the fixture, who is signed in.
struct Owner {
    routes: Router,
    cookie: String,
    csrf: String,
}
impl Owner {
    async fn ask(&self, path: &str) -> Value {
        let session = Some(("cookie", format!("{SESSION_COOKIE}={}", self.cookie)));
        serde_json::from_str(&get(&self.routes, path, session, StatusCode::OK).await).unwrap()
    }
    async fn change_from(&self, origin: &str, csrf: &str, path: &str, body: Value) -> (u16, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::COOKIE, format!("{SESSION_COOKIE}={}", self.cookie))
            .header(header::ORIGIN, origin)
            .header("x-csrf-token", csrf)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let reply = self.routes.clone().oneshot(request).await.unwrap();
        let status = reply.status().as_u16();
        let bytes = to_bytes(reply.into_body(), 1_048_576).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
    async fn change(&self, path: &str, mut body: Value, expected: u16) -> Value {
        body["request_id"] = json!(Uuid::new_v4());
        let (status, reply) = self.change_from(ORIGIN, &self.csrf, path, body).await;
        assert_eq!(status, expected, "{path} {reply}");
        reply
    }
}

#[tokio::test]
#[ignore = "Requires the disconnected compact_runtime fixture"]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn compact_http_contract() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET").unwrap());
    assert!(dir.is_absolute() && dir.is_dir());
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            PgConnectOptions::new()
                .socket(&dir)
                .port(5432)
                .username("muselens_runtime")
                .database("muselens_review")
                .ssl_mode(PgSslMode::Disable),
        )
        .await
        .unwrap();
    let isolated:bool=sqlx::query_scalar("SELECT current_database()='muselens_review' AND current_user='muselens_runtime' AND current_setting('listen_addresses')=''").fetch_one(&pool).await.unwrap();
    assert!(isolated);
    let (agent, request, job, campaign, status): (Uuid, Uuid, Uuid, Uuid, String) = sqlx::query_as(
        "SELECT d.id,e.request_id,j.id,j.campaign_id,j.state FROM library.clients d
         JOIN library.clients e ON e.kind='enrollment' AND e.client_id=d.id
         JOIN library.campaigns c ON c.agent_id=d.id
         JOIN library.jobs j ON j.campaign_id=c.id
         WHERE d.kind='desktop' AND d.name='compact_four' AND c.profile_username IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let key = vec![42; 64];
    let auth = || {
        Some((
            "authorization",
            format!(
                "Bearer {}",
                security::derive_agent_token(&[42; 64], agent, request)
            ),
        ))
    };
    let staging = Arc::new(muselens_media::storage::StagingStore::new(
        dir.join("unused"),
        1048576,
    ));
    let capacity = pg::base::schema::BrowserCapacity::Dedicated;
    let state = ApiState {
        agents: Arc::new(
            pg::computers::agents::AgentRepository::new(pool.clone(), 1, key.clone()).unwrap(),
        ),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
        jobs: Arc::new(
            pg::collection::jobs::JobRepository::new(pool.clone(), 600, key)
                .unwrap()
                .with_capacity(capacity),
        ),
        pace: Arc::new(
            pg::collection::pace::PaceRepository::new(pool.clone(), vec![42; 64]).unwrap(),
        ),
        discovery: Arc::new(pg::collection::discovery::DiscoveryRepository::new(
            pool.clone(),
        )),
        posts: Arc::new(pg::collection::posts::PostRepository::new(pool.clone())),
        uploads: Arc::new(pg::photos::uploads::UploadRepository::new(pool.clone())),
        receipts: Arc::new(
            pg::photos::analysis_receipts::AnalysisReceiptRepository::new(pool.clone(), 1048576),
        ),
        staging,
        updates: Default::default(),
        protocol_version: 1,
        max_json_bytes: 65536,
        max_upload_bytes: 1048576,
    };

    let client = api::router(state);
    let path = format!("/api/v1/agents/{agent}/profiles");
    let profiles: Value =
        serde_json::from_str(&get(&client, &path, auth(), StatusCode::OK).await).unwrap();
    assert_eq!(profiles["profiles"].as_array().unwrap().len(), 4);
    // The folders come only when they are asked for.
    for (asks, folders) in [(vec![], 0), (vec![("X-MuseLens-Profile-Folders", "1")], 4)] {
        let mut request = Request::builder().uri(&path);
        for (name, value) in auth()
            .into_iter()
            .chain(asks.iter().map(|(name, value)| (*name, value.to_string())))
        {
            request = request.header(name, value);
        }
        let reply = client
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let reply = to_bytes(reply.into_body(), 1_048_576).await.unwrap();
        let reply: Value = serde_json::from_slice(&reply).unwrap();
        let shown = reply["profiles"].as_array().unwrap().iter();
        assert_eq!(
            shown.filter(|p| p["folder"].is_string()).count(),
            folders,
            "{asks:?}"
        );
    }
    get(
        &client,
        &format!("/api/v1/agents/{}/profiles", Uuid::new_v4()),
        auth(),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let reply: Value = serde_json::from_str(
        &get(
            &client,
            &format!("/api/v1/jobs/{job}/status"),
            auth(),
            StatusCode::OK,
        )
        .await,
    )
    .unwrap();
    assert_eq!(reply["job_id"], job.to_string());
    assert_eq!(reply["campaign_id"], campaign.to_string());
    assert_eq!(reply["state"], status);
    assert_eq!(reply["terminal"], false);
    // A permit needs the computer's own key and a name for the question. A refusal is an
    // ordinary answer, never a 429 of this server.
    let pace = async |path: &str, body: Value, key: Option<Uuid>, expected: StatusCode| {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/pace/{path}"))
            .header(header::CONTENT_TYPE, "application/json");
        if let Some((name, value)) = auth() {
            request = request.header(name, value);
        }
        if let Some(key) = key {
            request = request.header("idempotency-key", key.to_string());
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let reply = client.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), expected);
        let bytes = to_bytes(reply.into_body(), 65_536).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let login = "72000000001";
    let question = json!({"login":login,"wants":"action"});
    pace("ask", question.clone(), None, StatusCode::BAD_REQUEST).await;
    let answer = pace("ask", question, Some(Uuid::new_v4()), StatusCode::OK).await;
    assert_eq!(answer["granted"], true);
    let report = json!({"login":login,"round":0,"retry_after_seconds":60});
    let answer = pace("slow-down", report, Some(Uuid::new_v4()), StatusCode::OK).await;
    assert_eq!(answer["granted"], false);
    assert_eq!(answer["wait"]["reason"], "slow_down");
    let answer = pace(
        "go-on",
        json!({"login":login,"round":1}),
        Some(Uuid::new_v4()),
        StatusCode::OK,
    )
    .await;
    assert_eq!(answer["wait"]["reason"], "slow_down");
    let page = WebV1State {
        sign_in: Arc::new(crate::sign_in::tests::sign_in(
            Arc::new(pg::computers::admin_sessions::AdminSessionRepository::new(
                pool.clone(),
            )),
            "fixture",
        )),
        ..super::state(Arc::new(Fake::default()), 1).0
    };
    let (cookie, _) = page.sign_in.open("fixture", false).await.unwrap();
    let mut asked = HeaderMap::new();
    let kept = format!("{SESSION_COOKIE}={cookie}").parse().unwrap();
    asked.insert(header::COOKIE, kept);
    let holder = page.sign_in.holder(&asked).await.unwrap();
    let computers = ComputersState {
        page: page.clone(),
        desk: Arc::new(pg::computers::connections::Connections::new(pool.clone())),
        agents: Arc::new(pg::computers::agents::AgentAdministrationRepository::new(
            pool.clone(),
        )),
        board: Arc::new(NoBoard),
    };
    let owner = Owner {
        routes: operator_routes()
            .with_state(super::operator::state(page, &pool))
            .merge(computer_routes().with_state(computers)),
        cookie,
        csrf: holder.csrf,
    };
    for path in [
        "/web/v1/photos/records",
        "/web/v1/jobs",
        "/web/v1/jobs?view=history",
        "/web/v1/configuration",
        "/web/v1/storage",
        "/web/v1/audit",
        "/web/v1/overview",
        "/web/v1/profiles/records",
    ] {
        get(&owner.routes, path, None, StatusCode::UNAUTHORIZED).await;
        let told = owner.ask(path).await.to_string();
        assert!(!told.contains(&holder.session) && !told.contains(&owner.cookie));
    }
    let jobs = owner.ask("/web/v1/jobs").await;
    let schedule = &jobs["all_enabled_schedule"];
    assert_eq!(schedule["scheduled_count"], 1);
    let mut skipped: Vec<_> = schedule["skipped_profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    skipped.sort_unstable();
    assert_eq!(skipped, ["compact_one", "compact_three", "compact_two"]);
    // Rejected CSRF/origin checks happen before any repository mutation.
    let baseline: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.events WHERE event_type='audit'")
            .fetch_one(&pool)
            .await
            .unwrap();
    for path in [
        "/web/v1/configuration".to_owned(),
        "/web/v1/computers/code".to_owned(),
        "/web/v1/storage".to_owned(),
        format!("/web/v1/jobs/{job}/cancel"),
        "/web/v1/jobs/cancel".to_owned(),
        "/web/v1/profiles/delete".to_owned(),
    ] {
        for (origin, csrf) in [
            (ORIGIN, "invalid"),
            ("https://foreign.invalid", owner.csrf.as_str()),
        ] {
            let body = json!({"request_id": Uuid::new_v4()});
            let (status, _) = owner.change_from(origin, csrf, &path, body).await;
            assert_eq!(status, 403, "{path}");
        }
    }
    let after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.events WHERE event_type='audit'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(baseline, after);

    let mut document = default_configuration().unwrap().into_value();
    document["browsing"]["speed"] = json!(1.25);
    let before_configs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.settings WHERE category='policy' AND name='download'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let made = owner
        .change(
            "/web/v1/configuration",
            json!({"document":document,"note":"Compact policy fixture"}),
            200,
        )
        .await;
    let revision: (i64, i64) = sqlx::query_as(
        "SELECT max(id),count(*) FROM library.settings WHERE category='policy' AND name='download'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(revision.1, before_configs + 1);
    assert_eq!(made["id"], revision.0);
    let path = format!("/web/v1/configuration/{}/activate", revision.0);
    let rules = owner.change(&path, json!({}), 200).await;
    assert_eq!(rules["document"]["browsing"]["speed"], 1.25);
    let active: bool = sqlx::query_scalar("SELECT active FROM library.settings WHERE id=$1")
        .bind(revision.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(active);
    // Already pinned jobs keep their accepted configuration.
    let pinned: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT FROM library.jobs WHERE config_revision_id=$1)",
    )
    .bind(revision.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(pinned);

    let codes_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.clients WHERE kind='enrollment'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let code = owner
        .change(
            "/web/v1/computers/code",
            json!({"label":"Compact spare client","lifetime_minutes":15}),
            200,
        )
        .await;
    let code = code["code"].as_str().unwrap();
    assert!(code.starts_with("http://127.0.0.1:8081#igenroll1."));
    let codes_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.clients WHERE kind='enrollment'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(codes_after, codes_before + 1);
    // Revoke an existing separate fixture identity as its screen does.
    let spare: Uuid = sqlx::query_scalar(
        "SELECT id FROM library.clients WHERE kind='desktop' AND name='compact_three'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let path = format!("/web/v1/computers/{spare}/disconnect");
    owner.change(&path, json!({}), 200).await;
    let revoked:bool=sqlx::query_scalar("SELECT NOT enabled AND NOT EXISTS(SELECT FROM library.clients credential WHERE credential.kind='credential' AND credential.client_id=desktop.id AND credential.revoked_at IS NULL) FROM library.clients desktop WHERE desktop.id=$1 AND desktop.kind='desktop'").bind(spare).fetch_one(&pool).await.unwrap();
    assert!(revoked);

    let archive: Uuid = sqlx::query_scalar(
        "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut place = json!({"location_key":"compact_fixture","archive_uuid":archive,"enabled":true});
    let places = owner.change("/web/v1/storage", place.clone(), 200).await;
    assert_eq!(places["archives"].as_array().unwrap().len(), 1);
    place["archive_uuid"] = json!(Uuid::new_v4());
    owner.change("/web/v1/storage", place, 409).await;
    let preserved:bool=sqlx::query_scalar("SELECT archive_uuid=$1 AND enabled FROM library.storage_roots WHERE location_key='compact_fixture'").bind(archive).fetch_one(&pool).await.unwrap();
    assert!(preserved);

    let profiles = pg::profiles::directory::ProfileRepository::new(pool.clone());
    let idle = profiles
        .create_profile(
            NewProfile {
                username: "compact_archive_idle",
                folder: "CompactArchiveIdle",
                enabled: true,
                selection_weight: 1,
            },
            "fixture",
        )
        .await
        .unwrap();
    let before_jobs: Value =
        sqlx::query_scalar("SELECT jsonb_agg(to_jsonb(j) ORDER BY id) FROM library.jobs j")
            .fetch_one(&pool)
            .await
            .unwrap();
    let active_profile: i64 = sqlx::query_scalar("SELECT profile_id FROM library.jobs WHERE id=$1")
        .bind(job)
        .fetch_one(&pool)
        .await
        .unwrap();
    let busy = profiles.archive_profile(active_profile, "fixture").await;
    assert!(busy.is_err());
    profiles.archive_profile(idle, "fixture").await.unwrap();
    let archived: Value =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM library.profiles p WHERE id=$1")
            .bind(idle)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(archived["enabled"], false);
    assert!(!archived["archived_at"].is_null());
    profiles.archive_profile(idle, "fixture").await.unwrap();
    let repeated: Value =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM library.profiles p WHERE id=$1")
            .bind(idle)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(archived == repeated);
    assert!(
        profiles
            .create_profile(
                NewProfile {
                    username: "compact_archive_idle",
                    folder: "CompactArchiveIdle",
                    enabled: true,
                    selection_weight: 1
                },
                "fixture"
            )
            .await
            .is_err()
    );
    let after_jobs: Value =
        sqlx::query_scalar("SELECT jsonb_agg(to_jsonb(j) ORDER BY id) FROM library.jobs j")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(before_jobs == after_jobs);

    // Existing released fixture work is eligible for the explicit reviewed path.
    let queued:Uuid=sqlx::query_scalar("SELECT j.id FROM library.jobs j JOIN library.profiles p ON p.id=j.profile_id WHERE p.username='compact_one' AND j.state='queued'").fetch_one(&pool).await.unwrap();
    let target = |listed: &Value, id: Uuid| {
        let jobs = listed["jobs"].as_array().unwrap().iter();
        let job = jobs
            .clone()
            .find(|job| job["id"] == id.to_string())
            .unwrap();
        json!({"job_id":id,"state":"queued","latest_run_id":job["latest_run_id"],
            "configuration_revision_id":job["configuration_revision_id"]})
    };
    let listed = owner.ask("/web/v1/jobs").await;
    let chosen = json!({"jobs":[target(&listed, queued)]});
    let mut otherwise = chosen.clone();
    otherwise["jobs"][0]["configuration_revision_id"] = json!(revision.0);
    owner.change("/web/v1/jobs/cancel", otherwise, 409).await;
    let reply = owner
        .change("/web/v1/jobs/cancel", chosen.clone(), 200)
        .await;
    assert_eq!(reply["cancelled"], 1);
    let terminal:bool=sqlx::query_scalar("SELECT state='cancelled' AND cancel_requested AND finished_at IS NOT NULL FROM library.jobs WHERE id=$1").bind(queued).fetch_one(&pool).await.unwrap();
    assert!(terminal);
    owner.change("/web/v1/jobs/cancel", chosen, 409).await;
    // A computer works on this one, so it does not end as one that waits.
    let working = json!({"jobs":[target(&listed, job)]});
    owner.change("/web/v1/jobs/cancel", working, 409).await;
    let path = format!("/web/v1/jobs/{job}/cancel");
    owner.change(&path, json!({}), 200).await;
    let requested: bool = sqlx::query_scalar(
        "SELECT cancel_requested AND state IN ('leased','running') FROM library.jobs WHERE id=$1",
    )
    .bind(job)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(requested);
    let history = owner.ask("/web/v1/jobs?view=history").await;
    target(&history, queued);
    // What happened says whose job it was, not only its number.
    let audit = owner.ask("/web/v1/audit").await;
    let ended = audit["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["target_type"] == "job" && event["target_id"] == queued.to_string())
        .unwrap();
    assert!(ended["target_name"].is_string());
    pool.close().await;
}
