//! Archive workflows depend on explicit ports and retain live evidence through commit.
use crate::publishing::steps::Steps;
use chrono::Utc;
use muselens_core::{
    Error, Result,
    photos::media::{
        ArchiveCatalog, ArchiveStorage, ArchiveVerificationClaim, ArchiveVerificationRequest,
        ArchiveView, ImageInspector, KnownPlace, MediaWorkScope, PublicationClaim,
        PublicationEvidence, PublicationRepository, PublicationRequest, PublishedFile,
        ReceiptState, ReceiptVerificationRepository, SimilarityHashes, VerifiedImageMetadata,
        retention_decision, verified_outcome, verify_report,
    },
    setup::configuration::validate_configuration_document,
};
use std::{collections::BTreeMap, sync::Arc};

fn upload_policy(scope: &MediaWorkScope, server_maximum: u64) -> Result<(Vec<String>, u64)> {
    validate_configuration_document(&scope.resolved_config)?;
    let upload = &scope.resolved_config["upload"];
    let types = serde_json::from_value::<Vec<String>>(upload["accepted_content_types"].clone())
        .map_err(|_| Error::conflict("Stored image MIME policy is invalid."))?;
    let maximum = upload["max_bytes"]
        .as_u64()
        .ok_or_else(|| Error::conflict("Stored image byte bound is invalid."))?
        .min(server_maximum);
    Ok((types, maximum))
}
/// How a receipt names a file that failed its check.
const DAMAGED: &str = "PublicationIntegrityError";

fn integrity(error: &Error) -> bool {
    error.code == "publication_integrity"
}
async fn inspect(
    inspector: Arc<dyn ImageInspector>,
    payload: Vec<u8>,
    scope: &MediaWorkScope,
    mtime: i64,
    types: Vec<String>,
) -> Result<(Vec<u8>, VerifiedImageMetadata)> {
    let identity = scope.byte_identity.clone();
    let declared = scope.response_content_type.clone();
    let pixels = scope.analysis_policy.max_decode_pixels();
    tokio::task::spawn_blocking(move || {
        let metadata = inspector.inspect(&payload, &identity, mtime, &declared, &types, pixels)?;
        Ok((payload, metadata))
    })
    .await
    .map_err(|_| Error::unavailable("Image inspection worker stopped unexpectedly."))?
}
/// Whether the file that failed its check is certainly not there. Somebody moved or deleted it
/// since, or the NAS lost it with its power.
async fn went_away(
    storage: &Arc<dyn ArchiveStorage>,
    scope: &MediaWorkScope,
    evidence: &serde_json::Value,
) -> bool {
    let Some(name) = evidence["filename"].as_str().map(str::to_owned) else {
        return false;
    };
    let (storage, folder) = (storage.clone(), scope.folder.clone());
    let size = scope.byte_identity.byte_size;
    tokio::task::spawn_blocking(move || storage.confirms_absence(&folder, &name, size))
        .await
        .unwrap_or(false)
}
fn begins_again() -> Error {
    Error::unavailable("The file went away before it was recorded. The photo is looked for again.")
}
async fn similarity(
    inspector: Arc<dyn ImageInspector>,
    payload: Vec<u8>,
) -> Result<(Vec<u8>, Option<SimilarityHashes>)> {
    tokio::task::spawn_blocking(move || {
        let hashes = inspector.similarity(&payload);
        (payload, hashes)
    })
    .await
    .map_err(|_| Error::unavailable("Image inspection worker stopped unexpectedly."))
}
async fn folder_names(storage: &Arc<dyn ArchiveStorage>, folder: &str) -> Result<Vec<String>> {
    let (storage, folder) = (storage.clone(), folder.to_owned());
    tokio::task::spawn_blocking(move || storage.folder_names(&folder))
        .await
        .map_err(|_| Error::unavailable("Archive folder reader stopped unexpectedly."))?
}
async fn prove(
    mut guard: Box<dyn PublicationEvidence>,
) -> Result<(Box<dyn PublicationEvidence>, Result<()>)> {
    tokio::task::spawn_blocking(move || {
        let proof = guard.verify();
        (guard, proof)
    })
    .await
    .map_err(|_| Error::unavailable("Archive evidence worker stopped unexpectedly."))
}

