//! The disposable database, archive, API and worker of these checks.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use chrono::Utc;
use muselens_core::{
    Error, Result,
    photos::media::*,
    services::control::*,
    setup::{
        configuration::{ValidatedConfiguration, default_configuration},
        settings::{DatabaseProcessSettings, WorkerProcessSettings},
    },
};
use muselens_http::{
    api::{self, ApiState},
    web_v1,
};
use muselens_media::{
    base::bytes::hash_bytes,
    pictures::decoder::NativeImageInspector,
    storage::{FilesystemArchive, StagingStore},
    worker::ArchiveWorker,
};
use muselens_postgres::base::maintenance::MaintenanceRepository;
use muselens_postgres::{
    archive::archives::ArchiveRegistryRepository,
    base::schema::BrowserCapacity,
    captions::caption_claims::CaptionRepository,
    collection::jobs::JobRepository,
    computers::agents::{AgentAdministrationRepository, AgentRepository},
    profiles::{configurations::ConfigurationRepository, directory::ProfileRepository},
    screens::library::LibraryRepository,
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{io::Cursor, os::unix::fs::PermissionsExt, path::PathBuf, sync::Arc};
use tower::ServiceExt;
use uuid::Uuid;
/// The checks of a server are tested where they are.
struct NoHealth;
#[async_trait::async_trait]
impl muselens_core::services::web_views::HealthReader for NoHealth {
    async fn health(&self) -> Result<muselens_core::contracts::web::ServerHealth> {
        Err(Error::unavailable("Not here."))
    }
}
pub const PRIVATE_HOST: &str = "fixture.invalid";
pub struct Reply {
    pub status: StatusCode,
    pub bytes: Vec<u8>,
}
impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).expect("Synthetic JSON response")
    }
    #[track_caller]
    pub fn expect(&self, status: StatusCode) {
        assert_eq!(
            self.status,
            status,
            "Synthetic HTTP status: {}",
            String::from_utf8_lossy(&self.bytes)
        );
    }
}
pub async fn request(
    router: &Router,
    method: &str,
    path: &str,
    host: &str,
    headers: &[(&str, String)],
    body: Body,
) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host);
    for (key, value) in headers {
        builder = builder.header(*key, value);
    }
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        router.clone().oneshot(builder.body(body).unwrap()),
    )
    .await
    .expect("HTTP fixture request timed out")
    .expect("In-process HTTP service");
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 2 * 1024 * 1024)
        .await
        .expect("Bounded HTTP response")
        .to_vec();
    Reply {
        status: parts.status,
        bytes,
    }
}
pub struct Harness {
    pub pool: PgPool,
    pub files: tempfile::TempDir,
    pub api: Router,
    pub config: ValidatedConfiguration,
    pub archive_uuid: Uuid,
    pub archive_root: PathBuf,
    pub staging_root: PathBuf,
}
impl Harness {
    pub async fn new() -> Self {
        Self::with_jobs(|jobs| jobs).await
    }
    pub async fn with_jobs(jobs: impl FnOnce(JobRepository) -> JobRepository) -> Self {
        crate::promises::listen();
        let socket = PathBuf::from(
            std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
                .expect("Explicit disposable socket"),
        );
        assert!(socket.is_absolute() && socket.is_dir());
        let pool = PgPoolOptions::new()
            .max_connections(6)
            .connect_with(
                PgConnectOptions::new()
                    .socket(&socket)
                    .port(5432)
                    .username("muselens_runtime")
                    .database("muselens_db")
                    .ssl_mode(PgSslMode::Disable),
            )
            .await
            .expect("Disconnected fixture connection");
        let safe:bool=sqlx::query_scalar("SELECT current_database()='muselens_db' AND current_user='muselens_runtime' AND current_setting('listen_addresses')='' AND current_setting('server_version_num')::integer/10000=18 AND NOT rolsuper AND NOT rolcreatedb FROM pg_roles WHERE rolname=current_user").fetch_one(&pool).await.unwrap();
        assert!(safe);
        muselens_postgres::base::schema::verify(&pool)
            .await
            .unwrap();
        let files = tempfile::tempdir().unwrap();
        let staging_root = files.path().join("staging");
        let archive_root = files.path().join("archive");
        std::fs::create_dir(&staging_root).unwrap();
        std::fs::create_dir(&archive_root).unwrap();
        for path in [&staging_root, &archive_root] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let archive_uuid = Uuid::new_v4();
        std::fs::write(
            archive_root.join(".instagram-archive-id"),
            archive_uuid.to_string(),
        )
        .unwrap();
        let key = vec![42; 64];
        let state = ApiState {
            agents: Arc::new(AgentRepository::new(pool.clone(), 1, key.clone()).unwrap()),
            profiles: Arc::new(ProfileRepository::new(pool.clone())),
            jobs: Arc::new(jobs(
                JobRepository::new(pool.clone(), 600, key)
                    .unwrap()
                    .with_capacity(BrowserCapacity::Dedicated),
            )),
            pace: Arc::new(
                muselens_postgres::collection::pace::PaceRepository::new(
                    pool.clone(),
                    vec![42; 64],
                )
                .unwrap(),
            ),
            discovery: Arc::new(
                muselens_postgres::collection::discovery::DiscoveryRepository::new(pool.clone()),
            ),
            posts: Arc::new(muselens_postgres::collection::posts::PostRepository::new(
                pool.clone(),
            )),
            uploads: Arc::new(muselens_postgres::photos::uploads::UploadRepository::new(
                pool.clone(),
            )),
            receipts: Arc::new(
                muselens_postgres::photos::analysis_receipts::AnalysisReceiptRepository::new(
                    pool.clone(),
                    1048576,
                ),
            ),
            staging: Arc::new(StagingStore::new(staging_root.clone(), 1048576)),
            updates: muselens_http::base::updates::Updates::default()
                .with_maintenance(Arc::new(MaintenanceRepository::new(pool.clone()))),
            protocol_version: 1,
            max_json_bytes: 65536,
            max_upload_bytes: 1048576,
        };
        // What the app asks for through these routers, the service serves too.
        let profiles = web_v1::app_router(web_v1::AppProfiles {
            agents: state.agents.clone(),
            profiles: Arc::new(ProfileRepository::new(pool.clone())),
        });
        let library = web_v1::library_router(web_v1::AppLibrary {
            faces: web_v1::FacesDrawn::default(),
            agents: state.agents.clone(),
            library: Arc::new(LibraryRepository::new(pool.clone())),
            captions: Arc::new(CaptionRepository::new(pool.clone())),
            board: Arc::new(muselens_postgres::computers::board::SharedBoard::new(pool.clone()).0),
            health: Arc::new(NoHealth),
            updates: state.updates.clone(),
            originals: Some(web_v1::Originals::new(FilesystemArchive {
                staging_root: staging_root.clone(),
                archive_root: archive_root.clone(),
                archive_uuid,
                require_mount: false,
            })),
        });
        let logs = api::logs_router(api::LogsState::new(
            state.agents.clone(),
            Arc::new(muselens_postgres::base::log_names::LogNameRepository::new(
                pool.clone(),
            )),
            false,
        ));
        Self {
            pool,
            files,
            api: api::router(state)
                .merge(logs)
                .merge(profiles)
                .merge(library),
            config: default_configuration().unwrap(),
            archive_uuid,
            archive_root,
            staging_root,
        }
    }
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
    pub async fn api(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        key: Option<Uuid>,
        value: Option<Value>,
    ) -> Reply {
        let mut headers = Vec::new();
        if let Some(token) = token {
            headers.push(("authorization", format!("Bearer {token}")));
        }
        if let Some(key) = key {
            headers.push(("idempotency-key", key.to_string()));
        }
        let body = if let Some(value) = value {
            headers.push(("content-type", "application/json".into()));
            Body::from(serde_json::to_vec(&value).unwrap())
        } else {
            Body::empty()
        };
        request(&self.api, method, path, PRIVATE_HOST, &headers, body).await
    }
    pub fn archive(&self) -> FilesystemArchive {
        FilesystemArchive {
            staging_root: self.staging_root.clone(),
            archive_root: self.archive_root.clone(),
            archive_uuid: self.archive_uuid,
            require_mount: false,
        }
    }
    pub async fn downloader(&self) -> Client {
        let pool = self.pool().clone();
        self.profile("download_fixture", "Photos").await;
        let configurations = ConfigurationRepository::new(pool.clone());
        let revision = configurations
            .create_config_revision(&self.config, "fixture", None)
            .await
            .unwrap();
        configurations
            .activate_config(revision.id, "fixture")
            .await
            .unwrap();
        ArchiveRegistryRepository::new(pool.clone())
            .register_server_archive(
                ArchiveRegistration {
                    location_key: "compact_fixture",
                    archive_uuid: self.archive_uuid,
                    enabled: true,
                    scanner_source_id: None,
                    scanner_relative_prefix: None,
                    clear_scanner_binding: false,
                },
                "fixture",
            )
            .await
            .unwrap();
        self.enroll("HTTP download fixture").await
    }
    pub async fn profile(&self, username: &str, folder: &str) {
        ProfileRepository::new(self.pool.clone())
            .create_profile(
                NewProfile {
                    username,
                    folder,
                    enabled: true,
                    selection_weight: 1,
                },
                "fixture",
            )
            .await
            .unwrap();
    }
    pub async fn enroll(&self, name: &str) -> Client {
        let code = AgentAdministrationRepository::new(self.pool.clone())
            .create_enrollment_code("fixture", None, 15)
            .await
            .unwrap();
        let policy = self.config.analysis_policy().unwrap();
        let capabilities = json!({"browsers":["webkit"],"client_processing_contracts":[1],"profile_scope_contracts":[1],"pace_contracts":[1],"content_hashes":["sha256","sha512","blake3"],"model_manifests":[policy.model_manifest_sha256],"analysis_policy_contracts":[2],"analysis_providers":["onnx_cpu"],"contract":muselens_core::CLIENT_CONTRACT});
        let enrollment=self.api("POST","/api/v1/agents/enroll",None,Some(Uuid::new_v4()),Some(json!({"name":name,"os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":capabilities,"enrollment_code":code}))).await;
        enrollment.expect(StatusCode::CREATED);
        let value = enrollment.json();
        Client {
            id: Uuid::parse_str(value["agent_id"].as_str().unwrap()).unwrap(),
            token: value["agent_token"].as_str().unwrap().into(),
            capabilities,
        }
    }
    pub fn worker(&self) -> ArchiveWorker {
        self.worker_with(Arc::new(self.archive()))
    }
    pub fn worker_with(&self, storage: Arc<dyn ArchiveStorage>) -> ArchiveWorker {
        self.worker_of(self.pool.clone(), storage)
    }
    pub fn worker_of(&self, pool: PgPool, storage: Arc<dyn ArchiveStorage>) -> ArchiveWorker {
        let settings = WorkerProcessSettings {
            database: DatabaseProcessSettings {
                dsn_file: self.files.path().join("unused"),
                ca_file: self.files.path().join("unused-ca"),
                host: "fixture.invalid".into(),
                port: 5432,
                database: "muselens_db".into(),
                statement_timeout_ms: 20000,
                lock_timeout_ms: 10000,
            },
            staging_root: self.staging_root.clone(),
            archive_root: self.archive_root.clone(),
            archive_uuid: self.archive_uuid,
            worker_name: "compact-media".into(),
            lease_seconds: 60,
            poll_seconds: 1,
            max_attempts: 3,
            max_upload_bytes: 1048576,
            log_level: "info".into(),
            binding_check_seconds: 60,
            retry_max_seconds: 60,
        };
        ArchiveWorker::new(settings, pool, storage, Arc::new(NativeImageInspector))
    }
    pub async fn claim(&self, client: &Client) -> Value {
        self.claim_profile(client, "download_fixture").await
    }
    pub async fn claim_profile(&self, client: &Client, username: &str) -> Value {
        self.claim_campaign(client, Uuid::new_v4(), username)
            .await
            .0
    }
    pub async fn claim_campaign(
        &self,
        client: &Client,
        campaign: Uuid,
        username: &str,
    ) -> (Value, Uuid, Value) {
        let request = json!({"campaign_id":campaign,"profile_username":username,"capabilities":client.capabilities});
        let key = Uuid::new_v4();
        let reply = self
            .api(
                "POST",
                "/api/v1/jobs/claim",
                Some(&client.token),
                Some(key),
                Some(request.clone()),
            )
            .await;
        reply.expect(StatusCode::OK);
        (reply.json(), key, request)
    }
    /// The whole list of the profile, unless the server still has it from the run before.
    /// A code that begins with `PINNED` is of a post in a pinned place.
    pub async fn discover(&self, client: &Client, claim: &Value, codes: &[&str]) -> Value {
        let Some(scan) = whole_list(claim) else {
            return Value::Null;
        };
        let mut body = lease(claim);
        body["scan"] = scan;
        body["posts"]=json!(codes.iter().enumerate().map(|(index,code)|json!({"shortcode":code,"canonical_url":format!("https://www.instagram.com/p/{code}/"),"position":index+1,"pin_state":if code.starts_with("PINNED") {"pinned"} else {"unpinned"},"membership_state":"verified"})).collect::<Vec<_>>());
        let reply = self
            .api(
                "POST",
                &format!(
                    "/api/v1/jobs/{}/discoveries",
                    claim["job_id"].as_str().unwrap()
                ),
                Some(&client.token),
                Some(Uuid::new_v4()),
                Some(body),
            )
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    /// What the server has of a post that the app begins again.
    pub async fn resume(&self, client: &Client, claim: &Value, code: &str) -> Value {
        let job = claim["job_id"].as_str().unwrap();
        let reply = self
            .api(
                "POST",
                &format!("/api/v1/jobs/{job}/posts/{code}/resume"),
                Some(&client.token),
                Some(Uuid::new_v4()),
                Some(lease(claim)),
            )
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    pub async fn inspect(&self, client: &Client, claim: &Value, code: &str) {
        let mut body = lease(claim);
        body["published_at_utc"] = json!("2026-10-01T00:00:00Z");
        body["observed_at"] = json!(Utc::now().to_rfc3339());
        self.api(
            "POST",
            &format!(
                "/api/v1/jobs/{}/posts/{code}/inspect",
                claim["job_id"].as_str().unwrap()
            ),
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(body),
        )
        .await
        .expect(StatusCode::OK);
    }
    pub async fn analyze(
        &self,
        client: &Client,
        claim: &Value,
        code: &str,
        payload: &[u8],
        decision: AnalysisDecision,
    ) -> (Value, Value, ProcessingReport) {
        let descriptor = Self::descriptor(code, payload);
        self.analyze_descriptor(client, claim, descriptor, payload, decision)
            .await
    }
    /// The app tells the server about a photo and stops before the analysis.
    pub async fn declare(
        &self,
        client: &Client,
        claim: &Value,
        code: &str,
        payload: &[u8],
    ) -> Value {
        let descriptor = Self::descriptor(code, payload);
        self.declare_descriptor(client, claim, &descriptor, payload)
            .await
    }
    pub fn descriptor(code: &str, payload: &[u8]) -> Value {
        json!({"post_shortcode":code,"slide_index":1,"stable_key":format!("{code}:1"),"kind":"photo","declared_byte_size":payload.len(),"declared_content_type":"image/png","file_suffix":".png","observed_at":Utc::now().to_rfc3339(),"carousel_complete":true,"expected_assets":1})
    }
    pub async fn declare_descriptor(
        &self,
        client: &Client,
        claim: &Value,
        descriptor: &Value,
        payload: &[u8],
    ) -> Value {
        let reply = self
            .send_preflight(client, claim, descriptor, payload)
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    pub async fn preflight(
        &self,
        client: &Client,
        claim: &Value,
        code: &str,
        payload: &[u8],
    ) -> Reply {
        self.send_preflight(client, claim, &Self::descriptor(code, payload), payload)
            .await
    }
    async fn send_preflight(
        &self,
        client: &Client,
        claim: &Value,
        descriptor: &Value,
        payload: &[u8],
    ) -> Reply {
        let mut body = lease(claim);
        body["contract_version"] = json!(1);
        body["descriptor"] = descriptor.clone();
        body["byte_identity"] = json!(hash_bytes(payload).unwrap());
        let job = claim["job_id"].as_str().unwrap();
        self.api(
            "POST",
            &format!("/api/v1/jobs/{job}/assets/preflight"),
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(body),
        )
        .await
    }
    /// What the app says of a photo it looked at.
    pub fn report(&self, payload: &[u8], decision: AnalysisDecision) -> ProcessingReport {
        let policy = self.config.analysis_policy().unwrap();
        ProcessingReport {
            report_id: Uuid::new_v4().to_string(),
            byte_identity: hash_bytes(payload).unwrap(),
            metadata: ImageMetadata {
                // Where a PNG has it.
                width: u32::from_be_bytes(payload[16..20].try_into().unwrap()),
                height: 2,
                format: "PNG".into(),
                mime_type: "image/png".into(),
                file_suffix: ".png".into(),
            },
            analysis: AnalysisResult {
                decision,
                had_error: false,
                policy_sha256: policy.policy_sha256,
                model_manifest_sha256: policy.model_manifest_sha256,
                analyzer_version: policy.analyzer_version,
                decision_policy_version: policy.decision_policy_version,
                runtime_provider: "onnx_cpu".into(),
                runtime_versions: json!({"fixture":"synthetic client observation"}),
                evidence: json!({}),
                wanted: false,
            },
        }
    }
    pub async fn analyze_descriptor(
        &self,
        client: &Client,
        claim: &Value,
        descriptor: Value,
        payload: &[u8],
        decision: AnalysisDecision,
    ) -> (Value, Value, ProcessingReport) {
        let receipt = self
            .declare_descriptor(client, claim, &descriptor, payload)
            .await;
        let job = claim["job_id"].as_str().unwrap();
        let report = self.report(payload, decision);
        let mut body = lease(claim);
        body["contract_version"] = json!(1);
        body["receipt_id"] = receipt["receipt_id"].clone();
        body["report"] = json!(report);
        let analyzed = self
            .api(
                "POST",
                &format!("/api/v1/jobs/{job}/assets/{}/analysis", receipt["asset_id"]),
                Some(&client.token),
                Some(Uuid::new_v4()),
                Some(body),
            )
            .await;
        analyzed.expect(StatusCode::OK);
        (analyzed.json(), descriptor, report)
    }
    pub async fn receipt(&self, client: &Client, claim: &Value, id: &Value) -> Value {
        let reply = self
            .api(
                "GET",
                &format!(
                    "/api/v1/jobs/{}/asset-receipts/{}",
                    claim["job_id"].as_str().unwrap(),
                    id.as_str().unwrap()
                ),
                Some(&client.token),
                None,
                None,
            )
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    pub async fn complete(&self, client: &Client, claim: &Value) {
        self.api(
            "POST",
            &format!(
                "/api/v1/jobs/{}/complete",
                claim["job_id"].as_str().unwrap()
            ),
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(lease(claim)),
        )
        .await
        .expect(StatusCode::OK);
    }
    pub async fn terminal(&self, client: &Client, claim: &Value) -> Value {
        let reply = self
            .api(
                "GET",
                &format!("/api/v1/jobs/{}/status", claim["job_id"].as_str().unwrap()),
                Some(&client.token),
                None,
                None,
            )
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
}
pub struct Client {
    pub id: Uuid,
    pub token: String,
    pub capabilities: Value,
}
/// How an app reads a list in one go. One that was read to its end is not read again, and one
/// that was cut off is read from its top.
pub fn whole_list(claim: &Value) -> Option<Value> {
    let kept = &claim["resume_discovery"];
    if kept["state"] == "closed" {
        return None;
    }
    let mut scan = json!({"mode":"bootstrap","pass_number":1,"batch_sequence":1,"final_batch":true,"reached_end":true,"coverage_incomplete":false});
    if !kept.is_null() {
        scan["restart_checkpoint"] = json!(true);
    }
    Some(scan)
}
pub fn lease(claim: &Value) -> Value {
    json!({"run_id":claim["run_id"],"lease_token":claim["lease_token"],"fence_generation":claim["fence_generation"]})
}
pub fn png(color: [u8; 4]) -> Vec<u8> {
    wide_png(3, color)
}
pub fn wide_png(width: u32, color: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, 2, image::Rgba(color));
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}
