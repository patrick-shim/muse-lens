SELECT
    jobs.*,
    revisions.document AS config_document,
    profiles.username,
    profiles.download_folder_name AS folder,
    archives.archive_uuid,
    agents.os_name
FROM
    library.jobs jobs
    JOIN library.profiles profiles ON profiles.id = jobs.profile_id
    JOIN library.profiles settings ON settings.id = profiles.id
        AND settings.enabled
        AND settings.archived_at IS NULL
        AND settings.deleted_at IS NULL
    JOIN library.settings revisions ON revisions.id = jobs.config_revision_id AND revisions.category='policy' AND revisions.name='download'
    JOIN library.clients agents ON agents.id = $1 AND agents.kind='desktop' AND agents.enabled AND agents.revoked_at IS NULL
    JOIN library.storage_roots archives ON archives.location_key =
    jobs.storage_location_key
        AND archives.enabled
        AND archives.verification_status = 'healthy'
WHERE
    jobs.campaign_id = $2
    AND jobs.state = 'queued'
    AND jobs.not_before <= clock_timestamp()
    AND NOT jobs.cancel_requested
    AND jobs.job_type IN ('sync', 'scan')
    -- One folder that cannot be read does not hold up the other profiles. A job that was
    -- started before is the one that its app waits for.
    AND (jobs.started_at IS NOT NULL OR jobs.id <> ALL(ARRAY(SELECT job_id FROM library.processing_tasks WHERE kind='archive_scan' AND state='failed'
        AND error_type=$3 AND finished_at > clock_timestamp()-make_interval(secs=>$4))))
ORDER BY
    -- After the others, so that several such folders do not take turns before them.
    jobs.started_at IS NULL AND jobs.id = ANY(ARRAY(SELECT job_id FROM library.processing_tasks
        WHERE kind='archive_scan' AND state='failed' AND error_type=$3)),
    jobs.campaign_position,
    jobs.created_at
FOR UPDATE
    OF jobs SKIP LOCKED
LIMIT 1

