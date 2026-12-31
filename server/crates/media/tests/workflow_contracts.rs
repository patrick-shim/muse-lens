use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result, photos::media::*, setup::configuration::default_configuration,
};
use muselens_media::{
    base::bytes::hash_bytes,
    publishing::{verification::ArchiveVerifier, workflow::PublicationService},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

type Events = Arc<Mutex<Vec<&'static str>>>;
fn event(events: &Events, name: &'static str) {
    events.lock().unwrap().push(name);
}
fn integrity() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "publication_integrity",
        "Fixture live path changed.",
    )
}
fn fixture() -> (PublicationClaim, VerifiedImageMetadata, Vec<u8>) {
    let payload = b"fixture image bytes".to_vec();
    let identity = hash_bytes(&payload).unwrap();
    let config = default_configuration().unwrap();
    let policy = config.analysis_policy().unwrap();
    let report = ProcessingReport {
        report_id: Uuid::new_v4().to_string(),
        byte_identity: identity.clone(),
        metadata: ImageMetadata {
            width: 2,
            height: 2,
            format: "PNG".into(),
            mime_type: "image/png".into(),
            file_suffix: ".png".into(),
        },
        analysis: AnalysisResult {
            decision: AnalysisDecision::Human,
            had_error: false,
            policy_sha256: policy.policy_sha256.clone(),
            model_manifest_sha256: policy.model_manifest_sha256.clone(),
            analyzer_version: policy.analyzer_version.clone(),
            decision_policy_version: policy.decision_policy_version.clone(),
            runtime_provider: "onnx_cpu".into(),
            runtime_versions: json!({}),
            evidence: json!({}),
            wanted: false,
        },
    };
    let scope = MediaWorkScope {
        task_id: Uuid::new_v4(),
        receipt_id: Uuid::new_v4(),
        job_id: Uuid::new_v4(),
        worker_id: Uuid::new_v4(),
        fence_generation: 1,
        lease_token: "fixture lease secret".into(),
        profile_id: 1,
        asset_id: 1,
        username: "sample.account".into(),
        folder: "Profile".into(),
        shortcode: "FixturePost".into(),
        publication_calendar_date: Some("2026-10-25".into()),
        slide_index: 1,
        stable_key: "FixturePost:1".into(),
        source_host: None,
        source_path: None,
        source_url_sha256: None,
        response_content_type: "image/png".into(),
        observed_at: "2026-10-25T00:00:00Z".into(),
        byte_identity: identity.clone(),
        resolved_config: config.into_value(),
        storage_location_key: "archive".into(),
        archive_uuid: Uuid::new_v4(),
        accepted_client_report: report,
        analysis_policy: policy,
    };
    let metadata = VerifiedImageMetadata {
        byte_identity: identity,
        detected_mime_type: "image/png".into(),
        image_format: "PNG".into(),
        pixel_width: 2,
        pixel_height: 2,
        display_width: 2,
        display_height: 2,
        color_mode: "RGB".into(),
        bits_per_channel: Some(8),
        has_alpha: false,
        frame_count: 1,
        is_animated: false,
        exif_orientation: None,
        exif_present: false,
        exif_sha256: None,
        icc_profile_sha256: None,
        file_mtime_ns: 0,
        metadata_extractor: "fixture".into(),
        metadata_extractor_version: "1".into(),
        metadata_error: None,
        file_suffix: ".png".into(),
    };
    (
        PublicationClaim {
            scope,
            upload_id: Uuid::new_v4(),
            staging_object_key: "fixture".into(),
            prepared_result: None,
            publication: None,
            pending_archive_proof: None,
        },
        metadata,
        payload,
    )
}
struct Guard {
    published: PublishedFile,
    payload: Vec<u8>,
    checks: usize,
    fail_at: usize,
    proof_error: Error,
    events: Events,
}
impl PublicationEvidence for Guard {
    fn published(&self) -> &PublishedFile {
        &self.published
    }
    fn verify(&mut self) -> Result<()> {
        self.checks += 1;
        event(&self.events, "guard");
        if self.checks == self.fail_at {
            Err(self.proof_error.clone())
        } else {
            Ok(())
        }
    }
    fn read_payload(&mut self, _: u64) -> Result<Vec<u8>> {
        event(&self.events, "read_archive");
        Ok(self.payload.clone())
    }
    fn evidence(&self, stage: &str) -> Value {
        json!({"verification_stage":stage,"filename":self.published.filename})
    }
}
struct Storage {
    payload: Vec<u8>,
    events: Events,
    fail_at: usize,
    proof_error: Error,
    staged_read_error: Option<Error>,
    existing: bool,
    gone: bool,
}
impl Storage {
    fn guard(&self) -> Box<dyn PublicationEvidence> {
        Box::new(Guard {
            published: PublishedFile {
                filename: "photo.png".into(),
                byte_size: self.payload.len() as u64,
                mtime_ns: 0,
                adopted: self.existing,
                adoption_source: self.existing.then(|| "instagram_catalog".into()),
            },
            payload: self.payload.clone(),
            checks: 0,
            fail_at: self.fail_at,
            proof_error: self.proof_error.clone(),
            events: self.events.clone(),
        })
    }
}
impl ArchiveStorage for Storage {
    fn owner(&self) -> Result<Option<Uuid>> {
        Ok(None)
    }
    fn belongs_to(&self, _: Uuid) -> Result<()> {
        Ok(())
    }
    fn prove_writable(&self) -> Result<()> {
        Ok(())
    }
    fn confirms_absence(&self, folder: &str, name: &str, _: u64) -> bool {
        !folder.is_empty() && !name.is_empty() && self.gone
    }
    fn verify_archive(&self, _: Uuid) -> Result<()> {
        Ok(())
    }
    fn read_staged(&self, _: &str, _: u64) -> Result<StagedPayload> {
        event(&self.events, "read_staged");
        if let Some(error) = &self.staged_read_error {
            return Err(error.clone());
        }
        Ok(StagedPayload {
            payload: self.payload.clone(),
            identity: hash_bytes(&self.payload)?,
            mtime_ns: 0,
        })
    }
    fn remove_staged(&self, _: &str) -> Result<()> {
        event(&self.events, "remove_staged");
        Ok(())
    }
    fn publish(&self, _: PublicationRequest<'_>) -> Result<Box<dyn PublicationEvidence>> {
        event(&self.events, "publish");
        Ok(self.guard())
    }
    fn reopen_publication(
        &self,
        _: Uuid,
        _: &str,
        identity: &ByteIdentity,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>> {
        event(&self.events, "reopen");
        assert_eq!(*identity, hash_bytes(&self.payload).unwrap());
        let guard = self.guard();
        assert_eq!(expected, guard.published());
        Ok(guard)
    }
    fn verify_existing(
        &self,
        request: ArchiveVerificationRequest<'_>,
    ) -> Result<Option<Box<dyn PublicationEvidence>>> {
        event(&self.events, "find_archive");
        Ok((self.existing && request.folder != "missing-folder").then(|| self.guard()))
    }
}
struct Inspector {
    metadata: VerifiedImageMetadata,
    events: Events,
}
impl ImageInspector for Inspector {
    fn validate_support(&self, _: &[String]) -> Result<()> {
        Ok(())
    }
    fn inspect(
        &self,
        _: &[u8],
        _: &ByteIdentity,
        _: i64,
        _: &str,
        _: &[String],
        _: u64,
    ) -> Result<VerifiedImageMetadata> {
        event(&self.events, "inspect");
        Ok(self.metadata.clone())
    }
}
struct Catalog;
#[async_trait]
impl ArchiveCatalog for Catalog {
    async fn exact_file_candidates(&self, _: &MediaWorkScope) -> Result<Vec<ArchiveCandidate>> {
        Ok(vec![])
    }
}
struct Repository {
    events: Events,
}
#[async_trait]
impl PublicationRepository for Repository {
    async fn prepare_result(
        &self,
        _: &PublicationClaim,
        metadata: &VerifiedImageMetadata,
        outcome: &RetentionOutcome,
        _: &str,
        _: DateTime<Utc>,
        _: DateTime<Utc>,
    ) -> Result<PreparedResult> {
        event(&self.events, "prepare");
        Ok(PreparedResult {
            metadata: metadata.clone(),
            detection: outcome.detection.clone(),
            retained: outcome.retained,
            decision: outcome.decision,
            action: outcome.action.clone(),
        })
    }
    async fn record_archive_proof(&self, _: &PublicationClaim, _: &PublishedFile) -> Result<()> {
        event(&self.events, "intent");
        Ok(())
    }
    async fn forget_archive_proof(&self, _: &PublicationClaim) -> Result<()> {
        event(&self.events, "forget");
        Ok(())
    }
    async fn finalize(
        &self,
        _: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
    ) -> Result<String> {
        event(&self.events, "transaction");
        evidence.verify()?;
        event(&self.events, "commit");
        Ok("succeeded".into())
    }
    async fn compensate_integrity(&self, _: &PublicationClaim, _: &str, _: Value) -> Result<()> {
        event(&self.events, "compensate");
        Ok(())
    }
    async fn finalize_bound_jobs(&self, _: &PublicationClaim) -> Result<()> {
        event(&self.events, "finish_jobs");
        Ok(())
    }
}
#[async_trait]
impl ReceiptVerificationRepository for Repository {
    async fn record_archive_proof(
        &self,
        _: &ArchiveVerificationClaim,
        _: &PublishedFile,
    ) -> Result<()> {
        event(&self.events, "intent");
        Ok(())
    }
    async fn forget_archive_proof(&self, _: &ArchiveVerificationClaim) -> Result<()> {
        event(&self.events, "forget");
        Ok(())
    }
    async fn complete_candidate_verification(
        &self,
        _: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
    ) -> Result<ReceiptState> {
        match (metadata, evidence) {
            (None, None) => {
                event(&self.events, "request_upload");
                Ok(ReceiptState::AwaitingUpload)
            }
            (Some(_), Some(guard)) => {
                event(&self.events, "transaction");
                guard.verify()?;
                event(&self.events, "commit");
                Ok(ReceiptState::Retained)
            }
            _ => panic!("Metadata and live archive evidence must be supplied together"),
        }
    }
    async fn compensate_integrity(
        &self,
        _: &ArchiveVerificationClaim,
        _: &str,
        _: Value,
    ) -> Result<()> {
        event(&self.events, "compensate");
        Ok(())
    }
    async fn finalize_bound_jobs(&self, _: &ArchiveVerificationClaim) -> Result<()> {
        event(&self.events, "finish_jobs");
        Ok(())
    }
}
fn dependencies(
    metadata: VerifiedImageMetadata,
    payload: Vec<u8>,
    fail_at: usize,
    existing: bool,
) -> (Events, Arc<Repository>, Arc<Storage>, Arc<Inspector>) {
    let events = Arc::new(Mutex::new(vec![]));
    let repo = Arc::new(Repository {
        events: events.clone(),
    });
    let storage = Arc::new(Storage {
        payload,
        events: events.clone(),
        fail_at,
        proof_error: integrity(),
        staged_read_error: None,
        existing,
        gone: false,
    });
    let inspector = Arc::new(Inspector {
        metadata,
        events: events.clone(),
    });
    (events, repo, storage, inspector)
}
#[tokio::test]
async fn publication_completes_jobs_only_after_both_live_checks_and_then_cleans_staging() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, false);
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    assert_eq!(workflow.process(&claim).await.unwrap(), "succeeded");
    assert_eq!(
        *events.lock().unwrap(),
        [
            "read_staged",
            "inspect",
            "prepare",
            "publish",
            "intent",
            "guard",
            "transaction",
            "guard",
            "commit",
            "finish_jobs",
            "remove_staged"
        ]
    );
}
#[tokio::test]
async fn post_intent_live_failure_keeps_the_receipt_from_settling() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, 1, false);
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    assert_eq!(workflow.process(&claim).await.unwrap(), "quarantined");
    let events = events.lock().unwrap();
    assert!(events.ends_with(&["guard", "compensate"]));
    assert!(
        !events
            .iter()
            .any(|v| ["commit", "finish_jobs", "remove_staged"].contains(v))
    );
}
#[tokio::test]
async fn precommit_live_failure_rolls_back_terminal_settlement() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, 2, false);
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    assert_eq!(workflow.process(&claim).await.unwrap(), "quarantined");
    let events = events.lock().unwrap();
    assert!(events.ends_with(&["transaction", "guard", "compensate"]));
    assert!(
        !events
            .iter()
            .any(|v| ["commit", "finish_jobs", "remove_staged"].contains(v))
    );
}
#[tokio::test]
async fn a_file_that_went_away_is_no_damaged_one() {
    for (gone, last) in [(false, "compensate"), (true, "forget")] {
        for fail_at in [1, 2] {
            let (claim, metadata, payload) = fixture();
            let (events, repo, mut storage, inspector) =
                dependencies(metadata, payload, fail_at, true);
            Arc::get_mut(&mut storage).unwrap().gone = gone;
            let claim = ArchiveVerificationClaim {
                alternative_folders: vec![],
                scope: claim.scope,
                pending_archive_proof: None,
            };
            let workflow =
                ArchiveVerifier::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
            let state = workflow.process(&claim).await;
            if gone {
                assert_eq!(state.unwrap_err().kind, ErrorKind::Unavailable);
            } else {
                assert_eq!(state.unwrap(), ReceiptState::Quarantined);
            }
            assert_eq!(events.lock().unwrap().last(), Some(&last));
        }
    }
}
#[tokio::test]
async fn candidate_miss_requests_bytes_without_fabricating_verified_metadata() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, false);
    let workflow =
        ArchiveVerifier::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    assert_eq!(
        workflow
            .process(&ArchiveVerificationClaim {
                alternative_folders: vec![],
                scope: claim.scope,
                pending_archive_proof: None
            })
            .await
            .unwrap(),
        ReceiptState::AwaitingUpload
    );
    assert_eq!(*events.lock().unwrap(), ["find_archive", "request_upload"]);
}
#[tokio::test]
async fn archive_candidate_gets_independent_decode_and_both_live_checks_before_job_completion() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, true);
    let workflow =
        ArchiveVerifier::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    assert_eq!(
        workflow
            .process(&ArchiveVerificationClaim {
                alternative_folders: vec![],
                scope: claim.scope,
                pending_archive_proof: None
            })
            .await
            .unwrap(),
        ReceiptState::Retained
    );
    assert_eq!(
        *events.lock().unwrap(),
        [
            "find_archive",
            "read_archive",
            "inspect",
            "intent",
            "guard",
            "transaction",
            "guard",
            "commit",
            "finish_jobs"
        ]
    );
}

