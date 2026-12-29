//! Explicit worker SQL assets; each capability binds its own typed parameters.
pub(super) const REGISTRY_REGISTER_WORKER: &str =
    include_str!("../../../sql/compact/worker/registry/register_worker.sql");
pub(super) const REGISTRY_LET_GO: &str =
    include_str!("../../../sql/compact/worker/registry/let_go.sql");
pub(super) const REGISTRY_ENABLED_ARCHIVE: &str =
    include_str!("../../../sql/compact/worker/registry/enabled_archive.sql");
pub(super) const REGISTRY_LOCK_ARCHIVE: &str =
    include_str!("../../../sql/compact/worker/registry/lock_archive.sql");
pub(super) const REGISTRY_SET_ARCHIVE_HEALTHY: &str =
    include_str!("../../../sql/compact/worker/registry/set_archive_healthy.sql");
pub(super) const REGISTRY_SET_ARCHIVE_UNAVAILABLE: &str =
    include_str!("../../../sql/compact/worker/registry/set_archive_unavailable.sql");
pub(super) const SCANNER_ARCHIVE_MAPPING: &str =
    include_str!("../../../sql/compact/worker/scanner/archive_mapping.sql");
pub(super) const SCANNER_OWNED_CANDIDATES: &str =
    include_str!("../../../sql/compact/worker/scanner/owned_candidates.sql");
pub(super) const SCANNER_CANDIDATE_MAPPING: &str =
    include_str!("../../../sql/compact/worker/scanner/candidate_mapping.sql");
pub(super) const QUEUE_CLOCK_SET_BACK: &str =
    include_str!("../../../sql/compact/worker/queue/clock_set_back.sql");
pub(super) const QUEUE_RECOVER_TASKS: &str =
    include_str!("../../../sql/compact/worker/queue/recover_tasks.sql");
pub(super) const QUEUE_RESET_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/queue/reset_upload.sql");
pub(super) const QUEUE_MISSING_TASKS: &str =
    include_str!("../../../sql/compact/worker/queue/missing_tasks.sql");
pub(super) const QUEUE_ENQUEUE_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/enqueue_task.sql");
pub(super) const QUEUE_CLAIM_LOCK: &str =
    include_str!("../../../sql/compact/worker/queue/claim_lock.sql");
pub(super) const QUEUE_CLAIM_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/claim_task.sql");
pub(super) const QUEUE_EXHAUST_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/exhaust_task.sql");
pub(super) const QUEUE_ERROR_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/queue/error_upload.sql");
pub(super) const QUEUE_DEFER_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/queue/defer_receipt.sql");
pub(super) const QUEUE_NEXT_FENCE: &str =
    include_str!("../../../sql/compact/worker/queue/next_fence.sql");
pub(super) const QUEUE_LEASE_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/lease_task.sql");
pub(super) const QUEUE_UPLOAD_PHASE: &str =
    include_str!("../../../sql/compact/worker/queue/upload_phase.sql");
pub(super) const QUEUE_TOUCH_WORKER: &str =
    include_str!("../../../sql/compact/worker/queue/touch_worker.sql");
pub(super) const QUEUE_RETAINED_STAGING_KEYS: &str =
    include_str!("../../../sql/compact/worker/queue/retained_staging_keys.sql");
pub(super) const QUEUE_CLAIM_EVENT: &str =
    include_str!("../../../sql/compact/worker/queue/claim_event.sql");
pub(super) const QUEUE_LOCK_JOB: &str =
    include_str!("../../../sql/compact/worker/queue/lock_job.sql");
pub(super) const QUEUE_LOCK_ASSET: &str =
    include_str!("../../../sql/compact/worker/queue/lock_asset.sql");
pub(super) const QUEUE_LOCK_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/queue/lock_receipt.sql");
pub(super) const QUEUE_LOCK_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/lock_task.sql");
pub(super) const QUEUE_HEARTBEAT: &str =
    include_str!("../../../sql/compact/worker/queue/heartbeat.sql");
pub(super) const QUEUE_DEFER_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/defer_task.sql");
pub(super) const QUEUE_DEFER_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/queue/defer_upload.sql");
pub(super) const QUEUE_DEFER_RECEIPT_STATE: &str =
    include_str!("../../../sql/compact/worker/queue/defer_receipt_state.sql");
pub(super) const QUEUE_QUARANTINE_TASK: &str =
    include_str!("../../../sql/compact/worker/queue/quarantine_task.sql");
