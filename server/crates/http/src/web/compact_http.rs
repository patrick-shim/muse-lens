//! Same disconnected fixture as compact_runtime. No TCP, user state or real archives.
use super::*;
use crate::api::{self, ApiState};
use axum::body::Body;
use muselens_postgres as pg;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use tower::ServiceExt;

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

async fn post_form(
    app: &Router,
    path: &str,
    cookie: &str,
    origin: &str,
    fields: &[(&str, String)],
    expected: StatusCode,
) -> String {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields.iter().map(|(key, value)| (*key, value.as_str())))
        .finish();
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::COOKIE, format!("{SESSION_COOKIE}={cookie}"))
        .header(header::ORIGIN, origin)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap();
    let reply = app.clone().oneshot(request).await.unwrap();
    assert_eq!(reply.status(), expected, "Synthetic admin form status");
    String::from_utf8(
        to_bytes(reply.into_body(), 1_048_576)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}
fn hidden_field(html: &str, name: &str) -> String {
    html.split(&format!("name=\"{name}\" value=\""))
        .nth(1)
        .and_then(|part| part.split('"').next())
        .unwrap()
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#x2f;", "/")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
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
    // The folders come only when they are asked for, by the present name or by the one that
    // apps of 0.00.13 send.
    for (asks, folders) in [
        (vec![], 0),
        (vec![("X-MuseLens-Profile-Folders", "1")], 4),
        (vec![("X-Scrapper-Profile-Folders", "1")], 4),
    ] {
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
    let state = WebState {
        photos: Arc::new(
            pg::screens::administration::AdministrationReadRepository::new(pool.clone()),
        ),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
        configurations: Arc::new(pg::profiles::configurations::ConfigurationRepository::new(
            pool.clone(),
        )),
        agents: Arc::new(pg::computers::agents::AgentAdministrationRepository::new(
            pool.clone(),
        )),
        archives: Arc::new(pg::archive::archives::ArchiveRegistryRepository::new(
            pool.clone(),
        )),
        administration: Arc::new(
            pg::screens::administration::AdministrationReadRepository::new(pool.clone()),
        ),
        jobs: Arc::new(pg::collection::jobs::JobAdministrationRepository::new(
            pool.clone(),
        )),

        templates: Arc::new(templates().unwrap()),
        max_json_bytes: 65536,
        sign_in: Arc::new(crate::sign_in::tests::sign_in(
            Arc::new(pg::computers::admin_sessions::AdminSessionRepository::new(
                pool.clone(),
            )),
            "fixture",
        )),
        addresses: Addresses {
            home: "https://example.invalid".into(),
            outside: None,
        },
    };
    let (cookie, _) = state.sign_in.open(false).await.unwrap();
    let mut asked = HeaderMap::new();
    let kept = format!("{SESSION_COOKIE}={cookie}").parse().unwrap();
    asked.insert(header::COOKIE, kept);
    let token = state.sign_in.holder(&asked).await.unwrap().session;
    let admin = router(state);
    get(&admin, "/photos", None, StatusCode::SEE_OTHER).await;
    let session = || Some(("cookie", format!("{SESSION_COOKIE}={cookie}")));
    get(&admin, "/photos", session(), StatusCode::OK).await;
    let html = get(&admin, "/jobs", session(), StatusCode::OK).await;
    assert!(html.contains("1 scheduled") && html.contains("3 skipped"));
    for name in ["compact_one", "compact_two", "compact_three"] {
        assert!(html.contains(&format!("<li>@{name}</li>")));
    }
    assert!(!html.contains("<li>@compact_four</li>"));
    assert!(!html.contains("Jobs are read-only"));
    assert!(html.contains("queue-cleanup"));
    get(&admin, "/jobs?view=history", session(), StatusCode::OK).await;
    assert!(!html.contains(&token) && !html.contains(&cookie));
    let csrf = security::csrf_for_session(&[7; 32], &cookie);
    let origin = "https://example.invalid";
    for path in ["/configuration", "/clients", "/storage"] {
        get(&admin, path, None, StatusCode::SEE_OTHER).await;
        let page = get(&admin, path, session(), StatusCode::OK).await;
        for link in ["/configuration", "/clients", "/storage", "/photos"] {
            // MiniJinja encodes slashes in dynamic attribute values.
            assert!(
                page.replace("&#x2f;", "/")
                    .contains(&format!("href=\"{link}\""))
            );
        }
        assert!(!page.contains(&token) && !page.contains(&cookie));
    }
    // Rejected CSRF/origin checks happen before any repository mutation.
    let baseline: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.events WHERE event_type='audit'")
            .fetch_one(&pool)
            .await
            .unwrap();
    for path in [
        "/configuration".to_owned(),
        "/clients/enrollment".to_owned(),
        "/storage".to_owned(),
        format!("/jobs/{job}/cancel"),
        "/jobs/queue-cancel/confirm".to_owned(),
        "/jobs/queue-cancel".to_owned(),
        "/profiles/1/archive".to_owned(),
    ] {
        let mut fields = vec![("csrf_token", "invalid".into())];
        if path == "/jobs/queue-cancel/confirm" {
            fields.push(("job_id", job.to_string()));
        }
        post_form(
            &admin,
            &path,
            &cookie,
            origin,
            &fields,
            StatusCode::FORBIDDEN,
        )
        .await;
        fields[0].1 = csrf.clone();
        post_form(
            &admin,
            &path,
            &cookie,
            "https://foreign.invalid",
            &fields,
            StatusCode::FORBIDDEN,
        )
        .await;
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
    post_form(
        &admin,
        "/configuration",
        &cookie,
        origin,
        &[
            ("csrf_token", csrf.clone()),
            ("document", document.to_string()),
            ("note", "Compact policy fixture".into()),
        ],
        StatusCode::SEE_OTHER,
    )
    .await;
    let revision: (i64, i64) = sqlx::query_as(
        "SELECT max(id),count(*) FROM library.settings WHERE category='policy' AND name='download'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(revision.1, before_configs + 1);
    post_form(
        &admin,
        &format!("/configuration/{}/activate", revision.0),
        &cookie,
        origin,
        &[("csrf_token", csrf.clone())],
        StatusCode::SEE_OTHER,
    )
    .await;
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
    let code_page = post_form(
        &admin,
        "/clients/enrollment",
        &cookie,
        origin,
        &[
            ("csrf_token", csrf.clone()),
            ("label", "Compact spare client".into()),
            ("lifetime_minutes", "15".into()),
        ],
        StatusCode::OK,
    )
    .await;
    assert!(code_page.contains("single-use code"));
    let codes_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.clients WHERE kind='enrollment'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(codes_after, codes_before + 1);
    // Revoke an existing separate fixture identity through the ordinary form.
    let spare: Uuid = sqlx::query_scalar(
        "SELECT id FROM library.clients WHERE kind='desktop' AND name='compact_three'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    post_form(
        &admin,
        &format!("/clients/{spare}/revoke"),
        &cookie,
        origin,
        &[("csrf_token", csrf.clone())],
        StatusCode::SEE_OTHER,
    )
    .await;
    let revoked:bool=sqlx::query_scalar("SELECT NOT enabled AND NOT EXISTS(SELECT FROM library.clients credential WHERE credential.kind='credential' AND credential.client_id=desktop.id AND credential.revoked_at IS NULL) FROM library.clients desktop WHERE desktop.id=$1 AND desktop.kind='desktop'").bind(spare).fetch_one(&pool).await.unwrap();
    assert!(revoked);

    let archive: Uuid = sqlx::query_scalar(
        "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let storage_fields = [
        ("csrf_token", csrf.clone()),
        ("location_key", "compact_fixture".into()),
        ("archive_uuid", archive.to_string()),
        ("enabled", "on".into()),
    ];
    post_form(
        &admin,
        "/storage",
        &cookie,
        origin,
        &storage_fields,
        StatusCode::SEE_OTHER,
    )
    .await;
    let mut replacement = storage_fields.clone();
    replacement[2].1 = Uuid::new_v4().to_string();
    post_form(
        &admin,
        "/storage",
        &cookie,
        origin,
        &replacement,
        StatusCode::CONFLICT,
    )
    .await;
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
    post_form(
        &admin,
        &format!("/profiles/{active_profile}/archive"),
        &cookie,
        origin,
        &[("csrf_token", csrf.clone())],
        StatusCode::CONFLICT,
    )
    .await;
    post_form(
        &admin,
        &format!("/profiles/{idle}/archive"),
        &cookie,
        origin,
        &[("csrf_token", csrf.clone())],
        StatusCode::SEE_OTHER,
    )
    .await;
    let archived: Value =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM library.profiles p WHERE id=$1")
            .bind(idle)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(archived["enabled"], false);
    assert!(!archived["archived_at"].is_null());
    post_form(
        &admin,
        &format!("/profiles/{idle}/archive"),
        &cookie,
        origin,
        &[("csrf_token", csrf.clone())],
        StatusCode::SEE_OTHER,
    )
    .await;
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
    let review = post_form(
        &admin,
        "/jobs/queue-cancel/confirm",
        &cookie,
        origin,
        &[("csrf_token", csrf.clone()), ("job_id", queued.to_string())],
        StatusCode::OK,
    )
    .await;
    let selection = hidden_field(&review, "selection_json");
    let proof = hidden_field(&review, "review_proof");
    let confirm = [
        ("csrf_token", csrf.clone()),
        ("selection_json", selection),
        ("review_proof", proof),
        ("confirm", "cancel_queued_jobs".into()),
    ];
    let result = post_form(
        &admin,
        "/jobs/queue-cancel",
        &cookie,
        origin,
        &confirm,
        StatusCode::OK,
    )
    .await;
    assert!(result.contains("1 job cancelled"));
    let terminal:bool=sqlx::query_scalar("SELECT state='cancelled' AND cancel_requested AND finished_at IS NOT NULL FROM library.jobs WHERE id=$1").bind(queued).fetch_one(&pool).await.unwrap();
    assert!(terminal);
    post_form(
        &admin,
        "/jobs/queue-cancel",
        &cookie,
        origin,
        &confirm,
        StatusCode::CONFLICT,
    )
    .await;
    let blocked = post_form(
        &admin,
        "/jobs/queue-cancel/confirm",
        &cookie,
        origin,
        &[("csrf_token", csrf.clone()), ("job_id", job.to_string())],
        StatusCode::CONFLICT,
    )
    .await;
    assert!(blocked.contains("No jobs were cancelled"));
    post_form(
        &admin,
        &format!("/jobs/{job}/cancel"),
        &cookie,
        origin,
        &[("csrf_token", csrf)],
        StatusCode::SEE_OTHER,
    )
    .await;
    let requested: bool = sqlx::query_scalar(
        "SELECT cancel_requested AND state IN ('leased','running') FROM library.jobs WHERE id=$1",
    )
    .bind(job)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(requested);
    let history = get(&admin, "/jobs?view=history", session(), StatusCode::OK).await;
    assert!(history.contains(&queued.to_string()));
    pool.close().await;
}