async fn reopen(
    storage: Arc<dyn ArchiveStorage>,
    scope: &MediaWorkScope,
    expected: &PublishedFile,
) -> Result<Box<dyn PublicationEvidence>> {
    let archive_uuid = scope.archive_uuid;
    let folder = scope.folder.clone();
    let identity = scope.byte_identity.clone();
    let expected = expected.clone();
    tokio::task::spawn_blocking(move || {
        storage.reopen_publication(archive_uuid, &folder, &identity, &expected)
    })
    .await
    .map_err(|_| Error::unavailable("Archive proof recovery stopped unexpectedly."))?
}

async fn find_file(
    candidates: &Arc<dyn ArchiveCatalog>,
    storage: &Arc<dyn ArchiveStorage>,
    scope: &MediaWorkScope,
) -> Result<Option<Box<dyn PublicationEvidence>>> {
    let candidates = candidates.exact_file_candidates(scope).await?;
    let storage = storage.clone();
    let folder = scope.folder.clone();
    let identity = scope.byte_identity.clone();
    let archive_uuid = scope.archive_uuid;
    tokio::task::spawn_blocking(move || {
        storage.verify_existing(ArchiveVerificationRequest {
            archive_uuid,
            folder: &folder,
            identity: &identity,
            candidates: &candidates,
        })
    })
    .await
    .map_err(|_| Error::unavailable("Archive verifier stopped unexpectedly."))?
}

pub struct PublicationService {
    repository: Arc<dyn PublicationRepository>,
    candidates: Arc<dyn ArchiveCatalog>,
    storage: Arc<dyn ArchiveStorage>,
    inspector: Arc<dyn ImageInspector>,
    maximum_upload_bytes: u64,
}
impl PublicationService {
    pub fn new(
        repository: Arc<dyn PublicationRepository>,
        candidates: Arc<dyn ArchiveCatalog>,
        storage: Arc<dyn ArchiveStorage>,
        inspector: Arc<dyn ImageInspector>,
        maximum_upload_bytes: u64,
    ) -> Self {
        Self {
            repository,
            candidates,
            storage,
            inspector,
            maximum_upload_bytes,
        }
    }
    async fn prepare_publication(
        &self,
        claim: &PublicationClaim,
        steps: &mut Steps,
    ) -> Result<(Vec<u8>, String)> {
        let scope = &claim.scope;
        let (types, maximum) = upload_policy(scope, self.maximum_upload_bytes)?;
        let storage = self.storage.clone();
        let key = claim.staging_object_key.clone();
        let staged = tokio::task::spawn_blocking(move || storage.read_staged(&key, maximum))
            .await
            .map_err(|_| Error::unavailable("Staging reader stopped unexpectedly."))??;
        if staged.identity != scope.byte_identity {
            return Err(Error::conflict(
                "Staged bytes do not match the committed upload identity.",
            ));
        }
        steps.done("staged");
        let started = Utc::now();
        let (payload, metadata) = inspect(
            self.inspector.clone(),
            staged.payload,
            scope,
            staged.mtime_ns,
            types,
        )
        .await?;
        steps.done("inspect");
        let outcome = verified_outcome(
            &scope.accepted_client_report,
            &scope.analysis_policy,
            &metadata,
        )?;
        if !outcome.retained {
            return Err(Error::conflict(
                "Filtered receipts cannot create publication work.",
            ));
        }
        let filename = if let Some(prepared) = &claim.prepared_result {
            if !prepared.retained
                || prepared.decision != outcome.decision
                || prepared.action != outcome.action
                || prepared.detection["report_sha256"].as_str()
                    != Some(scope.accepted_client_report.sha256()?.as_str())
            {
                return Err(Error::conflict(
                    "Prepared publication contradicts accepted analysis.",
                ));
            }
            claim
                .publication
                .as_ref()
                .map(|value| value.filename.clone())
                .ok_or_else(|| Error::conflict("Prepared publication has no filename."))?
        } else {
            let existing = self.existing_name(scope).await?;
            steps.done("look");
            let filename = match existing {
                (_, Some(name)) => name,
                (names, None) => {
                    self.repository
                        .destination(claim, &metadata.file_suffix, &names)
                        .await?
                }
            };
            steps.done("name");
            self.repository
                .prepare_result(claim, &metadata, &outcome, &filename, started, Utc::now())
                .await?;
            steps.done("reserve");
            filename
        };
        Ok((payload, filename))
    }

