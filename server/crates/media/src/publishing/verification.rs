//! Looks for the file of a photo that the archive should have already, and proves what it finds.
use crate::publishing::archive::{Archive, DAMAGED, blocking, integrity, prove, read_payload};
use muselens_core::{
    Error, Result,
    photos::media::{
        ArchiveCatalog, ArchiveStorage, ArchiveVerificationClaim, ArchiveView, ImageInspector,
        KnownPlace, PublishedFile, ReceiptState, ReceiptVerificationRepository, retention_decision,
        verified_outcome, verify_report,
    },
};
use std::{collections::BTreeMap, sync::Arc};

pub struct ArchiveVerifier {
    repository: Arc<dyn ReceiptVerificationRepository>,
    archive: Archive,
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
            archive: Archive {
                candidates,
                storage,
                inspector,
                maximum_upload_bytes,
            },
        }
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
        let storage = self.archive.storage.clone();
        // What cannot be read is neither here nor there.
        (view.absent, view.present) =
            blocking("Archive verifier stopped unexpectedly.", move || {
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
            .await?;
        if found.is_some() {
            let mut names = BTreeMap::new();
            let folders = view.present.iter().map(|place| &place.folder);
            for folder in std::iter::once(folder).chain(folders) {
                if !names.contains_key(folder) {
                    names.insert(folder.clone(), self.archive.folder_names(folder).await?);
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
        let forget = self.repository.forget_archive_proof(claim);
        self.archive
            .unless_gone(&claim.scope, &evidence, forget)
            .await?;
        self.repository
            .compensate_integrity(claim, DAMAGED, evidence)
            .await
    }
    pub async fn process(&self, claim: &ArchiveVerificationClaim) -> Result<ReceiptState> {
        let scope = &claim.scope;
        let (types, maximum) = self.archive.upload_policy(scope)?;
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
            Some(expected) => self.archive.reopen(scope, expected).await.map(Some),
            None => {
                let mut result = self.archive.find_file(scope).await;
                for folder in &claim.alternative_folders {
                    if !matches!(result, Ok(None)) {
                        break;
                    }
                    selected.scope.folder.clone_from(folder);
                    result = self.archive.find_file(&selected.scope).await;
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
        let (guard, payload) = read_payload(guard, maximum).await?;
        let payload = match payload {
            Ok(payload) => payload,
            Err(error) if integrity(&error) => {
                self.quarantine(claim, read_evidence).await?;
                return Ok(ReceiptState::Quarantined);
            }
            Err(error) => return Err(error),
        };
        let (payload, metadata) = self
            .archive
            .inspect(payload, scope, guard.published().mtime_ns, types)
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
        view.similarity = self.archive.similarity(payload).await?.1;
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
