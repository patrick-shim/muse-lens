SELECT jsonb_build_object(
             'target', jsonb_build_object('job_id', page.id, 'state', page.state,
                  'latest_run_id', latest.id, 'configuration_revision_id', page.config_revision_id),
             'pinned_username', CASE
                  WHEN jsonb_typeof(page.profile_snapshot->'username') = 'string'
                   AND (page.profile_snapshot->>'username') COLLATE "C" ~ '^[A-Za-z0-9._]{1,30}$'
                   AND page.profile_snapshot->>'username' NOT IN ('.', '..')
                  THEN lower((page.profile_snapshot->>'username') COLLATE "C") END,
             'created_at', page.created_at)
         FROM library.jobs page
         LEFT JOIN LATERAL (
             SELECT runs.id FROM library.job_runs runs WHERE runs.job_id=page.id
             ORDER BY runs.attempt_number DESC LIMIT 1
         ) latest ON TRUE
         WHERE page.id=ANY($1) AND (          CASE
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
) IS NULL ORDER BY page.id
