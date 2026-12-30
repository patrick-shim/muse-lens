//! Actual router transport with counted post capability and no database connection.
use async_trait::async_trait;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use muselens_core::{
    Error, Result,
    base::security,
    contracts::{agents::*, discovery::*},
    photos::media::AssetKind,
    services::control::*,
};
use muselens_http::api::{ApiState, router};
use muselens_media::storage::StagingStore;
use muselens_postgres::{
    collection::{discovery::DiscoveryRepository, jobs::JobRepository},
    photos::{analysis_receipts::AnalysisReceiptRepository, uploads::UploadRepository},
    profiles::directory::ProfileRepository,
};
use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tower::ServiceExt;
use uuid::Uuid;

const AGENT: &str = "11111111-1111-4111-8111-111111111111";
const JOB: &str = "22222222-2222-4222-8222-222222222222";
const KEY: &str = "33333333-3333-4333-8333-333333333333";
const RUN: &str = "44444444-4444-4444-8444-444444444444";
const TOKEN: &str = "01234567890123456789012345678901";

struct Probe {
    seals: AtomicUsize,
}
#[async_trait]
impl Agents for Probe {
    async fn authenticate_agent(
        &self,
        id: Uuid,
        _: &str,
        _: AuthenticationMode,
    ) -> Result<AuthenticatedAgent> {
        assert_eq!(id.to_string(), AGENT);
        Ok(AuthenticatedAgent {
            id,
            name: "transport fixture".into(),
            os_name: "macos".into(),
            protocol_version: 1,
            capabilities: json!({}),
        })
    }
    async fn enroll_agent(&self, _: &EnrollmentRequest, _: Uuid) -> Result<EnrollmentResponse> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn agent_runs(&self, _: Uuid, _: &str) -> Result<()> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn heartbeat_agent(
        &self,
        _: Uuid,
        _: &AgentHeartbeatRequest,
        _: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn reconcile_idempotency(
        &self,
        _: Uuid,
        _: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse> {
        Err(Error::internal("Unexpected fixture capability."))
    }
}
#[async_trait]
impl Posts for Probe {
    async fn skip_post(
        &self,
        _: Uuid,
        _: Uuid,
        _: Uuid,
        _: &str,
        _: &PostSkipRequest,
    ) -> Result<MutationReply<PostSkipResponse>> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn seal_post(
        &self,
        job: Uuid,
        agent: Uuid,
        key: Uuid,
        code: &str,
        request: &PostSealRequest,
    ) -> Result<MutationReply<PostSealResponse>> {
        self.seals.fetch_add(1, Ordering::SeqCst);
        assert_eq!(job.to_string(), JOB);
        assert_eq!(agent.to_string(), AGENT);
        assert_eq!(key.to_string(), KEY);
        assert_eq!(code, "Observed");
        assert_eq!(request.run_id.to_string(), RUN);
        assert_eq!(request.lease_token, TOKEN);
        assert_eq!(request.fence_generation, 7);
        assert_eq!(request.slides.len(), 2);
        assert!(matches!(request.slides[0].kind, AssetKind::Photo));
        assert!(matches!(request.slides[1].kind, AssetKind::Video));
        assert_eq!(request.slides[0].stable_key, "observed:1");
        assert_eq!(request.slides[1].stable_key, "observed:2");
        Ok(MutationReply::Fresh(PostSealResponse {
            post_id: 19,
            shortcode: code.into(),
            expected_assets: 2,
            duplicate: false,
        }))
    }
    async fn inspect_post(
        &self,
        _: Uuid,
        _: Uuid,
        _: Uuid,
        _: &str,
        _: &PostInspectionRequest,
    ) -> Result<MutationReply<PostInspectionResponse>> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn resume_post(
        &self,
        _: Uuid,
        _: Uuid,
        _: Uuid,
        _: &str,
        _: &PostResumeRequest,
    ) -> Result<MutationReply<PostResumeResponse>> {
        Err(Error::internal("Unexpected fixture capability."))
    }
    async fn defer_post(
        &self,
        _: Uuid,
        _: Uuid,
        _: Uuid,
        _: &str,
        _: &PostDeferRequest,
    ) -> Result<MutationReply<PostDeferResponse>> {
        Err(Error::internal("Unexpected fixture capability."))
    }
}
struct Harness {
    app: axum::Router,
    probe: Arc<Probe>,
    _directory: tempfile::TempDir,
}
impl Harness {
    async fn new() -> Self {
        // Closed before composition: these unused ports cannot open a socket.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://fixture@127.0.0.1:1/fixture")
            .unwrap();
        pool.close().await;
        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let probe = Arc::new(Probe {
            seals: AtomicUsize::new(0),
        });
        let app = router(ApiState {
            agents: probe.clone(),
            profiles: Arc::new(ProfileRepository::new(pool.clone())),
            jobs: Arc::new(JobRepository::new(pool.clone(), 60, vec![7; 32]).unwrap()),
            pace: Arc::new(
                muselens_postgres::collection::pace::PaceRepository::new(pool.clone(), vec![7; 32])
                    .unwrap(),
            ),
            discovery: Arc::new(DiscoveryRepository::new(pool.clone())),
            posts: probe.clone(),
            uploads: Arc::new(UploadRepository::new(pool.clone())),
            receipts: Arc::new(AnalysisReceiptRepository::new(pool, 1024)),
            staging: Arc::new(StagingStore::new(directory.path().into(), 1024)),
            updates: Default::default(),
            protocol_version: 1,
            max_json_bytes: 4096,
            max_upload_bytes: 1024,
        });
        Self {
            app,
            probe,
            _directory: directory,
        }
    }
    async fn request(&self, raw: &str, authenticated: bool, keyed: bool) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/jobs/{JOB}/posts/Observed/seal"))
            .header("content-type", "application/json");
        if authenticated {
            request = request.header(
                "authorization",
                format!(
                    "Bearer {}",
                    security::derive_agent_token(
                        &[7; 32],
                        Uuid::parse_str(AGENT).unwrap(),
                        Uuid::parse_str(KEY).unwrap()
                    )
                ),
            );
        }
        if keyed {
            request = request.header("idempotency-key", KEY);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(raw.to_owned())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
}
fn payload() -> String {
    json!({"run_id":RUN,"lease_token":TOKEN,"fence_generation":7,"slides":[
        {"slide_index":1,"stable_key":"observed:1","kind":"photo"},
        {"slide_index":2,"stable_key":"observed:2","kind":"video"}
    ]})
    .to_string()
}
#[tokio::test]
async fn authenticated_post_seal_dispatches_exact_route_lease_and_observed_vector() {
    let harness = Harness::new().await;
    let (status, response) = harness.request(&payload(), true, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        response,
        json!({"post_id":19,"shortcode":"Observed","expected_assets":2,"duplicate":false})
    );
    assert_eq!(harness.probe.seals.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn malformed_or_ambiguous_raw_json_never_executes_post_seal_capability() {
    let harness = Harness::new().await;
    let valid = payload();
    for raw in [
        valid.replace(
            "\"fence_generation\":7",
            "\"fence_generation\":8,\"fence_generation\":7",
        ),
        valid.replace("\"slide_index\":1", "\"slide_index\":2,\"slide_index\":1"),
        valid.replace(
            "\"kind\":\"photo\"",
            "\"kind\":\"photo\",\"k\\u0069nd\":\"photo\"",
        ),
        valid.replace("\"slides\":[", "\"slides\":[],\"slides\":["),
        "{\"slides\":[".into(),
    ] {
        assert_eq!(
            harness.request(&raw, true, true).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(harness.probe.seals.load(Ordering::SeqCst), 0);
    }
}
#[tokio::test]
async fn post_seal_authentication_idempotency_and_size_guards_precede_capability() {
    let harness = Harness::new().await;
    assert_eq!(
        harness.request(&payload(), false, true).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        harness.request(&payload(), true, false).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        harness.request(&"x".repeat(4097), true, true).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(harness.probe.seals.load(Ordering::SeqCst), 0);
}
