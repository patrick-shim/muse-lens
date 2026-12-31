//! What storing a photo and looking for one do alike with the archive. All that reads or writes
//! files runs beside the requests, because the NAS may let it wait.
use muselens_core::{
    Error, Result,
    photos::media::{
        ArchiveCatalog, ArchiveStorage, ArchiveVerificationRequest, ImageInspector, MediaWorkScope,
        PublicationEvidence, PublishedFile, SimilarityHashes, VerifiedImageMetadata,
    },
    setup::configuration::validate_configuration_document,
};
use std::sync::Arc;

/// How a receipt names a file that failed its check.
pub(super) const DAMAGED: &str = "PublicationIntegrityError";

pub(super) fn integrity(error: &Error) -> bool {
    error.code == "publication_integrity"
}
/// Runs `work` on a thread that may wait. `stopped` tells of a thread that broke off.
pub(super) async fn blocking<T: Send + 'static>(
    stopped: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::unavailable(stopped))
}
pub(super) async fn prove(
    mut guard: Box<dyn PublicationEvidence>,
) -> Result<(Box<dyn PublicationEvidence>, Result<()>)> {
    blocking("Archive evidence worker stopped unexpectedly.", move || {
        let proof = guard.verify();
        (guard, proof)
    })
    .await
}
pub(super) async fn read_payload(
    mut guard: Box<dyn PublicationEvidence>,
    maximum: u64,
) -> Result<(Box<dyn PublicationEvidence>, Result<Vec<u8>>)> {
    blocking("Archive reader stopped unexpectedly.", move || {
        let payload = guard.read_payload(maximum);
        (guard, payload)
    })
    .await
}

pub(super) struct Archive {
    pub(super) candidates: Arc<dyn ArchiveCatalog>,
    pub(super) storage: Arc<dyn ArchiveStorage>,
    pub(super) inspector: Arc<dyn ImageInspector>,
    pub(super) maximum_upload_bytes: u64,
}
impl Archive {
    pub(super) fn upload_policy(&self, scope: &MediaWorkScope) -> Result<(Vec<String>, u64)> {
        validate_configuration_document(&scope.resolved_config)?;
        let upload = &scope.resolved_config["upload"];
        let types = serde_json::from_value::<Vec<String>>(upload["accepted_content_types"].clone())
            .map_err(|_| Error::conflict("Stored image MIME policy is invalid."))?;
        let maximum = upload["max_bytes"]
            .as_u64()
            .ok_or_else(|| Error::conflict("Stored image byte bound is invalid."))?
            .min(self.maximum_upload_bytes);
        Ok((types, maximum))
    }
    pub(super) async fn inspect(
        &self,
        payload: Vec<u8>,
        scope: &MediaWorkScope,
        mtime: i64,
        types: Vec<String>,
    ) -> Result<(Vec<u8>, VerifiedImageMetadata)> {
        let inspector = self.inspector.clone();
        let identity = scope.byte_identity.clone();
        let declared = scope.response_content_type.clone();
        let pixels = scope.analysis_policy.max_decode_pixels();
        blocking("Image inspection worker stopped unexpectedly.", move || {
            let metadata =
                inspector.inspect(&payload, &identity, mtime, &declared, &types, pixels)?;
            Ok((payload, metadata))
        })
        .await?
    }
    pub(super) async fn similarity(
        &self,
        payload: Vec<u8>,
    ) -> Result<(Vec<u8>, Option<SimilarityHashes>)> {
        let inspector = self.inspector.clone();
        blocking("Image inspection worker stopped unexpectedly.", move || {
            let hashes = inspector.similarity(&payload);
            (payload, hashes)
        })
        .await
    }
    pub(super) async fn folder_names(&self, folder: &str) -> Result<Vec<String>> {
        let (storage, folder) = (self.storage.clone(), folder.to_owned());
        blocking("Archive folder reader stopped unexpectedly.", move || {
            storage.folder_names(&folder)
        })
        .await?
    }
    pub(super) async fn reopen(
        &self,
        scope: &MediaWorkScope,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>> {
        let storage = self.storage.clone();
        let archive_uuid = scope.archive_uuid;
        let folder = scope.folder.clone();
        let identity = scope.byte_identity.clone();
        let expected = expected.clone();
        blocking("Archive proof recovery stopped unexpectedly.", move || {
            storage.reopen_publication(archive_uuid, &folder, &identity, &expected)
        })
        .await?
    }
    /// The file in the folder of the profile that has these bytes, if there is one.
    pub(super) async fn find_file(
        &self,
        scope: &MediaWorkScope,
    ) -> Result<Option<Box<dyn PublicationEvidence>>> {
        let candidates = self.candidates.exact_file_candidates(scope).await?;
        let storage = self.storage.clone();
        let folder = scope.folder.clone();
        let identity = scope.byte_identity.clone();
        let archive_uuid = scope.archive_uuid;
        blocking("Archive verifier stopped unexpectedly.", move || {
            storage.verify_existing(ArchiveVerificationRequest {
                archive_uuid,
                folder: &folder,
                identity: &identity,
                candidates: &candidates,
            })
        })
        .await?
    }
    /// Asked about a file that failed its check. When it is certainly not there, because somebody
    /// moved or deleted it since or the NAS lost it with its power, its proof is forgotten and the
    /// task begins again.
    pub(super) async fn unless_gone(
        &self,
        scope: &MediaWorkScope,
        evidence: &serde_json::Value,
        forget: impl Future<Output = Result<()>>,
    ) -> Result<()> {
        let Some(name) = evidence["filename"].as_str().map(str::to_owned) else {
            return Ok(());
        };
        let (storage, folder) = (self.storage.clone(), scope.folder.clone());
        let size = scope.byte_identity.byte_size;
        let looked = blocking("Archive verifier stopped unexpectedly.", move || {
            storage.confirms_absence(&folder, &name, size)
        });
        if !looked.await.unwrap_or(false) {
            return Ok(());
        }
        forget.await?;
        Err(Error::unavailable(
            "The file went away before it was recorded. The photo is looked for again.",
        ))
    }
}