#[tokio::test]
async fn recovered_publication_reopens_the_exact_archive_without_staging_or_republication() {
    let (mut claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, false);
    claim.pending_archive_proof = Some(storage.guard().published().clone());
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);

    assert_eq!(workflow.process(&claim).await.unwrap(), "succeeded");
    assert_eq!(
        *events.lock().unwrap(),
        [
            "reopen",
            "intent",
            "guard",
            "transaction",
            "guard",
            "commit",
            "finish_jobs",
            "remove_staged",
        ]
    );
}

#[tokio::test]
async fn recovered_adoption_reopens_the_exact_archive_without_catalog_search_or_upload() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, true);
    let claim = ArchiveVerificationClaim {
        alternative_folders: vec![],
        scope: claim.scope,
        pending_archive_proof: Some(storage.guard().published().clone()),
    };
    let workflow =
        ArchiveVerifier::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);

    assert_eq!(
        workflow.process(&claim).await.unwrap(),
        ReceiptState::Retained
    );
    assert_eq!(
        *events.lock().unwrap(),
        [
            "reopen",
            "read_archive",
            "inspect",
            "intent",
            "guard",
            "transaction",
            "guard",
            "commit",
            "finish_jobs",
        ]
    );
}

#[tokio::test]
async fn unavailable_archive_proof_is_retryable_without_quarantine_or_settlement() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, mut storage, inspector) = dependencies(metadata, payload, 1, false);
    Arc::get_mut(&mut storage).unwrap().proof_error =
        Error::unavailable("Fixture mount is unavailable.");
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);

    assert_eq!(
        workflow.process(&claim).await.unwrap_err().kind,
        ErrorKind::Unavailable
    );
    assert_eq!(
        *events.lock().unwrap(),
        [
            "read_staged",
            "inspect",
            "prepare",
            "publish",
            "intent",
            "guard"
        ]
    );
}

