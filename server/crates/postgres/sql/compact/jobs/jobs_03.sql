WITH page AS MATERIALIZED (
    SELECT jobs.id, jobs.job_type, jobs.state, jobs.created_at,
           jobs.config_revision_id, jobs.not_before, jobs.cancel_requested, jobs.finished_at,
           jobs.storage_location_key, jobs.profile_id,
           pinned.username AS pinned_username
      FROM library.jobs AS jobs
      CROSS JOIN LATERAL (
          SELECT CASE
              WHEN jsonb_typeof(jobs.profile_snapshot->'username') = 'string'
               AND (jobs.profile_snapshot->>'username') COLLATE "C" ~ '^[A-Za-z0-9._]{1,30}$'
               AND jobs.profile_snapshot->>'username' NOT IN ('.', '..')
              THEN lower((jobs.profile_snapshot->>'username') COLLATE "C")
          END AS username
      ) AS pinned
     WHERE (jobs.state IN ('queued','paused','leased','running','processing')) = $1
       AND ($2::text IS NULL OR pinned.username = $2)
       AND ($3::timestamptz IS NULL
            OR ($5 AND (jobs.created_at, jobs.id) > ($3, $4::uuid))
            OR (NOT $5 AND (jobs.created_at, jobs.id) < ($3, $4::uuid)))
     ORDER BY CASE WHEN $5 THEN jobs.created_at END,
              CASE WHEN $5 THEN jobs.id END,
              jobs.created_at DESC, jobs.id DESC
     LIMIT $6
)
SELECT to_jsonb(summary)
  FROM (
    SELECT page.id, page.job_type, page.state, page.created_at, page.pinned_username,
           page.config_revision_id AS configuration_revision_id,
           config.revision_no AS configuration_revision_number,
           CASE page.state
               WHEN 'queued' THEN 'Waiting to start'
               WHEN 'paused' THEN 'Paused'
               WHEN 'leased' THEN 'Browser leased'
               WHEN 'running' THEN 'Browser acquisition'
               WHEN 'processing' THEN 'Server verification and publication'
               WHEN 'succeeded' THEN 'Completed'
               WHEN 'failed' THEN 'Failed'
               WHEN 'cancelled' THEN 'Cancelled'
           END AS phase,
           CASE
               WHEN page.state IN ('leased','running') AND page.cancel_requested
                   THEN 'Cancel requested. Waiting for the attempt to settle.'
               WHEN page.state IN ('leased','running') AND run.lease_expires_at <= now()
                   THEN 'Browser lease expired. Waiting for recovery.'
               WHEN page.state = 'queued' AND (settings.enabled IS NOT TRUE
                   OR settings.archived_at IS NOT NULL OR settings.deleted_at IS NOT NULL)
                   THEN 'The profile is unavailable for server jobs.'
               WHEN page.state = 'queued' AND archive.enabled = FALSE
                   THEN 'The pinned photo archive is disabled.'
               WHEN page.state = 'queued' AND archive.verification_status IS DISTINCT FROM 'healthy'
                   THEN 'Waiting for the server to verify the photo archive again.'
               WHEN page.state = 'queued' AND page.not_before > now()
                   THEN 'Waiting for the next eligible start.'
               WHEN page.state = 'queued' THEN 'Waiting for a browser client to claim this job.'
               WHEN page.state = 'leased' THEN 'Waiting for the browser client to start.'
               WHEN page.state = 'processing' THEN 'Waiting for server processing to settle.'
           END AS wait_reason,
           CASE WHEN page.state = 'queued' AND page.not_before > now()
               THEN page.not_before END AS retry_at,
           run.id AS latest_run_id, run.state AS run_state, uploads.upload_request_id,
           CASE WHEN page.state IN ('queued','paused') THEN queue.blocker IS NULL
                ELSE page.state IN ('leased','running') AND NOT page.cancel_requested
           END AS can_cancel,
           queue.blocker AS queue_cancel_blocker
      FROM page
      JOIN library.settings AS config ON config.id = page.config_revision_id AND config.category='policy' AND config.name='download'
      LEFT JOIN library.profiles AS settings ON settings.id = page.profile_id
      LEFT JOIN library.storage_roots AS archive ON archive.location_key = page.storage_location_key
      LEFT JOIN LATERAL (
          SELECT id, state, lease_expires_at
            FROM library.job_runs
           WHERE job_id = page.id
           ORDER BY attempt_number DESC
           LIMIT 1
      ) AS run ON TRUE
      LEFT JOIN LATERAL (
          -- Show the latest recorded content request for the latest run only.
          -- If the binding set exceeds the inspection bound, omit the identity.
          SELECT CASE WHEN count(*) <= 256 THEN
              (array_agg(upload.content_request_id ORDER BY upload.upload_started_at DESC, upload.id DESC)
                 FILTER (WHERE upload.job_id = page.id AND upload.run_id = run.id
                              AND upload.content_request_id IS NOT NULL
                              AND upload.upload_started_at IS NOT NULL))[1]
              END AS upload_request_id
            FROM (
                SELECT upload_id
                  FROM (SELECT job_id,asset_id,(detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='attached_upload')
                 WHERE job_id = page.id AND run.id IS NOT NULL
                 LIMIT 257
            ) AS bound
            JOIN (SELECT id,job_id,run_id,post_id,asset_id,state,(details->>'content_request_id')::uuid AS content_request_id,started_at AS upload_started_at FROM library.processing_tasks WHERE kind='upload') AS upload ON upload.id = bound.upload_id
      ) AS uploads ON TRUE
      LEFT JOIN LATERAL (SELECT
          CASE
              WHEN page.state NOT IN ('queued','paused')
                   OR page.cancel_requested OR page.finished_at IS NOT NULL
                  THEN 'state_changed'
              WHEN EXISTS (
                  SELECT 1 FROM library.job_runs runs
                  WHERE runs.job_id=page.id AND runs.state IN ('leased','running')
              ) THEN 'browser_reserved'
              WHEN EXISTS (
                  SELECT 1 FROM (SELECT * FROM library.processing_tasks WHERE kind='publish') tasks
                  WHERE tasks.job_id=page.id
                    AND (tasks.state NOT IN ('succeeded','failed','quarantined')
                         OR tasks.pending_archive_proof IS NOT NULL)
              ) OR EXISTS (
                  SELECT 1 FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
                  JOIN (SELECT * FROM library.processing_tasks WHERE kind='verify') tasks ON tasks.receipt_id=receipts.id
                  WHERE receipts.job_id=page.id
                    AND (tasks.state NOT IN ('succeeded','failed','quarantined')
                         OR tasks.pending_archive_proof IS NOT NULL)
              ) THEN 'unsettled_processing'
              WHEN EXISTS (
                  SELECT 1 FROM (SELECT id,job_id,run_id,post_id,asset_id,state,(details->>'content_request_id')::uuid AS content_request_id,started_at AS upload_started_at FROM library.processing_tasks WHERE kind='upload') uploads
                  WHERE uploads.job_id=page.id
                    AND uploads.state NOT IN ('retained','error','quarantined','abandoned')
              ) OR EXISTS (
                  SELECT 1 FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
                  WHERE receipts.job_id=page.id AND receipts.state NOT IN (
                      'retained','filtered','deferred_error','quarantined','awaiting_upload')
              ) THEN 'unsettled_assets'
              WHEN EXISTS (
                  SELECT 1 FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
                  WHERE receipts.job_id=page.id AND receipts.state='awaiting_upload'
              ) THEN 'awaiting_upload'
          END
      ) AS queue(blocker) ON page.state IN ('queued','paused')
     ORDER BY CASE WHEN $5 THEN page.created_at END,
              CASE WHEN $5 THEN page.id END,
              page.created_at DESC, page.id DESC
  ) AS summary