pub(super) const QUEUE_QUARANTINE_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/queue/quarantine_upload.sql");
pub(super) const QUEUE_QUARANTINE_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/queue/quarantine_receipt.sql");
pub(super) const QUEUE_ERROR_ASSET: &str =
    include_str!("../../../sql/compact/worker/queue/error_asset.sql");
pub(super) const PUBLICATION_PRIOR_RESULT: &str =
    include_str!("../../../sql/compact/worker/publication/prior_result.sql");
pub(super) const PUBLICATION_INSERT_RESULT: &str =
    include_str!("../../../sql/compact/worker/publication/insert_result.sql");
pub(super) const PUBLICATION_SET_UPLOAD_METADATA: &str =
    include_str!("../../../sql/compact/worker/publication/set_upload_metadata.sql");
pub(super) const PUBLICATION_RESERVE_PUBLICATION: &str =
    include_str!("../../../sql/compact/worker/publication/reserve_publication.sql");
pub(super) const PUBLICATION_LOCKED_PUBLICATION: &str =
    include_str!("../../../sql/compact/worker/publication/locked_publication.sql");
pub(super) const PUBLICATION_SET_PUBLICATION_PUBLISHING: &str =
    include_str!("../../../sql/compact/worker/publication/set_publication_publishing.sql");
pub(super) const PUBLICATION_SET_TASK_PUBLISHING: &str =
    include_str!("../../../sql/compact/worker/publication/set_task_publishing.sql");
pub(super) const PUBLICATION_PREPARED_EVENT: &str =
    include_str!("../../../sql/compact/worker/publication/prepared_event.sql");
pub(super) const PUBLICATION_LOCKED_PATH: &str =
    include_str!("../../../sql/compact/worker/publication/locked_path.sql");
pub(super) const PUBLICATION_OTHER_PATH_BINDINGS: &str =
    include_str!("../../../sql/compact/worker/publication/other_path_bindings.sql");
pub(super) const PUBLICATION_BIND_FILENAME: &str =
    include_str!("../../../sql/compact/worker/publication/bind_filename.sql");
pub(super) const PUBLICATION_PREPARED_RESULT: &str =
    include_str!("../../../sql/compact/worker/publication/prepared_result.sql");
pub(super) const PUBLICATION_RECORD_ARCHIVE_PROOF: &str =
    include_str!("../../../sql/compact/worker/publication/record_archive_proof.sql");
pub(super) const PUBLICATION_COMMIT_PUBLICATION: &str =
    include_str!("../../../sql/compact/worker/publication/commit_publication.sql");
pub(super) const PUBLICATION_FINISH_TASK: &str =
    include_str!("../../../sql/compact/worker/publication/finish_task.sql");
pub(super) const PUBLICATION_FINISH_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/publication/finish_upload.sql");
pub(super) const PUBLICATION_ADOPTED_EVENT: &str =
    include_str!("../../../sql/compact/worker/publication/adopted_event.sql");
pub(super) const PUBLICATION_COMMITTED_EVENT: &str =
    include_str!("../../../sql/compact/worker/publication/committed_event.sql");
pub(super) const PUBLICATION_LOCKED_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/publication/locked_receipt.sql");
pub(super) const PUBLICATION_RETAIN_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/publication/retain_receipt.sql");
pub(super) const PUBLICATION_COMPLETED_TASK: &str =
    include_str!("../../../sql/compact/worker/publication/completed_task.sql");
pub(super) const PUBLICATION_RECEIPT_JOBS: &str =
    include_str!("../../../sql/compact/worker/publication/receipt_jobs.sql");
pub(super) const PUBLICATION_FENCED_TASK: &str =
    include_str!("../../../sql/compact/worker/publication/fenced_task.sql");
pub(super) const PUBLICATION_PUBLICATION_BINDING: &str =
    include_str!("../../../sql/compact/worker/publication/publication_binding.sql");
pub(super) const PUBLICATION_COMMITTED_BINDINGS: &str =
    include_str!("../../../sql/compact/worker/publication/committed_bindings.sql");
pub(super) const PUBLICATION_CONFLICT_PUBLICATION: &str =
    include_str!("../../../sql/compact/worker/publication/conflict_publication.sql");
pub(super) const PUBLICATION_QUARANTINE_TASK: &str =
    include_str!("../../../sql/compact/worker/publication/quarantine_task.sql");