#[tokio::test]
async fn staged_read_failure_cannot_quarantine_archive_history() {
    let (claim, metadata, payload) = fixture();
    let (events, repo, mut storage, inspector) = dependencies(metadata, payload, usize::MAX, false);
    Arc::get_mut(&mut storage).unwrap().staged_read_error = Some(integrity());
    let workflow =
        PublicationService::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);

    assert_eq!(workflow.process(&claim).await.unwrap_err(), integrity());
    assert_eq!(*events.lock().unwrap(), ["read_staged"]);
}

#[tokio::test]
async fn missing_profile_folder_reuses_next_verified_copy_without_repinning_job() {
    let (mut original, metadata, payload) = fixture();
    original.scope.folder = "missing-folder".into();
    let (events, repo, storage, inspector) = dependencies(metadata, payload, usize::MAX, true);
    let workflow =
        ArchiveVerifier::new(repo, Arc::new(Catalog), storage, inspector, MAX_IMAGE_BYTES);
    let claim = ArchiveVerificationClaim {
        scope: original.scope,
        alternative_folders: vec!["기존-原本".into()],
        pending_archive_proof: None,
    };
    assert_eq!(
        workflow.process(&claim).await.unwrap(),
        ReceiptState::Retained
    );
    assert_eq!(claim.scope.folder, "missing-folder");
    let events = events.lock().unwrap();
    assert_eq!(&events[..2], &["find_archive", "find_archive"]);
    assert!(events.contains(&"commit"));
    assert!(!events.contains(&"request_upload"));
}