    /// The names in the folder of the profile, and the one that has these bytes already.
    async fn existing_name(&self, scope: &MediaWorkScope) -> Result<(Vec<String>, Option<String>)> {
        let names = folder_names(&self.storage, &scope.folder).await?;
        if names.is_empty() {
            return Ok((names, None));
        }
        let found = find_file(&self.candidates, &self.storage, scope).await;
        let name = match found {
            Ok(found) => found.map(|guard| guard.published().filename.clone()),
            // Nothing is reserved yet, and nothing was changed.
            Err(error) if integrity(&error) => {
                return Err(Error::unavailable(
                    "The archive changed while it was read. The check is repeated.",
                ));
            }
            Err(error) => return Err(error),
        };
        Ok((names, name))
    }

    /// The file is not what was written or found. Its evidence is kept, and nothing counts as saved.
    /// Nothing was recorded of one that went away, so its task begins again.
    async fn quarantine(
        &self,
        claim: &PublicationClaim,
        evidence: serde_json::Value,
    ) -> Result<()> {
        if went_away(&self.storage, &claim.scope, &evidence).await {
            self.repository.forget_archive_proof(claim).await?;
            return Err(begins_again());
        }
        self.repository
            .compensate_integrity(claim, DAMAGED, evidence)
            .await
    }

    pub async fn process(&self, claim: &PublicationClaim) -> Result<String> {
        let mut steps = Steps::start();
        let result = self.store(claim, &mut steps).await;
        let state = result
            .as_ref()
            .map_or_else(|error| error.code.as_str(), String::as_str);
        tracing::info!(event="photo_steps",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="publication",state,duration_ms=steps.total_ms(),steps=%steps,"Steps of storing a photo");
        result
    }
    async fn store(&self, claim: &PublicationClaim, steps: &mut Steps) -> Result<String> {
        let scope = &claim.scope;
        let mut view = ArchiveView::default();
        let (filename, publication) = if let Some(expected) = &claim.pending_archive_proof {
            (
                expected.filename.clone(),
                reopen(self.storage.clone(), scope, expected).await,
            )
        } else {
            let (payload, filename) = self.prepare_publication(claim, steps).await?;
            let (payload, hashes) = similarity(self.inspector.clone(), payload).await?;
            view.similarity = hashes;
            steps.done("similarity");
            let candidates = self.candidates.exact_file_candidates(scope).await?;
            steps.done("candidates");
            let storage = self.storage.clone();
            let folder = scope.folder.clone();
            let archive_uuid = scope.archive_uuid;
            let identity = scope.byte_identity.clone();
            let requested_filename = filename.clone();
            let publication = tokio::task::spawn_blocking(move || {
                storage.publish(PublicationRequest {
                    archive_uuid,
                    folder: &folder,
                    filename: &requested_filename,
                    payload: &payload,
                    identity: &identity,
                    candidates: &candidates,
                })
            })
            .await
            .map_err(|_| Error::unavailable("Archive publisher stopped unexpectedly."))?;
            (filename, publication)
        };
        let guard = match publication {
            Ok(guard) => guard,
            Err(error) if integrity(&error) => {
                self.quarantine(
                    claim,
                    serde_json::json!({
                        "verification_stage": "guard_open",
                        "folder": scope.folder,
                        "filename": filename,
                        "byte_size": scope.byte_identity.byte_size,
                        "sha256": scope.byte_identity.sha256,
                        "sha512": scope.byte_identity.sha512,
                        "blake3": scope.byte_identity.blake3,
                    }),
                )
                .await?;
                return Ok("quarantined".into());
            }
            Err(error) => return Err(error),
        };
        steps.done("write");
        self.repository
            .record_archive_proof(claim, guard.published())
            .await?;
        steps.done("record");
        let (mut guard, proof) = prove(guard).await?;
        steps.done("prove");
        if let Err(error) = proof {
            if !integrity(&error) {
                return Err(error);
            }
            self.quarantine(claim, guard.evidence("post_intent"))
                .await?;
            return Ok("quarantined".into());
        }
        if claim.pending_archive_proof.is_some() && self.inspector.finds_similarity() {
            // Continued after an interruption. A damaged file is refused by the last proof.
            let (_, maximum) = upload_policy(scope, self.maximum_upload_bytes)?;
            let (same, payload) = tokio::task::spawn_blocking(move || {
                let mut guard = guard;
                let payload = guard.read_payload(maximum);
                (guard, payload)
            })
            .await
            .map_err(|_| Error::unavailable("Archive reader stopped unexpectedly."))?;
            guard = same;
            match payload {
                Ok(payload) => {
                    view.similarity = similarity(self.inspector.clone(), payload).await?.1;
                }
                Err(error) if integrity(&error) => (),
                Err(error) => return Err(error),
            }
        }
        if guard.published().adopted {
            let names = folder_names(&self.storage, &scope.folder).await?;
            view.names.insert(scope.folder.clone(), names);
        }
        let state = match self
            .repository
            .finalize_seen(claim, guard.as_mut(), &view)
            .await
        {
            Ok(state) => state,
            Err(error) if integrity(&error) => {
                self.quarantine(claim, guard.evidence("precommit")).await?;
                return Ok("quarantined".into());
            }
            Err(error) => return Err(error),
        };
        steps.done("commit");
        self.repository.finalize_bound_jobs(claim).await?;
        steps.done("jobs");
        drop(guard);
        let storage = self.storage.clone();
        let key = claim.staging_object_key.clone();
        match tokio::task::spawn_blocking(move || storage.remove_staged(&key)).await {
            Ok(Ok(())) => (),
            _ => {
                tracing::warn!(event="staged_file_left",task_id=%scope.task_id,trace_id=%scope.job_id,stage="staging_cleanup","Committed publication retained; staged-file cleanup failed")
            }
        }
        steps.done("tidy");
        Ok(state)
    }
}