pub(super) const PUBLICATION_ERROR_UPLOAD: &str =
    include_str!("../../../sql/compact/worker/publication/error_upload.sql");
pub(super) const PUBLICATION_ERROR_ASSET: &str =
    include_str!("../../../sql/compact/worker/publication/error_asset.sql");
pub(super) const PUBLICATION_ERROR_ATTEMPT: &str =
    include_str!("../../../sql/compact/worker/publication/error_attempt.sql");
pub(super) const PUBLICATION_ERROR_SOURCE_PUBLICATION: &str =
    include_str!("../../../sql/compact/worker/publication/error_source_publication.sql");
pub(super) const PUBLICATION_MISSING_VERSION: &str =
    include_str!("../../../sql/compact/worker/publication/missing_version.sql");
pub(super) const PUBLICATION_MISSING_CATALOG_FILE: &str =
    include_str!("../../../sql/compact/worker/publication/missing_catalog_file.sql");
pub(super) const PUBLICATION_INTEGRITY_EVENT: &str =
    include_str!("../../../sql/compact/worker/publication/integrity_event.sql");
pub(super) const PUBLICATION_FAIL_JOB: &str =
    include_str!("../../../sql/compact/worker/publication/fail_job.sql");
pub(super) const PUBLICATION_FAIL_SCAN: &str =
    include_str!("../../../sql/compact/worker/publication/fail_scan.sql");
pub(super) const JOBS_BOUND_JOBS: &str =
    include_str!("../../../sql/compact/worker/jobs/bound_jobs.sql");
pub(super) const JOBS_SEALED_JOB: &str =
    include_str!("../../../sql/compact/worker/jobs/sealed_job.sql");
pub(super) const JOBS_PUBLICATION_COUNTS: &str =
    include_str!("../../../sql/compact/worker/jobs/publication_counts.sql");
pub(super) const JOBS_RECEIPT_COUNTS: &str =
    include_str!("../../../sql/compact/worker/jobs/receipt_counts.sql");
pub(super) const JOBS_PENDING_POSTS: &str =
    include_str!("../../../sql/compact/worker/jobs/pending_posts.sql");
pub(super) const JOBS_FAIL_JOB: &str =
    include_str!("../../../sql/compact/worker/jobs/fail_job.sql");
pub(super) const JOBS_FAIL_SCAN: &str =
    include_str!("../../../sql/compact/worker/jobs/fail_scan.sql");
pub(super) const JOBS_END_RUNS: &str =
    include_str!("../../../sql/compact/worker/jobs/end_runs.sql");
pub(super) const JOBS_COMPLETE_POSTS: &str =
    include_str!("../../../sql/compact/worker/jobs/complete_posts.sql");
pub(super) const JOBS_COMPLETE_SCAN: &str =
    include_str!("../../../sql/compact/worker/jobs/complete_scan.sql");
pub(super) const JOBS_COMMIT_FRONTIER: &str =
    include_str!("../../../sql/compact/worker/jobs/commit_frontier.sql");
pub(super) const JOBS_COMPLETE_PROFILE: &str =
    include_str!("../../../sql/compact/worker/jobs/complete_profile.sql");
pub(super) const JOBS_SUCCEED_JOB: &str =
    include_str!("../../../sql/compact/worker/jobs/succeed_job.sql");
pub(super) const JOBS_SEALED_JOBS: &str =
    include_str!("../../../sql/compact/worker/jobs/sealed_jobs.sql");
pub(super) const RECEIPTS_VERIFICATION_EVENT: &str =
    include_str!("../../../sql/compact/worker/receipts/verification_event.sql");
pub(super) const RECEIPTS_EXPIRED_RECEIPTS: &str =
    include_str!("../../../sql/compact/worker/receipts/expired_receipts.sql");
pub(super) const RECEIPTS_EXPIRED_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/expired_task.sql");
pub(super) const RECEIPTS_RECOVER_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/recover_task.sql");
pub(super) const RECEIPTS_EXHAUST_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/exhaust_receipt.sql");
pub(super) const RECEIPTS_CLAIM_LOCK: &str =
    include_str!("../../../sql/compact/worker/receipts/claim_lock.sql");
