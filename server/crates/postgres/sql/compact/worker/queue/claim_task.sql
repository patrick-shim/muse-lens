-- What may be stored next. Only what decides that is in the choice: with everything it
-- shows in one join, to plan it took fifty times longer than to run it.
WITH next AS MATERIALIZED (
    SELECT task.id AS task_id,task.job_id,task.attempt_number,task.pending_archive_proof,
           upload.id AS upload_id,upload.profile_id,upload.post_id,upload.asset_id,
           upload.details AS upload,upload.created_at AS upload_observed_at,
           job.storage_location_key,job.profile_snapshot,run.resolved_config,
           receipt.id AS receipt_id,receipt.analysis->'report' AS accepted_client_report,
           archive.archive_uuid
      FROM library.processing_tasks task
      JOIN library.processing_tasks upload ON upload.id=task.upload_id AND upload.kind='upload'
      JOIN library.jobs job ON job.id=task.job_id
      JOIN library.storage_roots archive ON archive.location_key=job.storage_location_key
       AND archive.enabled AND archive.verification_status='healthy'
      JOIN library.receipts receipt ON receipt.kind='asset' AND receipt.state='publishing'
       AND receipt.job_id=task.job_id AND receipt.asset_id=upload.asset_id
       AND receipt.upload_id=upload.id
       AND receipt.byte_size=(upload.details->>'byte_size')::bigint
       AND receipt.sha256=upload.details->>'sha256'
       AND receipt.sha512=upload.details->>'sha512'
       AND receipt.blake3=upload.details->>'blake3'
      JOIN library.job_runs run ON run.id=(receipt.analysis->>'run_id')::uuid
     WHERE task.kind='publish' AND task.state IN ('queued','retry_wait')
       AND task.not_before<=clock_timestamp()
       AND upload.state IN ('staged','processing','publishing')
       AND upload.profile_id IS NOT NULL AND upload.post_id IS NOT NULL
       AND receipt.report_id IS NOT NULL
       AND archive.archive_uuid IS NOT NULL
       AND ($1::uuid IS NULL OR archive.archive_uuid=$2::uuid)
       AND NOT EXISTS(SELECT FROM library.processing_tasks moving
                       WHERE moving.kind='move' AND moving.state='processing')
     ORDER BY task.priority DESC,task.not_before,task.created_at
       FOR UPDATE OF task,upload SKIP LOCKED LIMIT 1
)
SELECT next.task_id,next.job_id,next.attempt_number,next.pending_archive_proof,
       next.upload_id,next.upload->>'staging_object_key' AS staging_object_key,
       next.profile_id,next.asset_id,
       (next.upload->>'byte_size')::bigint AS byte_size,next.upload->>'sha256' AS sha256,
       next.upload->>'sha512' AS sha512,next.upload->>'blake3' AS blake3,
       next.upload->>'declared_content_type' AS declared_content_type,next.upload_observed_at,
       next.storage_location_key,next.resolved_config,next.profile_snapshot,
       next.receipt_id,next.accepted_client_report,
       post.shortcode,post.publication_calendar_date,
       photo.slide_index,photo.stable_key,photo.source_host,photo.source_path,
       photo.source_url_sha256,next.archive_uuid,
       done.result->'metadata' AS prepared_metadata,done.result->'detection' AS prepared_detection,
       (done.result->>'retained')::boolean AS prepared_retained,
       done.result->>'decision' AS prepared_decision,done.result->>'action' AS prepared_action,
       (fact.body->>'id')::uuid AS publication_id,fact.body->>'state' AS publication_state,
       fact.body->>'filename' AS publication_filename
  FROM next
  JOIN library.processing_tasks done ON done.id=next.task_id
  JOIN library.posts post ON post.id=next.post_id
  JOIN library.post_photos photo ON photo.id=next.asset_id
  LEFT JOIN library.events publication
         ON publication.event_type='archive_publication' AND publication.task_id=next.task_id
  LEFT JOIN LATERAL library.fact_detail('archive_publication',publication.source_key) AS fact(body)
         ON publication.source_key IS NOT NULL
