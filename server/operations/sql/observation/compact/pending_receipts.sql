SELECT receipts.id AS receipt_id,receipts.asset_id,assets.post_id,assets.slide_index,
       states.job_state AS post_state,states.carousel_complete AS post_sealed,
       receipts.state AS receipt_state,receipts.created_run_id,receipts.last_run_id,
       receipts.report_id IS NOT NULL AS report_present,receipts.upload_id,
       uploads.id IS NOT NULL AND uploads.post_id=assets.post_id
         AND uploads.profile_id=jobs.profile_id
         AND EXISTS(SELECT 1 FROM (SELECT t.job_id AS job_id,t.asset_id AS asset_id,(current_fact.body->>'upload_id')::uuid AS upload_id,t.occurred_at AS created_at FROM library.events t CROSS JOIN LATERAL (SELECT t.detail AS body) current_fact WHERE t.event_type='attached_upload') bindings
                    WHERE bindings.job_id=receipts.job_id AND bindings.asset_id=receipts.asset_id
                      AND bindings.upload_id=uploads.id) AS upload_binding_valid,
       uploads.run_id AS upload_run_id,uploads.state AS upload_state,
       uploads.content_request_id,
       uploads.content_request_sha256 IS NOT NULL AS content_request_sha256_present,
       uploads.client_sha256 IS NOT NULL AS client_sha256_present,
       num_nonnulls(uploads.byte_size,uploads.sha256,uploads.sha512,uploads.blake3)>0
         AS committed_identity_any_present,
       num_nonnulls(uploads.byte_size,uploads.sha256,uploads.sha512,uploads.blake3)=4
         AS committed_identity_complete,
       uploads.upload_started_at IS NOT NULL AS upload_started_present,
       uploads.staged_at IS NOT NULL AS staged_at_present,
       COALESCE(upload_run.state IN ('leased','running')
         AND upload_run.lease_expires_at>transaction_timestamp(),FALSE) AS upload_run_live_lease,
       EXISTS(SELECT 1 FROM (SELECT receipt_id,detail->>'origin' AS origin,(detail->>'byte_size')::bigint AS byte_size,detail->>'sha256' AS sha256,detail->>'sha512' AS sha512,detail->>'blake3' AS blake3,detail->'evidence' AS evidence FROM library.events WHERE event_type='verification') evidence
              WHERE evidence.receipt_id=receipts.id AND evidence.origin='upload_stream')
         AS any_stream_verification_recorded,
       EXISTS(SELECT 1 FROM (SELECT receipt_id,detail->>'origin' AS origin,(detail->>'byte_size')::bigint AS byte_size,detail->>'sha256' AS sha256,detail->>'sha512' AS sha512,detail->>'blake3' AS blake3,detail->'evidence' AS evidence FROM library.events WHERE event_type='verification') evidence
              WHERE evidence.receipt_id=receipts.id AND evidence.origin='upload_stream'
                AND evidence.evidence->>'upload_id'=uploads.id::text
                AND evidence.byte_size=receipts.byte_size AND evidence.sha256=receipts.sha256
                AND evidence.sha512=receipts.sha512 AND evidence.blake3=receipts.blake3)
         AS stream_verification_recorded,
       uploads.staged_at IS NOT NULL AND num_nonnulls(uploads.byte_size,uploads.sha256,uploads.sha512,uploads.blake3)=4
         AS staged_commit_recorded,
       COALESCE(uploads.byte_size=receipts.byte_size AND uploads.sha256=receipts.sha256
         AND uploads.sha512=receipts.sha512 AND uploads.blake3=receipts.blake3,FALSE)
         AS committed_identity_matches_receipt,
       publication.id AS publication_task_id,publication.state AS publication_task_state,
       publication.attempt_number AS publication_attempt,
       publication.state IN ('leased','processing','publishing')
         AND publication.lease_expires_at>transaction_timestamp() AS publication_live_lease,
       publication.pending_archive_proof IS NOT NULL AS publication_proof_pending,
       verification.id AS verification_task_id,verification.state AS verification_task_state,
       verification.attempt_number AS verification_attempt,
       verification.state='processing'
         AND verification.lease_expires_at>transaction_timestamp() AS verification_live_lease,
       verification.pending_archive_proof IS NOT NULL AS verification_proof_pending
FROM library.jobs jobs
JOIN (SELECT * FROM library.receipts WHERE kind='asset') receipts ON receipts.job_id=jobs.id
JOIN library.post_photos assets ON assets.id=receipts.asset_id
LEFT JOIN library.job_posts states
  ON states.job_id=receipts.job_id AND states.post_id=assets.post_id
LEFT JOIN (SELECT t.id AS id,t.job_id AS job_id,t.run_id AS run_id,t.client_id AS agent_id,t.profile_id AS profile_id,t.post_id AS post_id,t.asset_id AS asset_id,t.state AS state,(t.details->>'declared_byte_size')::bigint AS declared_byte_size,(t.details->>'declared_content_type')::text AS declared_content_type,(t.details->>'descriptor_sha256')::text AS descriptor_sha256,(t.details->>'staging_object_key')::text AS staging_object_key,(t.details->>'content_request_id')::uuid AS content_request_id,(t.details->>'content_request_sha256')::bytea AS content_request_sha256,(t.details->>'client_sha256')::text AS client_sha256,(t.details->>'byte_size')::bigint AS byte_size,(t.details->>'sha256')::text AS sha256,(t.details->>'sha512')::text AS sha512,(t.details->>'blake3')::text AS blake3,(t.details->>'detected_mime_type')::text AS detected_mime_type,(t.details->>'image_format')::text AS image_format,(t.details->>'pixel_width')::integer AS pixel_width,(t.details->>'pixel_height')::integer AS pixel_height,(t.details->>'display_width')::integer AS display_width,(t.details->>'display_height')::integer AS display_height,t.created_at AS created_at,t.started_at AS upload_started_at,(t.details->>'staged_at')::timestamptz AS staged_at,t.finished_at AS terminal_at,t.error_type AS last_error_type,t.error_message AS last_error_message FROM library.processing_tasks t WHERE t.kind='upload') uploads
  ON uploads.id=receipts.upload_id AND uploads.job_id=receipts.job_id AND uploads.asset_id=receipts.asset_id
LEFT JOIN library.job_runs upload_run
  ON upload_run.id=uploads.run_id AND upload_run.job_id=receipts.job_id
LEFT JOIN (SELECT * FROM library.processing_tasks WHERE kind='publish') publication
  ON publication.upload_id=uploads.id AND publication.job_id=receipts.job_id
LEFT JOIN (SELECT * FROM library.processing_tasks WHERE kind='verify') verification ON verification.receipt_id=receipts.id
WHERE jobs.campaign_id=$1 AND jobs.id=$2
  AND receipts.state NOT IN ('retained','filtered','deferred_error','quarantined')
  AND NOT EXISTS(SELECT 1 FROM library.job_posts skipped
                 WHERE skipped.job_id=receipts.job_id AND skipped.post_id=assets.post_id
                   AND skipped.job_state IN ('ownership_skipped','acquisition_skipped'))
ORDER BY receipts.id
LIMIT $3
