UPDATE library.processing_tasks AS t SET state='queued',
    not_before=clock_timestamp(),
    worker_id=NULL,
    lease_token_sha256=NULL,
    lease_expires_at=NULL,
    last_heartbeat_at=NULL,
    error_type='WorkerLeaseExpired',
    error_message='Processor lease expired before terminal commit.' WHERE (t.state IN ('leased','processing','publishing')
                      AND t.lease_expires_at <= clock_timestamp()
                      AND EXISTS (
                        SELECT 1 FROM (SELECT t.id AS id,t.job_id AS job_id,t.asset_id AS asset_id,t.agent_id AS agent_id,t.created_run_id AS created_run_id,t.last_run_id AS last_run_id,t.descriptor AS descriptor,t.descriptor_sha256 AS descriptor_sha256,t.byte_size AS byte_size,t.sha256 AS sha256,t.sha512 AS sha512,t.blake3 AS blake3,t.state AS state,t.report_id AS report_id,t.upload_id AS upload_id,t.verified_file_version_id AS verified_file_version_id,t.verification_origin AS verification_origin,t.candidate_filename AS candidate_filename,t.error_type AS error_type,t.error_message AS error_message,t.created_at AS created_at,t.updated_at AS updated_at,t.terminal_at AS terminal_at FROM library.receipts t WHERE t.kind='asset') AS receipts
                        JOIN (SELECT t.report_id AS id,t.id AS receipt_id,(t.analysis->>'agent_id')::uuid AS agent_id,(t.analysis->>'run_id')::uuid AS run_id,(t.analysis->>'fence_generation')::bigint AS fence_generation,(t.analysis->>'contract_version')::integer AS contract_version,(t.analysis->>'policy_sha256')::text AS policy_sha256,(t.analysis->>'model_manifest_sha256')::text AS model_manifest_sha256,t.analysis->'report' AS report,(t.analysis->>'report_sha256')::text AS report_sha256,(t.analysis->>'created_at')::timestamptz AS created_at FROM library.receipts t WHERE t.kind='asset' AND t.analysis IS NOT NULL) AS reports
                          ON reports.id=receipts.report_id AND reports.receipt_id=receipts.id
                        WHERE receipts.upload_id=t.upload_id AND receipts.job_id=t.job_id
                          AND receipts.state='publishing')
                ) AND (t.kind='publish') RETURNING t.upload_id