pub(super) const RECEIPTS_CLAIM_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/claim_receipt.sql");
pub(super) const RECEIPTS_LOCKED_CLAIM_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/locked_claim_task.sql");
pub(super) const RECEIPTS_EXHAUST_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/exhaust_task.sql");
pub(super) const RECEIPTS_EXHAUST_CLAIM_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/exhaust_claim_receipt.sql");
pub(super) const RECEIPTS_LEASE_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/lease_task.sql");
pub(super) const RECEIPTS_TOUCH_WORKER: &str =
    include_str!("../../../sql/compact/worker/receipts/touch_worker.sql");
pub(super) const RECEIPTS_LOCK_JOB: &str =
    include_str!("../../../sql/compact/worker/receipts/lock_job.sql");
pub(super) const RECEIPTS_LOCK_ASSET: &str =
    include_str!("../../../sql/compact/worker/receipts/lock_asset.sql");
pub(super) const RECEIPTS_LOCK_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/lock_receipt.sql");
pub(super) const RECEIPTS_LOCK_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/lock_task.sql");
pub(super) const RECEIPTS_HEARTBEAT: &str =
    include_str!("../../../sql/compact/worker/receipts/heartbeat.sql");
pub(super) const RECEIPTS_COMPLETE_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/complete_receipt.sql");
pub(super) const RECEIPTS_COMPLETE_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/complete_task.sql");
pub(super) const RECEIPTS_RECORD_ARCHIVE_PROOF: &str =
    include_str!("../../../sql/compact/worker/receipts/record_archive_proof.sql");
pub(super) const RECEIPTS_FAIL_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_task.sql");
pub(super) const RECEIPTS_FAIL_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_receipt.sql");
pub(super) const RECEIPTS_BOUND_VERSION: &str =
    include_str!("../../../sql/compact/worker/receipts/bound_version.sql");
pub(super) const RECEIPTS_CATALOG_BINDING: &str =
    include_str!("../../../sql/compact/worker/receipts/catalog_binding.sql");
pub(super) const RECEIPTS_QUARANTINE_TASK: &str =
    include_str!("../../../sql/compact/worker/receipts/quarantine_task.sql");
pub(super) const RECEIPTS_QUARANTINE_RECEIPT: &str =
    include_str!("../../../sql/compact/worker/receipts/quarantine_receipt.sql");
pub(super) const RECEIPTS_ERROR_ASSET: &str =
    include_str!("../../../sql/compact/worker/receipts/error_asset.sql");
pub(super) const RECEIPTS_ERROR_ATTEMPTS: &str =
    include_str!("../../../sql/compact/worker/receipts/error_attempts.sql");
pub(super) const RECEIPTS_ERROR_PUBLICATIONS: &str =
    include_str!("../../../sql/compact/worker/receipts/error_publications.sql");
pub(super) const RECEIPTS_MISSING_VERSION: &str =
    include_str!("../../../sql/compact/worker/receipts/missing_version.sql");
pub(super) const RECEIPTS_MISSING_CATALOG_FILE: &str =
    include_str!("../../../sql/compact/worker/receipts/missing_catalog_file.sql");
pub(super) const RECEIPTS_QUARANTINE_BOUND_RECEIPTS: &str =
    include_str!("../../../sql/compact/worker/receipts/quarantine_bound_receipts.sql");
pub(super) const RECEIPTS_QUARANTINE_BOUND_TASKS: &str =
    include_str!("../../../sql/compact/worker/receipts/quarantine_bound_tasks.sql");
pub(super) const RECEIPTS_ERROR_BOUND_ASSETS: &str =
    include_str!("../../../sql/compact/worker/receipts/error_bound_assets.sql");
pub(super) const RECEIPTS_FAIL_JOB: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_job.sql");
pub(super) const RECEIPTS_FAIL_SCAN: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_scan.sql");
pub(super) const RECEIPTS_AFFECTED_RECEIPTS: &str =
    include_str!("../../../sql/compact/worker/receipts/affected_receipts.sql");
pub(super) const RECEIPTS_FAIL_SHARED_JOBS: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_shared_jobs.sql");
pub(super) const RECEIPTS_FAIL_SHARED_SCANS: &str =
    include_str!("../../../sql/compact/worker/receipts/fail_shared_scans.sql");
/// Only for the eighteen tables. The old ones know no difference to a missing file.
pub(super) const RECEIPTS_UNVERIFIED_CATALOG_FILE: &str =
    include_str!("../../../sql/compact/worker/receipts/unverified_catalog_file.sql");
