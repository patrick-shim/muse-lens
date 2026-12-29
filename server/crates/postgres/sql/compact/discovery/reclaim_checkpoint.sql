SELECT sessions.run_id, sessions.scan_id, sessions.discovery_closed,
       sessions.reached_end, sessions.coverage_incomplete, scans.mode,
       prior.browser_name, prior.resolved_config, prior.resolved_config_sha256,
       prior.storage_snapshot
FROM (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions
JOIN library.job_runs prior
    ON prior.id = sessions.run_id AND prior.job_id = sessions.job_id
JOIN (SELECT t.scan_id AS id,t.profile_id,t.state AS status,t.error_type,t.error_message,details->>'mode' AS mode FROM library.processing_tasks t WHERE kind='scan') scans ON scans.id = sessions.scan_id
WHERE sessions.job_id = $1
    AND prior.agent_id = $2
    AND prior.fence_generation < $3
    AND prior.state IN ('released', 'interrupted', 'failed')
    AND prior.finished_at IS NOT NULL
    AND scans.status = 'interrupted'
    AND sessions.browser_sealed_at IS NULL
    AND (sessions.reached_end OR sessions.discovery_closed OR $4::boolean)
FOR UPDATE OF sessions