pub struct ArchiveVerifier {
    repository: Arc<dyn ReceiptVerificationRepository>,
    candidates: Arc<dyn ArchiveCatalog>,
    storage: Arc<dyn ArchiveStorage>,
    inspector: Arc<dyn ImageInspector>,
    maximum_upload_bytes: u64,
}
impl ArchiveVerifier {
    pub fn new(
        repository: Arc<dyn ReceiptVerificationRepository>,
        candidates: Arc<dyn ArchiveCatalog>,
        storage: Arc<dyn ArchiveStorage>,
        inspector: Arc<dyn ImageInspector>,
        maximum_upload_bytes: u64,
    ) -> Self {
        Self {
            repository,
            candidates,
            storage,
            inspector,
            maximum_upload_bytes,
        }
    }
    async fn find_candidate(
        &self,
        scope: &MediaWorkScope,
    ) -> Result<Option<Box<dyn PublicationEvidence>>> {
        find_file(&self.candidates, &self.storage, scope).await
    }
    /// Which recorded places have lost their file, and the names around the others.
    async fn view(
        &self,
        claim: &ArchiveVerificationClaim,
        found: Option<&PublishedFile>,
    ) -> Result<ArchiveView> {
        let mut places = self.repository.known_places(claim).await?;
        let (folder, size) = (&claim.scope.folder, claim.scope.byte_identity.byte_size);
        let is_found = |place: &KnownPlace| {
            found.is_some_and(|file| place.folder == *folder && place.name == file.filename)
        };
        let mut view = ArchiveView::default();
        let others: Vec<KnownPlace> = places.extract_if(.., |place| !is_found(place)).collect();
        let storage = self.storage.clone();
        // What cannot be read is neither here nor there.
        (view.absent, view.present) = tokio::task::spawn_blocking(move || {
            let (mut absent, mut present) = (Vec::new(), Vec::new());
            for place in others {
                match storage.sees(&place.folder, &place.name, size) {
                    Some(true) => present.push(place),
                    Some(false) => absent.push(place),
                    None => (),
                }
            }
            (absent, present)
        })
        .await
        .map_err(|_| Error::unavailable("Archive verifier stopped unexpectedly."))?;
        if found.is_some() {
            let mut names = BTreeMap::new();
            let folders = view.present.iter().map(|place| &place.folder);
            for folder in std::iter::once(folder).chain(folders) {
                if !names.contains_key(folder) {
                    names.insert(folder.clone(), folder_names(&self.storage, folder).await?);
                }
            }
            view.names = names;
        }
        Ok(view)
    }
    /// The file is not what was written or found. Its evidence is kept, and nothing counts as saved.
    /// Nothing was recorded of one that went away, so its task begins again.
    async fn quarantine(
        &self,
        claim: &ArchiveVerificationClaim,
        evidence: serde_json::Value,
    ) -> Result<()> {
        if went_away(&self.storage, &claim.scope, &evidence).await {
            self.repository.forget_archive_proof(claim).await?;
            return Err(begins_again());
        }
        self.repository
            .compensate_integrity(claim, DAMAGED, evidence)
            .await
    }
    pub async fn process(&self, claim: &ArchiveVerificationClaim) -> Result<ReceiptState> {
        let scope = &claim.scope;
        let (types, maximum) = upload_policy(scope, self.maximum_upload_bytes)?;
        verify_report(
            &scope.accepted_client_report,
            &scope.analysis_policy,
            &scope.byte_identity,
        )?;
        if !retention_decision(
            &scope.accepted_client_report.analysis,
            &scope.analysis_policy,
        )?
        .0
        {
            return Err(Error::conflict(
                "Filtered receipts cannot verify an archive file.",
            ));
        }
        let mut selected = claim.clone();
        let found = match &claim.pending_archive_proof {
            Some(expected) => reopen(self.storage.clone(), scope, expected)
                .await
                .map(Some),
            None => {
                let mut result = self.find_candidate(scope).await;
                for folder in &claim.alternative_folders {
                    if !matches!(result, Ok(None)) {
                        break;
                    }
                    selected.scope.folder.clone_from(folder);
                    result = self.find_candidate(&selected.scope).await;
                }
                result
            }
        };
        let claim = &selected;
        let scope = &claim.scope;
        let guard = match found {
            Ok(Some(guard)) => guard,
            Ok(None) => {
                let view = self.view(claim, None).await?;
                return self.repository.settle(claim, None, None, &view).await;
            }
            // Nothing was found and nothing was recorded yet.
            Err(error) if integrity(&error) && claim.pending_archive_proof.is_none() => {
                return Err(Error::unavailable(
                    "The archive changed while it was read. The check is repeated.",
                ));
            }
            Err(error) if integrity(&error) => {
                let filename = claim
                    .pending_archive_proof
                    .as_ref()
                    .map(|file| &file.filename);
                self.quarantine(
                    claim,
                    serde_json::json!({"verification_stage":"guard_open","folder":scope.folder,"filename":filename}),
                )
                .await?;
                return Ok(ReceiptState::Quarantined);
            }
            Err(error) => return Err(error),
        };
        let read_evidence = guard.evidence("read");
        let (guard, payload) = tokio::task::spawn_blocking(move || {
            let mut guard = guard;
            let payload = guard.read_payload(maximum);
            (guard, payload)
        })
        .await
        .map_err(|_| Error::unavailable("Archive reader stopped unexpectedly."))?;
        let payload = match payload {
            Ok(payload) => payload,
            Err(error) if integrity(&error) => {
                self.quarantine(claim, read_evidence).await?;
                return Ok(ReceiptState::Quarantined);
            }
            Err(error) => return Err(error),
        };
        let (payload, metadata) = inspect(
            self.inspector.clone(),
            payload,
            scope,
            guard.published().mtime_ns,
            types,
        )
        .await?;
        if !verified_outcome(
            &scope.accepted_client_report,
            &scope.analysis_policy,
            &metadata,
        )?
        .retained
        {
            return Err(Error::conflict(
                "Filtered receipts cannot adopt an archive file.",
            ));
        }
        self.repository
            .record_archive_proof(claim, guard.published())
            .await?;
        let (mut guard, proof) = prove(guard).await?;
        if let Err(error) = proof {
            if !integrity(&error) {
                return Err(error);
            }
            self.quarantine(claim, guard.evidence("post_intent"))
                .await?;
            return Ok(ReceiptState::Quarantined);
        }
        let mut view = self.view(claim, Some(guard.published())).await?;
        view.similarity = similarity(self.inspector.clone(), payload).await?.1;
        let state = match self
            .repository
            .settle(claim, Some(&metadata), Some(guard.as_mut()), &view)
            .await
        {
            Ok(state) => state,
            Err(error) if integrity(&error) => {
                self.quarantine(claim, guard.evidence("precommit")).await?;
                return Ok(ReceiptState::Quarantined);
            }
            Err(error) => return Err(error),
        };
        self.repository.finalize_bound_jobs(claim).await?;
        Ok(state)
    }
}
