//! Storing a photo depends on explicit ports and retains live evidence through commit.
use crate::publishing::{
    archive::{Archive, DAMAGED, blocking, integrity, prove, read_payload},
    steps::Steps,
};
use chrono::Utc;
use muselens_core::{
    Error, Result,
    photos::media::{
        ArchiveCatalog, ArchiveStorage, ArchiveView, ImageInspector, MediaWorkScope,
        PublicationClaim, PublicationRepository, PublicationRequest, verified_outcome,
    },
};
use std::sync::Arc;

pub struct PublicationService {
    repository: Arc<dyn PublicationRepository>,
    archive: Archive,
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
            archive: Archive {
                candidates,
                storage,
                inspector,
                maximum_upload_bytes,
            },
        }
    }
    async fn prepare_publication(
        &self,
        claim: &PublicationClaim,
        steps: &mut Steps,
    ) -> Result<(Vec<u8>, String)> {
        let scope = &claim.scope;
        let (types, maximum) = self.archive.upload_policy(scope)?;
        let storage = self.archive.storage.clone();
        let key = claim.staging_object_key.clone();
        let staged = blocking("Staging reader stopped unexpectedly.", move || {
            storage.read_staged(&key, maximum)
        })
        .await??;
        if staged.identity != scope.byte_identity {
            return Err(Error::conflict(
                "Staged bytes do not match the committed upload identity.",
            ));
        }
        steps.done("staged");
        let started = Utc::now();
        let (payload, metadata) = self
            .archive
            .inspect(staged.payload, scope, staged.mtime_ns, types)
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
        let names = self.archive.folder_names(&scope.folder).await?;
        if names.is_empty() {
            return Ok((names, None));
        }
        let found = self.archive.find_file(scope).await;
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
        let forget = self.repository.forget_archive_proof(claim);
        self.archive
            .unless_gone(&claim.scope, &evidence, forget)
            .await?;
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
                self.archive.reopen(scope, expected).await,
            )
        } else {
            let (payload, filename) = self.prepare_publication(claim, steps).await?;
            let (payload, hashes) = self.archive.similarity(payload).await?;
            view.similarity = hashes;
            steps.done("similarity");
            let candidates = self.archive.candidates.exact_file_candidates(scope).await?;
            steps.done("candidates");
            let storage = self.archive.storage.clone();
            let folder = scope.folder.clone();
            let archive_uuid = scope.archive_uuid;
            let identity = scope.byte_identity.clone();
            let requested_filename = filename.clone();
            let publication = blocking("Archive publisher stopped unexpectedly.", move || {
                storage.publish(PublicationRequest {
                    archive_uuid,
                    folder: &folder,
                    filename: &requested_filename,
                    payload: &payload,
                    identity: &identity,
                    candidates: &candidates,
                })
            })
            .await?;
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
        if claim.pending_archive_proof.is_some() && self.archive.inspector.finds_similarity() {
            // Continued after an interruption. A damaged file is refused by the last proof.
            let (_, maximum) = self.archive.upload_policy(scope)?;
            let (same, payload) = read_payload(guard, maximum).await?;
            guard = same;
            match payload {
                Ok(payload) => {
                    view.similarity = self.archive.similarity(payload).await?.1;
                }
                Err(error) if integrity(&error) => (),
                Err(error) => return Err(error),
            }
        }
        if guard.published().adopted {
            let names = self.archive.folder_names(&scope.folder).await?;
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
        let storage = self.archive.storage.clone();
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
