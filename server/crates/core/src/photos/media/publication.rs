//! The work of putting a photo into the archive, and what the storage and the database do for it.
use super::*;

/// Context pinned to one fenced worker attempt. Secret lease material has no Debug implementation.
#[derive(Clone)]
pub struct MediaWorkScope {
    pub task_id: Uuid,
    pub receipt_id: Uuid,
    pub job_id: Uuid,
    pub worker_id: Uuid,
    pub fence_generation: i64,
    pub lease_token: String,
    pub profile_id: i64,
    pub asset_id: i64,
    pub username: String,
    pub folder: String,
    pub shortcode: String,
    pub publication_calendar_date: Option<String>,
    pub slide_index: i32,
    pub stable_key: String,
    pub source_host: Option<String>,
    pub source_path: Option<String>,
    pub source_url_sha256: Option<String>,
    pub response_content_type: String,
    pub observed_at: String,
    pub byte_identity: ByteIdentity,
    pub resolved_config: Value,
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub accepted_client_report: ProcessingReport,
    pub analysis_policy: AnalysisPolicy,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreparedResult {
    pub metadata: VerifiedImageMetadata,
    pub detection: Value,
    pub retained: bool,
    pub decision: AnalysisDecision,
    pub action: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPublication {
    pub filename: String,
    pub state: String,
}
#[derive(Clone)]
pub struct PublicationClaim {
    pub scope: MediaWorkScope,
    pub upload_id: Uuid,
    pub staging_object_key: String,
    pub prepared_result: Option<PreparedResult>,
    pub publication: Option<PreparedPublication>,
    pub pending_archive_proof: Option<PublishedFile>,
}
#[derive(Clone)]
pub struct ArchiveVerificationClaim {
    /// Verified-root catalog hints only. A pending proof always overrides discovery.
    pub alternative_folders: Vec<String>,
    pub scope: MediaWorkScope,
    pub pending_archive_proof: Option<PublishedFile>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCandidate {
    pub filename: String,
    pub source: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedFile {
    pub filename: String,
    pub byte_size: u64,
    pub mtime_ns: i64,
    pub adopted: bool,
    pub adoption_source: Option<String>,
}
#[derive(Debug, Clone)]
pub struct StagedPayload {
    pub payload: Vec<u8>,
    pub identity: ByteIdentity,
    pub mtime_ns: i64,
}
pub struct PublicationRequest<'a> {
    pub archive_uuid: Uuid,
    pub folder: &'a str,
    pub filename: &'a str,
    pub payload: &'a [u8],
    pub identity: &'a ByteIdentity,
    pub candidates: &'a [ArchiveCandidate],
}
pub struct ArchiveVerificationRequest<'a> {
    pub archive_uuid: Uuid,
    pub folder: &'a str,
    pub identity: &'a ByteIdentity,
    pub candidates: &'a [ArchiveCandidate],
}
/// A live owned-descriptor proof, held through the fenced terminal settlement.
pub trait PublicationEvidence: Send {
    fn published(&self) -> &PublishedFile;
    fn verify(&mut self) -> Result<()>;
    fn read_payload(&mut self, maximum_bytes: u64) -> Result<Vec<u8>>;
    fn evidence(&self, verification_stage: &str) -> Value;
}
/// A recorded place of the collected bytes that has not ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPlace {
    pub id: i64,
    /// Empty for a photo that lies in the archive itself.
    pub folder: String,
    pub name: String,
}
/// Hashes that say only how similar two photos look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimilarityHashes {
    pub profile: String,
    pub phash: u64,
    pub dhash: u64,
    pub ahash: u64,
}
/// What the worker saw on the NAS just before it settles a slide.
#[derive(Debug, Clone, Default)]
pub struct ArchiveView {
    /// Recorded places whose file is certainly not there now.
    pub absent: Vec<KnownPlace>,
    /// The names in the folders where the photo can get another name.
    pub names: std::collections::BTreeMap<String, Vec<String>>,
    /// Other recorded places with a file of the right size.
    pub present: Vec<KnownPlace>,
    /// Of the collected photo, when it could be decoded for them.
    pub similarity: Option<SimilarityHashes>,
}
pub trait ArchiveStorage: Send + Sync {
    fn verify_archive(&self, archive_uuid: Uuid) -> Result<()>;
    /// The server that stores photos here, by the life of its database. Nothing when none said so.
    fn owner(&self) -> Result<Option<Uuid>>;
    /// From now on this one does.
    fn belongs_to(&self, server: Uuid) -> Result<()>;
    /// Writes a small file and removes it. The rights alone say nothing about an archive that
    /// has just come back.
    fn prove_writable(&self) -> Result<()>;
    /// Whether more photos fit into it. A full archive can still be read and tidied up.
    fn has_room(&self) -> Result<bool> {
        Ok(true)
    }
    /// Removes what a program that ended in the middle of writing a file left behind, long
    /// after any writer can still need it. Returns how many there were.
    fn clear_unfinished(&self) -> Result<usize> {
        Ok(0)
    }
    fn read_staged(&self, object_key: &str, maximum_bytes: u64) -> Result<StagedPayload>;
    fn remove_staged(&self, object_key: &str) -> Result<()>;
    fn publish(&self, request: PublicationRequest<'_>) -> Result<Box<dyn PublicationEvidence>>;
    fn reopen_publication(
        &self,
        archive_uuid: Uuid,
        folder: &str,
        identity: &ByteIdentity,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>>;
    fn verify_existing(
        &self,
        request: ArchiveVerificationRequest<'_>,
    ) -> Result<Option<Box<dyn PublicationEvidence>>>;
    /// True only when the archive is there, the folder could be read and the name is not in
    /// it. Every other answer, also an error, says nothing about the file.
    fn confirms_absence(&self, _folder: &str, _name: &str, _byte_size: u64) -> bool {
        false
    }
    /// Whether a file of this size has the name. `None` when that is not certain.
    fn sees(&self, folder: &str, name: &str, byte_size: u64) -> Option<bool> {
        self.confirms_absence(folder, name, byte_size)
            .then_some(false)
    }
    /// Everything that the archive lists in a folder. Nothing for a missing folder.
    fn folder_names(&self, _folder: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}
pub trait ImageInspector: Send + Sync {
    fn validate_support(&self, accepted_mime_types: &[String]) -> Result<()>;
    fn inspect(
        &self,
        payload: &[u8],
        identity: &ByteIdentity,
        file_mtime_ns: i64,
        declared_mime_type: &str,
        accepted_mime_types: &[String],
        max_decode_pixels: u64,
    ) -> Result<VerifiedImageMetadata>;
    fn finds_similarity(&self) -> bool {
        false
    }
    /// Only for bytes that were inspected before.
    fn similarity(&self, _payload: &[u8]) -> Option<SimilarityHashes> {
        None
    }
}
#[async_trait::async_trait]
pub trait ArchiveCatalog: Send + Sync {
    async fn exact_file_candidates(&self, scope: &MediaWorkScope) -> Result<Vec<ArchiveCandidate>>;
}
#[async_trait::async_trait]
pub trait PublicationRepository: Send + Sync {
    async fn prepare_result(
        &self,
        claim: &PublicationClaim,
        metadata: &VerifiedImageMetadata,
        outcome: &RetentionOutcome,
        filename: &str,
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
    ) -> Result<PreparedResult>;
    async fn record_archive_proof(
        &self,
        claim: &PublicationClaim,
        published: &PublishedFile,
    ) -> Result<()>;
    /// The file of the recorded proof went away before anything was recorded as kept.
    async fn forget_archive_proof(&self, claim: &PublicationClaim) -> Result<()>;
    /// The name for the photo in the folder of the profile, where `names` are in use now.
    async fn destination(
        &self,
        claim: &PublicationClaim,
        suffix: &str,
        _names: &[String],
    ) -> Result<String> {
        build_filename(&claim.scope, suffix)
    }
    async fn finalize(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
    ) -> Result<String>;
    /// Like [`Self::finalize`]. A file that was there already can get the standard name.
    async fn finalize_seen(
        &self,
        claim: &PublicationClaim,
        evidence: &mut dyn PublicationEvidence,
        _view: &ArchiveView,
    ) -> Result<String> {
        self.finalize(claim, evidence).await
    }
    async fn compensate_integrity(
        &self,
        claim: &PublicationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()>;
    async fn finalize_bound_jobs(&self, claim: &PublicationClaim) -> Result<()>;
}
#[async_trait::async_trait]
pub trait ReceiptVerificationRepository: Send + Sync {
    async fn record_archive_proof(
        &self,
        claim: &ArchiveVerificationClaim,
        published: &PublishedFile,
    ) -> Result<()>;
    /// The file of the recorded proof went away before anything was recorded as kept.
    async fn forget_archive_proof(&self, claim: &ArchiveVerificationClaim) -> Result<()>;
    async fn complete_candidate_verification(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
    ) -> Result<ReceiptState>;
    /// The recorded places in the archive of this job where the bytes should be.
    async fn known_places(&self, _claim: &ArchiveVerificationClaim) -> Result<Vec<KnownPlace>> {
        Ok(Vec::new())
    }
    /// Like [`Self::complete_candidate_verification`], and records which known places are
    /// there. A photo that was found gets its standard name.
    async fn settle(
        &self,
        claim: &ArchiveVerificationClaim,
        metadata: Option<&VerifiedImageMetadata>,
        evidence: Option<&mut dyn PublicationEvidence>,
        _view: &ArchiveView,
    ) -> Result<ReceiptState> {
        self.complete_candidate_verification(claim, metadata, evidence)
            .await
    }
    async fn compensate_integrity(
        &self,
        claim: &ArchiveVerificationClaim,
        failure_code: &str,
        evidence: Value,
    ) -> Result<()>;
    async fn finalize_bound_jobs(&self, claim: &ArchiveVerificationClaim) -> Result<()>;
}
pub fn build_filename(scope: &MediaWorkScope, suffix: &str) -> Result<String> {
    let date = if let Some(value) = &scope.publication_calendar_date {
        chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| Error::broken("Stored publication date is invalid."))?
            .to_string()
    } else {
        DateTime::parse_from_rfc3339(&scope.observed_at)
            .map_err(|_| Error::broken("Stored observation time is invalid."))?
            .with_timezone(&Utc)
            .date_naive()
            .to_string()
    };
    let filename = format!(
        "{date}_{}_{}_{:02}{}",
        scope.username,
        scope.shortcode,
        scope.slide_index,
        suffix.to_lowercase()
    );
    crate::names::profiles::validate_new_folder_component(&filename)?;
    Ok(filename)
}
