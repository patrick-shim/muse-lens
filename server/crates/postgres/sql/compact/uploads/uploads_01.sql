-- What came of an earlier upload of the same photo does not count. Which came first is told by the
-- order of the records: the clock of the database may have been wrong when one was written.
SELECT (
        uploads.state='declared' AND uploads.run_id<>$3
        AND prior.fence_generation<$4
        AND NOT (prior.state IN ('leased','running') AND prior.lease_expires_at>clock_timestamp())
        AND uploads.content_request_id IS NULL AND uploads.content_request_sha256 IS NULL
        AND uploads.client_sha256 IS NULL AND uploads.upload_started_at IS NULL
        AND uploads.byte_size IS NULL AND uploads.sha256 IS NULL
        AND uploads.sha512 IS NULL AND uploads.blake3 IS NULL AND uploads.staged_at IS NULL
        AND receipts.state IN ('awaiting_upload','publishing') AND receipts.report_id IS NOT NULL
        AND receipts.byte_size=uploads.declared_byte_size
        AND receipts.descriptor->>'declared_content_type'=uploads.declared_content_type
        AND receipts.verified_file_version_id IS NULL AND receipts.candidate_filename IS NULL
        AND receipts.verification_origin IS DISTINCT FROM 'archive_file'
        AND (uploads.run_id=receipts.created_run_id OR EXISTS (
            SELECT 1 FROM (SELECT detail->>'action' AS action,detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail FROM library.events WHERE event_type='audit') audit
            WHERE audit.action IN ('asset.unsubmitted_upload_recovered','asset.unsubmitted_upload_adopted','asset.unsubmitted_upload_initialized')
              AND audit.target_type='job' AND audit.target_id=$1::uuid::text
              AND audit.detail->>'receipt_id'=receipts.id::text
              AND audit.detail->>'upload_id'=uploads.id::text
              AND audit.detail->>'run_id'=uploads.run_id::text
              AND audit.detail->>'disposition'='resume'))
        AND NOT EXISTS (SELECT 1 FROM (SELECT * FROM library.processing_tasks WHERE kind='publish') task WHERE task.upload_id=uploads.id)
        AND NOT EXISTS (SELECT 1 FROM (SELECT (detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='archive_publication') publication WHERE publication.upload_id=uploads.id)
        AND NOT EXISTS (SELECT 1 FROM (SELECT id,receipt_id,detail->>'origin' AS origin FROM library.events WHERE event_type='verification') event
            WHERE event.receipt_id=receipts.id AND event.id>binding.event_id AND event.origin IN ('upload_stream','archive_file'))
        AND NOT EXISTS (SELECT 1 FROM (SELECT * FROM library.processing_tasks WHERE kind='verify') task
            WHERE task.receipt_id=receipts.id
              AND (task.state<>'succeeded' OR task.finished_at IS NULL OR task.pending_archive_proof IS NOT NULL))
        ) AS eligible
        FROM (SELECT t.id,t.job_id,t.run_id,t.profile_id,t.post_id,t.asset_id,t.state,t.created_at,t.client_id AS agent_id,t.started_at AS upload_started_at,t.finished_at AS terminal_at,t.error_type AS last_error_type,t.error_message AS last_error_message,(t.details->>'declared_byte_size')::bigint AS declared_byte_size,(t.details->>'declared_content_type')::text AS declared_content_type,(t.details->>'descriptor_sha256')::text AS descriptor_sha256,(t.details->>'staging_object_key')::text AS staging_object_key,(t.details->>'content_request_id')::uuid AS content_request_id,(t.details->>'content_request_sha256')::bytea AS content_request_sha256,(t.details->>'client_sha256')::text AS client_sha256,(t.details->>'byte_size')::bigint AS byte_size,(t.details->>'sha256')::text AS sha256,(t.details->>'sha512')::text AS sha512,(t.details->>'blake3')::text AS blake3,(t.details->>'staged_at')::timestamptz AS staged_at FROM library.processing_tasks t WHERE t.kind='upload') uploads
        JOIN library.jobs bound_job ON bound_job.id=uploads.job_id AND bound_job.profile_id=uploads.profile_id
        JOIN library.post_photos bound_asset ON bound_asset.id=uploads.asset_id AND bound_asset.post_id=uploads.post_id
        JOIN library.posts bound_post ON bound_post.id=uploads.post_id AND bound_post.profile_id=uploads.profile_id
        JOIN (SELECT * FROM library.receipts WHERE kind='asset') receipts
          ON receipts.upload_id=uploads.id AND receipts.job_id=uploads.job_id
         AND receipts.asset_id=uploads.asset_id AND receipts.agent_id=uploads.agent_id
        JOIN (SELECT id AS event_id,job_id,asset_id,(detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='attached_upload') binding
          ON binding.upload_id=uploads.id AND binding.job_id=uploads.job_id AND binding.asset_id=uploads.asset_id
        JOIN (SELECT report_id AS id,id AS receipt_id,agent_id,analysis FROM library.receipts WHERE kind='asset' AND analysis IS NOT NULL) report
          ON report.id=receipts.report_id AND report.receipt_id=receipts.id AND report.agent_id=receipts.agent_id
        JOIN library.job_runs prior
          ON prior.id=uploads.run_id AND prior.job_id=uploads.job_id AND prior.agent_id=uploads.agent_id
        WHERE uploads.job_id=$1 AND uploads.agent_id=$2 AND uploads.id=$5
        FOR UPDATE OF uploads,receipts
