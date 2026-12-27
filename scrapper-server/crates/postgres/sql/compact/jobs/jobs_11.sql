-- Explain the first unfinished member only after ordinary admission found no job.
-- One statement binds job, profile, archive and due-time evidence to one snapshot.
SELECT CASE
    WHEN jobs.cancel_requested OR jobs.job_type NOT IN ('sync', 'scan')
        THEN 'campaign_waiting'
    WHEN jobs.state = 'processing' THEN 'claim_processing'
    WHEN jobs.state = 'paused' THEN 'claim_paused'
    WHEN jobs.state <> 'queued' THEN 'campaign_waiting'
    WHEN settings.id IS NULL OR NOT settings.enabled
        OR settings.archived_at IS NOT NULL OR settings.deleted_at IS NOT NULL
        THEN 'claim_profile_unavailable'
    WHEN archives.location_key IS NULL THEN 'claim_archive_unavailable'
    WHEN NOT archives.enabled THEN 'claim_archive_disabled'
    WHEN archives.verification_status <> 'healthy' THEN 'claim_archive_unavailable'
    WHEN jobs.id = ANY(ARRAY(SELECT job_id FROM library.processing_tasks WHERE kind='archive_scan' AND state='failed'
        AND error_type=$2 AND finished_at > clock_timestamp()-make_interval(secs=>$3))) THEN 'claim_archive_unavailable'
    WHEN jobs.not_before > clock_timestamp() THEN 'claim_not_due'
    ELSE 'campaign_waiting'
END
FROM library.jobs jobs
LEFT JOIN library.profiles settings ON settings.id = jobs.profile_id
LEFT JOIN library.storage_roots archives
    ON archives.location_key = jobs.storage_location_key
WHERE jobs.campaign_id = $1
    AND jobs.state IN ('queued', 'leased', 'running', 'processing', 'paused')
ORDER BY jobs.campaign_position, jobs.created_at, jobs.id
LIMIT 1

