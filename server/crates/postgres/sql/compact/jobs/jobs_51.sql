SELECT j.id, j.campaign_id, j.campaign_position
FROM library.jobs j
JOIN library.campaigns c ON c.id = j.campaign_id
JOIN library.profiles p ON p.id = j.profile_id
JOIN library.profiles settings ON settings.id = p.id
JOIN library.storage_roots archive ON archive.location_key = j.storage_location_key
WHERE j.selection_weight IS NOT NULL AND p.username = $2
    AND c.agent_id = $1
    AND c.state = 'open'
    AND c.profile_username IS NULL
    AND j.state = 'queued'
    AND j.job_type IN ('sync', 'scan')
    AND j.not_before <= clock_timestamp()
    AND NOT j.cancel_requested
    AND j.started_at IS NULL
    AND j.finished_at IS NULL
    AND j.last_error_type IS NULL
    AND j.last_error_message IS NULL
    AND settings.enabled
    AND settings.archived_at IS NULL
    AND settings.deleted_at IS NULL
    AND archive.enabled
    AND archive.verification_status = 'healthy'
    AND NOT EXISTS (SELECT 1 FROM library.job_runs r WHERE r.job_id = j.id)
    AND NOT EXISTS (SELECT 1 FROM (SELECT id AS job_id,current_run_id AS run_id,scan_id,last_batch_sequence,discovery_closed,reached_end,browser_sealed_at,browser_started_at AS created_at,browser_updated_at AS updated_at,coverage_incomplete FROM library.jobs WHERE current_run_id IS NOT NULL) s WHERE s.job_id = j.id)
    AND NOT EXISTS (SELECT 1 FROM library.job_posts s WHERE s.job_id = j.id)
    AND NOT EXISTS (SELECT 1 FROM (SELECT * FROM library.receipts WHERE kind='asset') r WHERE r.job_id = j.id)
    AND NOT EXISTS (SELECT 1 FROM (SELECT id,job_id,run_id,post_id,asset_id,state,(details->>'content_request_id')::uuid AS content_request_id,started_at AS upload_started_at FROM library.processing_tasks WHERE kind='upload') u WHERE u.job_id = j.id)
FOR UPDATE OF c, j
FOR KEY SHARE OF p, settings
FOR SHARE OF archive

